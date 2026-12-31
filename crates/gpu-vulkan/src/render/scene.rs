//! The scene presenter's render thread (milestone 5.5, issue 2a): the frame loop of [`VulkanPresenter::start_scene`], the
//! idle rule and the combined proof.
//!
//! It is the legacy thread's design on the shared context, adapted (the legacy `Run` is untouched, so `start` and
//! `start_2d` keep today's behaviour):
//!
//! - every `vkQueueSubmit` and `vkQueuePresentKHR` goes through the context's [`RenderQueue`];
//! - a frame is submitted through [`FrameTicket::submit`](crate::FrameTicket::submit), whose number is the frame's proof.
//!   The present ledger asks the texture ledger's latched `frame_proven(number)` wherever it asked a submit fence;
//! - there is no unconditional sleep. Runnable work is never delayed; the thread waits only when nothing is runnable, for
//!   the earlier of the pending swap-chain creation retry and 1 ms while GPU work is outstanding, and without a bound
//!   when neither exists (see [`idle_deadline`]).
//!
//! **Why one instance buffer is enough.** At most one frame is in flight: a frame is built only when
//! `frame_proven(previous submission)` is true, which is checked before the first instance is written.

use std::mem::ManuallyDrop;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ash::vk;

use super::{BACKOFF_START, CaptureWait, Fatal, Outcome, POOL_FENCES, Residency, failure};
use crate::Error;
use crate::context::{RenderQueue, VulkanContext};
use crate::gpu::Gpu;
use crate::gpu_quad::format_supported;
use crate::hooks::{Event, Observer, TestHooks, WaitKind};
use crate::ledger::{Ledger, PresentSlot};
use crate::render::map::MapDriver;
use crate::scene::{SceneBindings, SceneLimits, SceneObject, SceneSetup, wakes_of};
use crate::scene_draw::{InstanceBuffer, ScenePipeline};
use crate::shared::{CleanupResult, Shared, lock};
use crate::unwind;
use timing::{PRESENTATION_POLL_MS, Timing};

/// The longest the thread waits while GPU work is outstanding: the 1 ms look at fences and completions.
const GPU_POLL: Duration = Duration::from_millis(1);

/// The thread's entry point: runs the scene presenter and publishes its cleanup result. A panic is caught here and gives
/// `Unproven` with every holder kept.
pub(crate) fn scene_main(
    shared: &Arc<Shared>,
    setup: SceneSetup,
    surface: vk::SurfaceKHR,
    hooks: TestHooks,
) {
    if let Some(started) = &hooks.thread_started {
        started.store(true, Ordering::SeqCst);
    }
    // The thread's own hold on the scene (and through it on the context), dropped only after a proven end.
    let setup = ManuallyDrop::new(setup);
    let outcome = catch_unwind(AssertUnwindSafe(|| run(shared, &setup, surface, hooks)));
    let result = match outcome {
        Ok(Outcome::Proven) => CleanupResult::Proven,
        Ok(Outcome::Unproven(reason)) => CleanupResult::Unproven { reason },
        Err(payload) => {
            // Disposed of without unwinding, so the result below is always stored and the wake sent.
            unwind::dispose(payload);
            CleanupResult::Unproven {
                reason: "the render thread panicked; everything it owned was kept".to_owned(),
            }
        }
    };
    // The presenter is over: no frame will be presented or resolved again, so what never resolved expires now, final.
    shared.metrics.recorder().stop();
    shared.metrics.changed.notify_all();
    // The frame slot stops waking it (a publish from now on only stores the value).
    setup.0.clear_wake();
    if matches!(result, CleanupResult::Proven) {
        drop(ManuallyDrop::into_inner(setup));
    }
    *lock(&shared.result) = Some(result);
    shared.wake();
}

mod core_loop;
mod frame;
mod map;
mod quad;
mod run_loop;
#[cfg(test)]
mod tests;
mod timing;

/// What a frame step did.
enum Step {
    /// A frame was queued; `again` asks for another (the present was out of date).
    Drawn { again: bool },
    /// Nothing could be drawn now (the facts it needs change): the redraw stays pending.
    Wait,
    /// Held back by the initial gate: the redraw stays pending, parked by the gate, and the next attempt runs a frame
    /// boundary again, where bounded adoption makes progress.
    Gated,
    /// The window's pixel size is zero: nothing is drawn and no swap chain is created.
    Suspended,
}

/// The facts a wanted frame needs before it is attempted (r3: a want that fails one is parked, not retried).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent readiness facts, each read on its own"
)]
pub(crate) struct Gates {
    /// The checker is resident.
    pub(crate) checker: bool,
    /// The compatibility gate is open (always, without a compatibility key).
    pub(crate) compat: bool,
    /// The drawable size is non-zero.
    pub(crate) sized: bool,
    /// The present ledger can supply a frame and no swap-chain rebuild is paused or backing off.
    pub(crate) capacity: bool,
    /// There is no previous submission, or its proof is recorded.
    pub(crate) previous: bool,
}

impl Gates {
    pub(crate) fn open(self) -> bool {
        self.checker && self.compat && self.sized && self.capacity && self.previous
    }
}

/// Whether a wanted frame is runnable: wanted, not failed, and every gate open.
pub(crate) fn frame_runnable(dirty: bool, failed: bool, gates: Gates) -> bool {
    dirty && !failed && gates.open()
}

/// What decides how long an idle thread waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IdleFacts {
    /// An upload batch, a submitted frame, release work or a present-ledger fence is outstanding.
    pub(crate) gpu_outstanding: bool,
    /// A swap-chain creation retry is pending: the moment it is due.
    pub(crate) retry_at: Option<Instant>,
    /// A present's timing feedback is pending: the thread polls for it at least every 50 ms.
    pub(crate) presentation_pending: bool,
}

/// The idle wait's deadline and what bounds it: the earliest of the pending creation retry and `now` + 1 ms (only while
/// GPU work is outstanding); `None` when neither exists, which is a wait without a bound.
pub(crate) fn idle_deadline(now: Instant, facts: IdleFacts) -> Option<(Instant, WaitKind)> {
    let poll = facts.gpu_outstanding.then(|| now + GPU_POLL);
    let feedback = facts
        .presentation_pending
        .then(|| now + Duration::from_millis(PRESENTATION_POLL_MS));
    // The earliest of the three; on a tie the retry, then the GPU poll, then the feedback poll.
    let mut best: Option<(Instant, WaitKind)> = None;
    for candidate in [
        facts.retry_at.map(|at| (at, WaitKind::RetryDeadline)),
        poll.map(|at| (at, WaitKind::GpuPoll)),
        feedback.map(|at| (at, WaitKind::PresentationPoll)),
    ]
    .into_iter()
    .flatten()
    {
        if best.is_none_or(|(at, _)| candidate.0 < at) {
            best = Some(candidate);
        }
    }
    best
}

/// Where the frame being built stands with its boundary pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameBoundary {
    /// The next attempt runs the boundary pass first.
    Due,
    /// The pass ran; a retry of the step goes straight to the step.
    Passed,
}

/// The device objects and the present state of the thread.
#[expect(
    clippy::struct_excessive_bools,
    reason = "the thread's independent state flags, each read on its own"
)]
struct Core<'a> {
    shared: &'a Shared,
    hooks: TestHooks,
    gpu: Gpu,
    ledger: Ledger,
    queue: ManuallyDrop<RenderQueue>,
    context: ManuallyDrop<Arc<VulkanContext>>,
    buffer: InstanceBuffer,
    pipeline: Option<ScenePipeline>,
    bindings: SceneBindings,
    limits: SceneLimits,
    image_count: u32,
    first_reported: bool,
    failed: bool,
    presented: u64,
    rebuild_wanted: bool,
    suboptimal_pending: bool,
    creation_backoff: Duration,
    creation_retry_at: Option<Instant>,
    creation_failed_epoch: u64,
    observer: Option<Arc<Observer>>,
    /// The legacy quad's bookkeeping (its textures and staging buffers, by proof number).
    residency: Residency,
    /// The map's bookkeeping (its input and target, by proof number) and its refusal episode.
    map: MapDriver,
    /// The surface's format is one textured drawing supports.
    quad_supported: bool,
    /// A submitted frame's copy waits for its proof: the generation it drew.
    capture_waiting: Option<CaptureWait>,
    notice_given: bool,
    /// The number of the last frame submitted: the next frame is built only once its proof is recorded.
    previous: Option<u64>,
    /// The generation of the frame being drawn.
    frame_generation: Option<u64>,
    checker_resident: bool,
    /// The frame timing: the marks, the GPU timestamps and the presentation feedback (milestone 5.5, issue 6, part B).
    timing: Timing,
}

struct SceneRun<'a> {
    core: Core<'a>,
    scene: Box<dyn SceneObject>,
    boundary: FrameBoundary,
}

fn run(
    shared: &Arc<Shared>,
    setup: &SceneSetup,
    surface: vk::SurfaceKHR,
    hooks: TestHooks,
) -> Outcome {
    let observer = hooks.observer.clone();
    let context = setup.0.context();
    if !context.presents() {
        super::fail_setup(
            shared,
            observer.as_deref(),
            "the context was not made for a surface".to_owned(),
        );
        return Outcome::Proven;
    }
    let queue = match context.take_queue() {
        Ok(queue) => queue,
        Err(error) => {
            super::fail_setup(shared, observer.as_deref(), error.to_string());
            return Outcome::Proven;
        }
    };
    let mut gpu = Gpu::on_context(&context, surface, observer.clone());
    gpu.extent_override.clone_from(&hooks.surface_extent);
    gpu.capture_usage = hooks.capture_frames.is_some();
    let (ledger, image_count) = match device_setup(&mut gpu, &hooks) {
        Ok(made) => made,
        Err(fatal) => {
            super::fail_setup(shared, observer.as_deref(), fatal.0);
            // Setup is partial and nothing was ever submitted: destroy exactly what exists.
            gpu.destroy_all();
            gpu.release_holders();
            return Outcome::Proven;
        }
    };
    let limits = setup.0.limits();
    let (buffer, timing) = match start_objects(shared, setup, &mut gpu, &context, limits) {
        Ok(made) => made,
        Err(message) => {
            super::fail_setup(shared, observer.as_deref(), message);
            gpu.destroy_all();
            gpu.release_holders();
            return Outcome::Proven;
        }
    };
    let mark = texture_marker(shared);
    let mut scene = match setup.0.start(wakes_of(&mark), hooks.scene.tickets.clone()) {
        Ok(scene) => scene,
        Err(error) => {
            super::fail_setup(shared, observer.as_deref(), error.to_string());
            let mut buffer = buffer;
            buffer.destroy();
            gpu.destroy_all();
            gpu.release_holders();
            return Outcome::Proven;
        }
    };
    let bindings = scene.bindings();
    // How the textures are bound, once, to the main thread (the bindless table, or the logged fallback), and a wake as after
    // a report.
    if let Some(notice) = scene.binding_notice() {
        *lock(&shared.binding_notice) = Some(notice);
        shared.wake();
    }
    let mut core = Core {
        shared,
        hooks,
        gpu,
        ledger,
        queue: ManuallyDrop::new(queue),
        context: ManuallyDrop::new(context),
        buffer,
        pipeline: None,
        bindings,
        limits,
        image_count,
        first_reported: false,
        failed: false,
        presented: 0,
        rebuild_wanted: false,
        suboptimal_pending: false,
        creation_backoff: BACKOFF_START,
        creation_retry_at: None,
        creation_failed_epoch: 0,
        observer,
        residency: Residency::default(),
        map: MapDriver::default(),
        quad_supported: false,
        capture_waiting: None,
        notice_given: false,
        previous: None,
        frame_generation: None,
        checker_resident: false,
        timing,
    };
    start_pipelines(&mut core);
    let mut run = SceneRun {
        core,
        scene,
        boundary: FrameBoundary::Due,
    };
    run.core.publish();
    run.frames();
    run.teardown()
}

/// The instance buffer and the frame timing, made before the scene starts.
fn start_objects(
    shared: &Shared,
    setup: &SceneSetup,
    gpu: &mut Gpu,
    context: &Arc<VulkanContext>,
    limits: SceneLimits,
) -> Result<(InstanceBuffer, Timing), String> {
    let timing = timing_state(shared, gpu, context)?;
    let buffer = instance_buffer(setup, context, limits).map_err(|error| error.to_string())?;
    Ok((buffer, timing))
}

/// The frame timing for the run: the timestamp queries (when the queue family has valid bits) and the sources the reading will say
/// are unavailable, fixed for the run.
fn timing_state(shared: &Shared, gpu: &mut Gpu, context: &VulkanContext) -> Result<Timing, String> {
    let caps = context.timing_caps();
    gpu.create_timestamps(caps.timestamp_valid_bits)
        .map_err(|(call, code)| format!("{call} failed: {code:?}"))?;
    let timing = Timing::new(
        caps.timestamp_valid_bits,
        caps.timestamp_period,
        caps.display_timing,
    );
    let mut recorder = shared.metrics.recorder();
    recorder.gpu_unavailable = timing.gpu_unavailable();
    recorder.presentation_unavailable = timing.presentation_unavailable();
    drop(recorder);
    Ok(timing)
}

/// The instance buffer for the scene's bounds. Its layout depends on the binding mode the ledger will choose (the bindless record
/// carries the slot, padded to the queried stride alignment), decided by the same pure rows before the buffer is made;
/// `start_pipelines` checks it against what the ledger then did.
fn instance_buffer(
    setup: &SceneSetup,
    context: &Arc<VulkanContext>,
    limits: SceneLimits,
) -> Result<InstanceBuffer, Error> {
    let layout = setup.0.instance_layout()?;
    InstanceBuffer::create(
        context,
        layout,
        limits.max_quads,
        limits.binding_geometry_bytes,
    )
}

/// Creates the pipelines: the scene's, and the legacy quad's. They exist only on a swap chain whose format the textured
/// drawing is exact on; anywhere else scene content is skipped with the once-per-run notice and clearing continues.
fn start_pipelines(core: &mut Core<'_>) {
    core.quad_supported = format_supported(core.gpu.format.format);
    if core.bindings.bindless != core.buffer.layout.has_slot() {
        // The layout was decided before the ledger chose its mode; the two use the same rows, so this is a programming error.
        core.fail(
            "the instance layout does not match the texture binding mode the ledger chose"
                .to_owned(),
        );
        return;
    }
    if core.quad_supported
        && let Some(render_pass) = core.gpu.render_pass
    {
        match ScenePipeline::create(
            &core.gpu.device,
            render_pass,
            core.bindings.layout,
            core.bindings.bindless,
            core.buffer.layout,
        ) {
            Ok(pipeline) => core.pipeline = Some(pipeline),
            Err(error) => core.fail(error.to_string()),
        }
        // The legacy quad's pipeline objects too (the quad is drawn first, by today's path, when a frame carries one).
        if let Err(call_failure) = core
            .gpu
            .create_quad_pipeline(core.hooks.quad_faults.pipeline)
        {
            core.fail(failure(call_failure).0);
        }
    }
}

/// Creates the command pool, the render pass and the fixed pools; sizes them from the surface's image count.
fn device_setup(gpu: &mut Gpu, hooks: &TestHooks) -> Result<(Ledger, u32), Fatal> {
    gpu.create_commands().map_err(failure)?;
    let caps = gpu.capabilities().map_err(failure)?;
    let passed = gpu.create_render_pass(hooks.forced_surface_formats.as_deref());
    if hooks.forced_surface_formats.is_some()
        && let Some(observer) = &gpu.observer
    {
        observer.push(Event::Formats {
            offered: gpu.offered_formats.clone(),
            chosen: gpu.format.format,
        });
    }
    passed.map_err(failure)?;
    let mut image_count = caps.min_image_count + 1;
    if caps.max_image_count != 0 {
        image_count = image_count.min(caps.max_image_count);
    }
    // Derived from the image count: the swap chain's images plus the retired swap chain's.
    let pool = 2 * image_count as usize;
    let pools = gpu.create_pools(pool, pool, POOL_FENCES).map_err(failure)?;
    let slots = pools
        .slots
        .into_iter()
        .map(|(semaphore, fence)| PresentSlot { semaphore, fence })
        .collect();
    Ok((Ledger::new(pools.acquire, slots, pools.fences), image_count))
}

/// The handle that marks "texture work pending" under the slot's mutex and signals the render thread. It holds the
/// presenter weakly.
pub(crate) fn texture_marker(shared: &Arc<Shared>) -> Arc<dyn Fn() + Send + Sync> {
    let weak = Arc::downgrade(shared);
    Arc::new(move || {
        if let Some(shared) = weak.upgrade() {
            let mut slot = lock(&shared.slot);
            slot.texture_work = true;
            drop(slot);
            shared.signal.notify_all();
        }
    })
}
