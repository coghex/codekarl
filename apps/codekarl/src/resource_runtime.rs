//! The per-run loader service composed into the runtime after the VMs.

use std::rc::Rc;
#[cfg(test)]
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ck_resources::{LoaderPool, ResourceService};
use ck_runtime::{Service, ServiceError};

use crate::config::ResourceConfig;
use crate::mode;
use crate::render_api::RenderEnd;
use crate::windowed::RunNotes;

/// Builds the per-mode resource service: a headless run's, or a windowed run's backend service (both backends). The relay
/// already exists before this function is called.
pub(crate) fn compose(
    config: ResourceConfig,
    mode: mode::Mode,
    relay: &ck_render_2d::WakeRelay,
    assets: Option<std::path::PathBuf>,
) -> Result<ResourceService, ck_resources::ServiceError> {
    let service_mode = match mode {
        mode::Mode::Headless => ck_resources::Mode::Headless,
        mode::Mode::Windowed(mode::Backend::NativeMetal | mode::Backend::GlfwVulkan) => {
            ck_resources::Mode::Backend
        }
    };
    let wakes = ck_resources::ServiceWakes {
        jobs: None,
        uploads: Some(relay.wake()),
        retirements: Some(relay.wake()),
    };
    let assets = assets.map(ck_resources::Assets::new);
    ResourceService::with_assets(config.service, service_mode, wakes, assets)
}

/// Owns the loader pool and finishes the resource ledger after every VM owner has stopped.
pub(crate) struct RuntimeService {
    resources: ResourceService,
    pool: Option<LoaderPool>,
    within: Duration,
    notes: Rc<RunNotes>,
    render_end: RenderEnd,
    #[cfg(test)]
    order: Option<Arc<Mutex<Vec<&'static str>>>>,
}

impl RuntimeService {
    pub(crate) fn new(
        resources: ResourceService,
        within: Duration,
        notes: Rc<RunNotes>,
        render_end: RenderEnd,
    ) -> Self {
        Self {
            resources,
            pool: None,
            within,
            notes,
            render_end,
            #[cfg(test)]
            order: None,
        }
    }

    #[cfg(test)]
    fn with_order(mut self, order: Arc<Mutex<Vec<&'static str>>>) -> Self {
        self.order = Some(order);
        self
    }

    #[cfg(test)]
    fn record_order(&self, event: &'static str) {
        if let Some(order) = &self.order {
            order.lock().unwrap().push(event);
        }
    }

    fn finish_without_pool(&self) -> Option<String> {
        self.resources.close();
        let _ = self.resources.finish_teardown();
        let referenced = self.resources.stats().loaders.referenced_at_teardown;
        self.write_final_record(&[]);
        (referenced != 0)
            .then(|| format!("{referenced} resource entries still referenced at finish_teardown"))
    }

    /// The pool could not start: admission closes, the service reconciles, the final record is written and the failure's text
    /// (the spawn error, the loaders left unfinished, the references found) is the service's start failure.
    fn start_failed(&self, error: &ck_resources::SpawnError) -> ServiceError {
        self.resources.close();
        let _ = self.resources.finish_teardown();
        #[cfg(test)]
        self.record_order("finish_teardown");
        let stats = self.resources.stats();
        let unfinished = if error.unfinished.is_empty() {
            String::new()
        } else {
            self.notes.resources_incomplete.set(true);
            format!(
                "; unfinished loader threads: {}",
                error.unfinished.join(", ")
            )
        };
        let referenced = stats.loaders.referenced_at_teardown;
        if referenced != 0 {
            self.notes.resources_incomplete.set(true);
        }
        self.write_final_record(&error.unfinished);
        ServiceError::new(format!(
            "{error}{unfinished}; referenced entries at teardown: {referenced}"
        ))
    }

    /// The run's one final resource record (`debug`, category `resources`): written **after** the reconciliation
    /// (admission closed, the holders released, the pool shut down and `finish_teardown` returned), on every path that
    /// reaches this service's stop and when its start failed. A `Proven` GPU end alone is not that reconciliation; the
    /// referenced count is the one `finish_teardown` left, read from the service. The GPU-side figures were copied to the
    /// run's notes when the presenter ended, before its backend was destroyed.
    fn write_final_record(&self, unfinished: &[String]) {
        #[cfg(test)]
        self.record_order("final_record");
        let stats = self.resources.stats();
        let incomplete = self.notes.resources_incomplete.get();
        let vulkan = *self.notes.vulkan_gpu.borrow();
        let record = if vulkan.is_some() {
            final_record_vulkan(&stats, vulkan.as_ref(), incomplete, unfinished)
        } else {
            let gpu = *self.notes.gpu.borrow();
            final_record(&stats, gpu.as_ref(), incomplete, unfinished)
        };
        crate::lifecycle::emit(ck_log::Level::Debug, "resources", format_args!("{record}"));
    }

    fn finish_after_shutdown(&self, shutdown: &ck_resources::LoaderShutdown) -> Option<String> {
        #[cfg(test)]
        self.record_order("finish_teardown");
        let _ = self.resources.finish_teardown();
        let referenced = self.resources.stats().loaders.referenced_at_teardown;
        let incomplete = !shutdown.unfinished.is_empty() || referenced != 0;
        if incomplete {
            self.notes.resources_incomplete.set(true);
        }
        self.write_final_record(&shutdown.unfinished);
        let mut failures = Vec::new();
        if !shutdown.unfinished.is_empty() {
            failures.push(format!(
                "unfinished loader threads: {}",
                shutdown.unfinished.join(", ")
            ));
        }
        if !shutdown.loop_failures.is_empty() {
            failures.push(format!(
                "loader loop failures: {:?}",
                shutdown.loop_failures
            ));
        }
        if referenced != 0 {
            let holders = self.notes.resource_holders.borrow();
            let holder = if holders.is_empty() {
                "unknown holder".to_owned()
            } else {
                holders.join(", ")
            };
            failures.push(format!(
                "{referenced} resource entries still referenced at finish_teardown by {holder}"
            ));
        }
        (!failures.is_empty()).then(|| failures.join("; "))
    }
}

/// The text of the final resource record: textures created by the upload store (GPU runs; 0 without one), what the registry
/// still holds after the reconciliation (live and retiring entries, and the entries `finish_teardown` found referenced), the
/// CPU pixel budget's peak and the refused admissions of the three budgets, the presenter's measured GPU bytes and the most
/// checker instances one committed frame drew. `incomplete` says the run's own resource note was set (loaders or references
/// outlived the stop deadline), which is the only case where a non-zero referenced count is expected.
pub(crate) fn final_record(
    stats: &ck_resources::ServiceStats,
    gpu: Option<&crate::windowed::GpuFigures>,
    incomplete: bool,
    unfinished: &[String],
) -> String {
    let gpu_text = gpu.map_or_else(
        || "no presenter".to_owned(),
        |gpu| {
            format!(
                "textures created {}, frames {}, bindless_slots={}, upload texture peak {} B, upload staging peak {} B, checker texture {} B, checker staging {} B, instance buffer {} B, checker instances (most in one frame) {}",
                gpu.textures_created,
                gpu.frames,
                gpu.bindless_slots,
                gpu.upload_texture_bytes_peak,
                gpu.upload_staging_bytes_peak,
                gpu.checker_texture_bytes,
                gpu.checker_staging_bytes,
                gpu.instance_buffer_bytes,
                gpu.checker_instances_peak
            )
        },
    );
    record_with(stats, &gpu_text, incomplete, unfinished)
}

/// [`final_record`] for a `glfw-vulkan` run: the common part is the same text; the `gpu:` part is the Vulkan presenter's
/// figures, `bindless_slots=N` among them (the tables the presenter actually allocated; 0 when the logged fallback drew through
/// per-revision sets), and omits the Metal-only ones (instance buffer, checker staging and instances), never as 0.
pub(crate) fn final_record_vulkan(
    stats: &ck_resources::ServiceStats,
    gpu: Option<&crate::windowed::VulkanFigures>,
    incomplete: bool,
    unfinished: &[String],
) -> String {
    let gpu_text = gpu.map_or_else(
        || "no presenter".to_owned(),
        |gpu| {
            format!(
                "textures created {}, frames {}, bindless_slots={}, upload texture peak {} B, upload staging peak {} B, checker texture {} B",
                gpu.textures_created,
                gpu.frames,
                gpu.bindless_slots,
                gpu.texture_bytes_peak,
                gpu.staging_bytes_peak,
                gpu.checker_bytes
            )
        },
    );
    record_with(stats, &gpu_text, incomplete, unfinished)
}

/// The record's text around a `gpu:` part.
fn record_with(
    stats: &ck_resources::ServiceStats,
    gpu_text: &str,
    incomplete: bool,
    unfinished: &[String],
) -> String {
    let refused = stats.jobs.refusals + stats.cpu_pixels.refusals + stats.metadata.refusals;
    format!(
        "final resources: {} live, {} retiring, {} referenced at finish_teardown, cpu pixel bytes peak {}, refused admissions {}; gpu: {}; {}",
        stats.registry.live,
        stats.registry.retiring,
        stats.loaders.referenced_at_teardown,
        stats.cpu_pixels.peak,
        refused,
        gpu_text,
        if incomplete { "incomplete" } else { "complete" }
    ) + &if unfinished.is_empty() {
        String::new()
    } else {
        format!("; unfinished loaders: {}", unfinished.join(", "))
    }
}

impl Service for RuntimeService {
    fn name(&self) -> &'static str {
        "resources"
    }

    fn start(&mut self) -> Result<(), ServiceError> {
        match LoaderPool::start(self.resources.clone()) {
            Ok(pool) => {
                self.pool = Some(pool);
                Ok(())
            }
            Err(error) => Err(self.start_failed(&error)),
        }
    }

    fn stop(&mut self) -> Result<(), ServiceError> {
        // Owner stop requests and thread observations have completed before runtime services stop.
        #[cfg(test)]
        self.record_order("resources.stop");
        self.render_end.end();
        let Some(mut pool) = self.pool.take() else {
            return self
                .finish_without_pool()
                .map_or(Ok(()), |message| Err(ServiceError::new(message)));
        };
        #[cfg(test)]
        self.record_order("pool.shutdown.start");
        let shutdown = pool.shutdown(self.within);
        drop(pool);
        #[cfg(test)]
        self.record_order("pool.shutdown.end");
        if let Some(error) = self.finish_after_shutdown(&shutdown) {
            Err(ServiceError::new(error))
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests;
