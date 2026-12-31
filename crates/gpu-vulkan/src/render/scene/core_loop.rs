//! Render-thread lifecycle helpers, fence servicing, and swap-chain rebuilds for `Core`.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use ash::vk;
use ash::vk::Handle as _;

use crate::gpu::Gpu;
use crate::hooks::{Event, TestHooks};
use crate::ledger::Proof;
use crate::render::{BACKOFF_MAX, BACKOFF_START, Fatal, failure};
use crate::scene::SceneObject;
use crate::shared::{PresenterReport, lock};

use super::{Core, Gates};

impl Core<'_> {
    pub(super) fn log(&self, event: Event) {
        if let Some(observer) = &self.observer {
            observer.push(event);
        }
    }

    /// The frame step ended: its marks, counts and presentation record go to the recorder, or, when it handed nothing off, it is
    /// counted skipped. The progress fence is released.
    pub(super) fn finish_step(&mut self) {
        let handed = self.timing.handed_off.take();
        let marks = self.timing.marks;
        let mut recorder = self.shared.metrics.recorder();
        match handed {
            Some(frame) => {
                recorder.drawn(&marks, frame.present_id, &frame.counters, frame.table_binds);
            }
            None => recorder.not_drawn(marks.t0),
        }
        recorder.end_step();
        drop(recorder);
        self.shared.metrics.changed.notify_all();
    }

    pub(super) fn publish(&self) {
        if let Some(observer) = &self.observer {
            observer.set_snapshot(self.ledger.snapshot());
        }
    }

    pub(super) fn fail(&mut self, message: String) {
        if !self.failed {
            self.failed = true;
            self.log(Event::Failed(message.clone()));
            self.shared.report(PresenterReport::Failed { message });
        }
    }

    pub(super) fn flag(flag: Option<&Arc<std::sync::atomic::AtomicBool>>) -> bool {
        flag.is_some_and(|flag| flag.load(Ordering::SeqCst))
    }

    // ---- the facts a frame needs ----

    /// Whether a swap chain must be (re)built for `size` before a frame can be drawn.
    pub(super) fn needs_rebuild(&self, size: (u32, u32)) -> bool {
        self.rebuild_wanted
            || self
                .gpu
                .current
                .as_ref()
                .is_none_or(|chain| chain.requested != size)
    }

    /// Present capacity: the pools can supply a frame, and no rebuild the frame needs is paused (a retired swap chain
    /// waiting for its proofs) or backing off (before `creation_retry_at`, unless a redraw trigger came).
    pub(super) fn present_capacity(&self, size: (u32, u32), epoch: u64) -> bool {
        if self.needs_rebuild(size) {
            if self.ledger.retired().is_some() {
                return false;
            }
            if let Some(not_before) = self.creation_retry_at
                && Instant::now() < not_before
                && epoch == self.creation_failed_epoch
            {
                return false;
            }
        }
        self.ledger.can_take_frame()
    }

    /// The gates, read from the ledgers, the slot's size and epoch and the scene each time, never from a remembered edge.
    pub(super) fn gates(&self, scene: &dyn SceneObject, size: (u32, u32), epoch: u64) -> Gates {
        Gates {
            checker: self.checker_resident,
            compat: scene.frame_gate_open(),
            sized: size.0 != 0 && size.1 != 0,
            capacity: self.present_capacity(size, epoch),
            previous: self
                .previous
                .is_none_or(|number| scene.frame_proven(number)),
        }
    }

    /// GPU work is outstanding: an upload batch, a submitted frame, release work waiting on a fence, or a fence of the
    /// present ledger.
    pub(super) fn gpu_outstanding(&self, scene: &dyn SceneObject) -> bool {
        scene.gpu_outstanding() || self.ledger.has_pending() || self.ledger.retired().is_some()
    }

    // ---- fences ----

    /// Reads the surface's capabilities for a decision of this thread (a test may inject a fault).
    pub(super) fn query_capabilities(&mut self) -> Result<vk::SurfaceCapabilitiesKHR, Fatal> {
        let result = match TestHooks::next(&mut self.hooks.capability_query) {
            Some(code) => Err(("vkGetPhysicalDeviceSurfaceCapabilitiesKHR", code)),
            None => self.gpu.capabilities(),
        };
        result.map_err(|(call, code)| {
            if code == vk::Result::ERROR_DEVICE_LOST {
                self.ledger.device_lost();
            }
            failure((call, code))
        })
    }

    /// Whether a `VK_SUBOPTIMAL_KHR` result asks for a rebuild (see the legacy thread's rule).
    pub(super) fn suboptimal_asks_for_a_rebuild(&mut self) -> Result<bool, Fatal> {
        let Some((requested, extent, transform)) = self
            .gpu
            .current
            .as_ref()
            .map(|chain| (chain.requested, chain.extent, chain.transform))
        else {
            return Ok(false);
        };
        let caps = self.query_capabilities()?;
        Ok(Gpu::target_extent(&caps, requested)
            .is_some_and(|target| target != extent || caps.current_transform != transform))
    }

    /// Looks at every pending fence without waiting, and at the texture ledger's latched frame proofs: what signalled is
    /// freed, and the retired swap chain is destroyed once nothing pending belongs to it. Returns whether anything was
    /// freed.
    pub(super) fn service_fences(&mut self, scene: &dyn SceneObject) -> Result<bool, Fatal> {
        let mut freed = false;
        let never = Self::flag(self.hooks.fences_never_signal.as_ref());
        if !never {
            let held = Self::flag(self.hooks.present_fences_held.as_ref());
            for (raw, proof) in self.ledger.pending() {
                if held && proof == Proof::Present {
                    continue;
                }
                let fence = vk::Fence::from_raw(raw);
                match self.gpu.fence_status(fence) {
                    Ok(true) => {
                        self.gpu
                            .reset_fence(fence)
                            .map_err(|code| failure(("vkResetFences", code)))?;
                        if let Some((proof, chain)) = self.ledger.fence_signalled(raw) {
                            freed = true;
                            if proof == Proof::Present
                                && let Some(id) = self.timing.presentation_of(raw)
                            {
                                let now = self.shared.metrics.now();
                                self.shared.metrics.recorder().fence_seen(id, now);
                            }
                            self.log(Event::FenceSignalled {
                                proof: match proof {
                                    Proof::Submit => "submit",
                                    Proof::Present => "present",
                                    Proof::AcquireDrain => "acquire-drain",
                                    Proof::RenderDrain => "render-drain",
                                },
                                chain,
                            });
                        }
                    }
                    Ok(false) => {}
                    Err(code) => {
                        if code == vk::Result::ERROR_DEVICE_LOST {
                            self.ledger.device_lost();
                        }
                        return Err(failure(("vkGetFenceStatus", code)));
                    }
                }
            }
        }
        // The GPU time of a proven frame, and whatever feedback the presentation engine has for the presents.
        self.timing
            .poll_gpu(&self.gpu, &self.shared.metrics, |number| {
                scene.frame_proven(number)
            });
        self.timing
            .poll_presentation(&self.gpu, &self.shared.metrics);
        // The frame submits are proven by the texture ledger's latched record, never by a fence of this ledger: a fence
        // handle is reset and reused by a later frame, the record is not.
        for _ in 0..self
            .ledger
            .reap_numbered(&|number| scene.frame_proven(number))
        {
            freed = true;
            self.collect_capture();
            self.log(Event::FenceSignalled {
                proof: "submit",
                chain: None,
            });
        }
        // Retirement is not teardown: a retired swap chain is destroyed only while the rendering is healthy, once every
        // proof of it is in, and never once a stop has been requested.
        let stopping = lock(&self.shared.slot).stop;
        // The legacy quad's retired texture and staging buffer follow the same rule, decided from the ledger's record of the
        // proofs.
        self.reap_quad(stopping);
        if !stopping
            && self.ledger.retired_destroyable().is_some()
            && let Some(chain) = self.gpu.retired.take()
        {
            self.gpu.destroy_chain(&chain);
            self.ledger.retired_destroyed();
            freed = true;
        }
        self.publish();
        Ok(freed)
    }

    // ---- the swap chain ----

    /// Creates the swap chain for `size`, retiring the current one first. `Ok(false)` is a failed creation that will be
    /// retried once its backoff has passed and the retired swap chain is destroyed.
    pub(super) fn rebuild(&mut self, size: (u32, u32)) -> Result<bool, Fatal> {
        // After a failed creation: not before the backoff has passed, unless a redraw trigger came.
        if let Some(not_before) = self.creation_retry_at
            && Instant::now() < not_before
            && lock(&self.shared.slot).epoch == self.creation_failed_epoch
        {
            return Ok(false);
        }
        let mut old = vk::SwapchainKHR::null();
        if let Some(current) = self.gpu.current.take() {
            let Some(id) = self.ledger.retire_current() else {
                // Not reached: the caller checks that nothing is retired.
                self.gpu.current = Some(current);
                return Ok(false);
            };
            old = current.handle;
            self.gpu.retired = Some(current);
            self.log(Event::ChainRetired(id));
        }
        let id = self.ledger.reserve_chain();
        let created = match TestHooks::next(&mut self.hooks.swapchain) {
            Some(code) => Err(("vkCreateSwapchainKHR", code)),
            None => self.gpu.create_chain(id, size, old, self.image_count),
        };
        match created {
            Ok(chain) => {
                self.ledger.chain_created(id);
                self.gpu.current = Some(chain);
                self.rebuild_wanted = false;
                self.creation_backoff = BACKOFF_START;
                self.creation_retry_at = None;
                self.log(Event::ChainCreated { id, size });
                if let Some(observer) = &self.observer {
                    observer.count_chain();
                }
                Ok(true)
            }
            Err((call, code)) => {
                self.ledger.creation_failed();
                self.log(Event::CreationFailed(code));
                if code == vk::Result::ERROR_DEVICE_LOST {
                    self.ledger.device_lost();
                    return Err(failure((call, code)));
                }
                if matches!(
                    code,
                    vk::Result::ERROR_SURFACE_LOST_KHR | vk::Result::ERROR_NATIVE_WINDOW_IN_USE_KHR
                ) {
                    return Err(failure((call, code)));
                }
                // Anything else is retried, with no limit on the attempts, paced by the backoff: the idle wait's deadline.
                self.creation_retry_at = Some(Instant::now() + self.creation_backoff);
                self.creation_backoff = (self.creation_backoff * 2).min(BACKOFF_MAX);
                self.creation_failed_epoch = lock(&self.shared.slot).epoch;
                Ok(false)
            }
        }
    }

    // ---- a frame ----

    pub(super) fn hold_acquisition(&self) {
        if let Some(hold) = &self.hooks.hold_acquire {
            let limit = Instant::now() + Duration::from_secs(30);
            while hold.load(Ordering::SeqCst) && Instant::now() < limit {
                thread::sleep(Duration::from_millis(1));
            }
        }
    }
}
