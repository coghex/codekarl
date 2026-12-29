//! Render-thread entry point, state machine struct [`Loop`], setup, rollback and C callbacks.

use std::collections::VecDeque;
use std::ffi::{c_char, c_void};
use std::mem::ManuallyDrop;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use crate::batch::{FrameCounters, INSTANCE_STRIDE, InstanceRecord};
use crate::frame::SceneStats;
use crate::metrics::{FrameMarks, Recorder};
use crate::quad::{MetalQuadSlot, PixelSource};
use crate::scene::{CompatStats, FrameSeam, Scene, SceneLimits, SceneSetup, wakes_of};
use crate::textures::MetalContext;
use crate::{Error, message, unwind};

use super::ffi::{
    Core, NativeTiming, ck_pr_instance_buffer_contents, ck_pr_instance_buffer_setup,
    ck_pr_quad_setup, ck_pr_release_all, ck_pr_set_check_pause, ck_pr_setup,
};
use super::{
    CleanupResult, PauseSite, PresenterReport, QUAD_LIBRARY, Shared, TestHooks, TimingProbe,
    keep_shown_time, lock, texture_marker,
};

/// The render thread: runs the presenter and publishes its cleanup result. A panic is caught here and
/// gives `Unproven` with every holder kept (the core is a raw pointer with no `Drop`).
pub(super) fn render_main(shared: &Arc<Shared>, core: Core, hooks: TestHooks) {
    if let Some(started) = &hooks.thread_started {
        started.store(true, Ordering::SeqCst);
    }
    let quads = hooks.quads.clone();
    let scene = hooks.scene.clone();
    let outcome = catch_unwind(AssertUnwindSafe(|| run(shared, core, hooks)));
    finish(shared, quads.as_deref(), scene.as_ref(), outcome);
}

/// What the render thread does once `run` is over, however it ended: a panic (its payload is disposed of,
/// never dropped implicitly, so that no payload can end the thread before this is done) is `Unproven` with
/// every holder kept; the quad slot stops waking the presenter; the result is stored; the wake is called.
pub(super) fn finish(
    shared: &Shared,
    quads: Option<&MetalQuadSlot>,
    scene: Option<&SceneSetup>,
    outcome: Result<CleanupResult, unwind::Payload>,
) {
    let result = match outcome {
        Ok(result) => result,
        Err(payload) => {
            unwind::dispose(payload);
            CleanupResult::Unproven {
                reason: "the render thread panicked; everything it owned was kept".to_owned(),
            }
        }
    };
    if let Some(quads) = quads {
        // The presenter is over: the slot stops waking it.
        quads.clear_wake();
    }
    if let Some(scene) = scene {
        scene.0.clear_wake();
    }
    *lock(&shared.result) = Some(result);
    shared.wake();
}

/// What the render thread keeps while it runs.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent latches of the render thread's progress, each documented"
)]
pub(super) struct Loop<'a> {
    pub(super) shared: &'a Shared,
    pub(super) core: Core,
    pub(super) hooks: TestHooks,
    pub(super) first_reported: bool,
    pub(super) failed: bool,
    pub(super) committed: u64,
    /// The `OutstandingFirst` order was applied once.
    pub(super) adverse_done: bool,
    /// The colour of the frame step in progress.
    pub(super) last_clear: Option<[f32; 3]>,
    /// The quad slot, if the presenter was started with one.
    pub(super) quads: Option<Arc<MetalQuadSlot>>,
    /// The image of the resident quad texture, by identity. Weak: it keeps the source's allocation (so its
    /// address is not reused for another image) but not its pixels.
    /// together with the layout it was uploaded as (width and height): the same source described with a
    /// different layout is a different texture.
    pub(super) resident: Option<(Weak<dyn PixelSource>, u32, u32)>,
    /// The generation of the map input whose images the native core holds (`None`: none yet). A frame whose map has another
    /// generation hands the grids to the native step, which makes them resident.
    pub(super) map_resident: Option<u64>,
    /// The last attempt to make the map's images was refused (and the publisher told): the first success is told too.
    pub(super) map_refusing: bool,
    /// The size of the map target the native core holds (`None`: none yet).
    pub(super) map_target: Option<[u32; 2]>,
    /// The generation to record when the frame in progress is committed.
    pub(super) pending_generation: Option<u64>,
    /// The texture scene (store, ledger, driver), if the presenter was started with one.
    pub(super) scene: Option<Box<dyn Scene>>,
    /// The scene's instance buffer, if the presenter was started with a scene.
    pub(super) instances: Option<InstanceBuffer>,
    /// Whether the checker is resident: always true without a scene; with one, **no frame is taken before it is**.
    pub(super) checker_resident: bool,
    /// The frame completion gate of a test, as a pointer a late handler may read: one share of its `Arc` is deliberately
    /// leaked (once), so the pointer stays valid however long after the presenter a handler runs. Null in production.
    pub(super) frame_gate: *const AtomicI32,
    /// The device context, never dropped implicitly (see `run`).
    pub(super) context: Option<ManuallyDrop<Arc<MetalContext>>>,
    /// Whether the frame boundary pass already ran for the frame now being retried (a busy, skipped or abandoned
    /// step is attempted again): a boundary is once per frame built, not once per attempt.
    pub(super) boundary: FrameBoundary,
    /// The frame-timing marks of the step in progress (`t0` .. `t5`, `CLOCK_UPTIME_RAW` nanoseconds) and its scene counters.
    pub(super) marks: FrameMarks,
    /// The clock read just before the step's command buffer was committed (zero until one was): a drawable cannot be shown before it.
    pub(super) submitted: u64,
    pub(super) step_counters: Option<FrameCounters>,
    /// Presentation results a test asked to be kept back (`TestHooks::hold_presentations`); empty in every other run.
    pub(super) held_presentations: Vec<NativeTiming>,
    /// When the thread last took a frame to start (`None`: not yet), the reference of the frame-rate limit (CK-313).
    pub(super) last_frame_start: Option<Instant>,
}

/// What the frame-rate limit made of a wanted frame.
pub(super) enum Hold {
    /// The frame may start now.
    Go,
    /// The stop was requested.
    Stop,
    /// Pending texture work runs first; the frame stays wanted.
    Texture,
    /// The thread waited (or must look again): the loop starts over.
    Waited,
}

/// Where the frame being built stands with its boundary pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FrameBoundary {
    /// The next attempt runs the boundary pass first.
    Due,
    /// The pass ran; a retry of the step goes straight to the step.
    Passed,
}

/// What the render thread does next.
pub(super) enum Work {
    /// A frame, with the latest colour and size.
    Frame([f32; 3], (u32, u32)),
    /// An ordinary texture pass.
    Texture,
}

/// Notes one release step for the tests.
pub(super) fn released(log: Option<&Arc<Mutex<Vec<&'static str>>>>, step: &'static str) {
    if let Some(log) = log {
        lock(log).push(step);
    }
}

pub(super) fn text(buffer: &[u8]) -> String {
    message(buffer).to_string()
}

#[expect(
    clippy::too_many_lines,
    reason = "the presenter thread's setup, its error paths and the loop's construction read best together"
)]
pub(super) fn run(shared: &Arc<Shared>, core: Core, hooks: TestHooks) -> CleanupResult {
    let (width, height) = lock(&shared.slot).size;
    let mut error = [0_u8; 512];
    // The device context: the caller's for a scene presenter, else one made here, where the device and queue used to
    // be made (a missing device is the same `Failed` report from this thread, not a `start` error). It is never
    // dropped implicitly - a thread that unwinds, or an unproven end, keeps it - and is released last, on a proven
    // end only.
    let made = if hooks.fail_setup {
        Err(Error("No Metal device is available".to_owned()))
    } else if let Some(setup) = &hooks.scene {
        Ok(setup.0.context())
    } else {
        MetalContext::new()
    };
    let (context, mut failure) = match made {
        Ok(context) => (Some(ManuallyDrop::new(context)), None),
        Err(error) => (None, Some(error.to_string())),
    };
    if let Some(context) = context.as_ref() {
        // SAFETY: `core` is live and used on this thread only; the context is live and outlives the core; `error`
        // is valid for `error.len()` bytes.
        let setup = unsafe {
            ck_pr_setup(
                core.0.as_ptr(),
                context.raw(),
                width,
                height,
                error.as_mut_ptr().cast::<c_char>(),
                error.len(),
            )
        };
        failure = (setup != 0).then(|| text(&error));
    }
    // The store and ledger start on the context during setup, once the device and layer are set up.
    let mut scene: Option<Box<dyn Scene>> = None;
    if failure.is_none()
        && let Some(setup) = &hooks.scene
    {
        match setup
            .0
            .start(wakes_of(&texture_marker(shared)), hooks.ticket_log.clone())
        {
            Ok(started) => scene = Some(started),
            Err(started) => failure = Some(started.to_string()),
        }
    }
    if failure.is_none() && (hooks.quads.is_some() || scene.is_some()) {
        // SAFETY: `core` is live and used on this thread only; the library bytes and `error` are valid for the
        // call.
        let quad_setup = unsafe {
            ck_pr_quad_setup(
                core.0.as_ptr(),
                QUAD_LIBRARY.as_ptr(),
                QUAD_LIBRARY.len(),
                i32::from(hooks.fail_pipeline),
                error.as_mut_ptr().cast::<c_char>(),
                error.len(),
            )
        };
        failure = (quad_setup != 0).then(|| text(&error));
    }
    // The scene's one instance buffer, sized for the scene, the top layer and one compatibility instance, charged to
    // `binding_geometry_bytes` at its measured allocation. A configuration that does not fit is refused before any frame.
    let mut instances = None;
    if failure.is_none()
        && let Some(setup) = &hooks.scene
    {
        match instance_buffer(shared, core, setup.0.limits()) {
            Ok(buffer) => instances = Some(buffer),
            Err(reason) => failure = Some(reason),
        }
    }
    if let Some(message) = failure {
        shared.report(PresenterReport::Failed { message });
        return match scene {
            // A failure before the store started: nothing concurrent exists, nothing has been drawn, so nothing is
            // outstanding: release what setup made and end at once.
            None => {
                // SAFETY: nothing else uses the core; no token can be outstanding.
                unsafe { ck_pr_release_all(core.0.as_ptr()) };
                if let Some(context) = context {
                    drop(ManuallyDrop::into_inner(context));
                }
                shared.wake();
                CleanupResult::Proven
            }
            // A failure after the store started: its worker may be running, so the premise is gone - prove first.
            Some(scene) => roll_back(shared, core, context, scene, hooks.release_log.as_ref()),
        };
    }
    arm_check_pause(core, &hooks);
    let quads = hooks.quads.clone();
    let frame_gate = leak_frame_gate(&hooks);
    let mut state = Loop {
        shared,
        core,
        hooks,
        first_reported: false,
        failed: false,
        committed: 0,
        adverse_done: false,
        last_clear: None,
        quads,
        resident: None,
        map_resident: None,
        map_refusing: false,
        map_target: None,
        pending_generation: None,
        checker_resident: scene.is_none(),
        frame_gate,
        scene,
        instances,
        context,
        boundary: FrameBoundary::Due,
        marks: FrameMarks::default(),
        step_counters: None,
        submitted: 0,
        held_presentations: Vec::new(),
        last_frame_start: None,
    };
    state.frames();
    state.teardown()
}

/// The frame completion gate of a test as a pointer a late handler may read: one share of its `Arc` is deliberately leaked
/// (once per presenter), so the pointer stays valid however long after the presenter a handler runs. Null in production.
pub(super) fn leak_frame_gate(hooks: &TestHooks) -> *const AtomicI32 {
    hooks
        .frame_completion_gate
        .as_ref()
        .map_or(std::ptr::null(), |gate| Arc::into_raw(Arc::clone(gate)))
}

/// Arms the test hook's one-shot pause in the native core, if the hooks ask for one.
pub(super) fn arm_check_pause(core: Core, hooks: &TestHooks) {
    if hooks.pause_site != PauseSite::Nowhere {
        let pause = i32::try_from(hooks.pause_for.as_millis()).unwrap_or(i32::MAX);
        // SAFETY: the core is live and used on this thread only; it arms a one-shot test pause.
        unsafe { ck_pr_set_check_pause(core.0.as_ptr(), hooks.pause_site.code(), pause) };
    }
}

/// The instance buffer a scene presenter writes: where it lives and how many instances it holds.
#[derive(Clone, Copy)]
pub(super) struct InstanceBuffer {
    pub(super) base: NonNull<InstanceRecord>,
    pub(super) capacity: usize,
    pub(super) scene_capacity: usize,
}

/// Creates the instance buffer and charges it. The size is computed with checked arithmetic and must fit
/// `binding_geometry_bytes` both as asked for and as measured (`allocatedSize`, alignment included); a refusal names both
/// numbers.
pub(super) fn instance_buffer(
    shared: &Shared,
    core: Core,
    limits: SceneLimits,
) -> Result<InstanceBuffer, String> {
    let capacity = limits
        .max_quads
        .checked_add(crate::frame::TOP_LAYER_MAX_QUADS)
        .and_then(|capacity| capacity.checked_add(crate::frame::COMPAT_INSTANCE_ALLOWANCE))
        .ok_or_else(|| {
            "scene, top-layer and compatibility instance capacity overflow".to_owned()
        })?;
    let wanted = capacity
        .checked_mul(INSTANCE_STRIDE)
        .and_then(|bytes| u64::try_from(bytes).ok())
        .filter(|bytes| *bytes != 0)
        .ok_or_else(|| {
            format!(
                "scene, top-layer and compatibility capacity {capacity} instances of {INSTANCE_STRIDE} bytes is not a valid instance buffer size"
            )
        })?;
    if wanted > limits.binding_geometry_bytes {
        return Err(format!(
            "the instance buffer for max_quads {} plus {} top-layer slots and {} compatibility slot needs {wanted} bytes, over the binding_geometry_bytes budget of {}",
            limits.max_quads,
            crate::frame::TOP_LAYER_MAX_QUADS,
            crate::frame::COMPAT_INSTANCE_ALLOWANCE,
            limits.binding_geometry_bytes
        ));
    }
    let mut allocated = 0_u64;
    let mut error = [0_u8; 512];
    // SAFETY: `core` is live and used on this thread only; `allocated` and `error` are valid for the call.
    let created = unsafe {
        ck_pr_instance_buffer_setup(
            core.0.as_ptr(),
            wanted,
            &raw mut allocated,
            error.as_mut_ptr().cast::<c_char>(),
            error.len(),
        )
    };
    if created != 0 {
        return Err(text(&error));
    }
    {
        let mut stats = lock(&shared.scene_stats);
        stats.instance_buffer_bytes = wanted;
        stats.instance_buffer_allocated = allocated;
        stats.binding_geometry_bytes = limits.binding_geometry_bytes;
    }
    if allocated > limits.binding_geometry_bytes {
        return Err(format!(
            "the instance buffer for scene, top-layer and compatibility capacity {capacity} measured {allocated} bytes (allocatedSize), over the binding_geometry_bytes budget of {}",
            limits.binding_geometry_bytes
        ));
    }
    // SAFETY: `core` is live; the buffer was just created and is kept until the explicit release.
    let contents = unsafe { ck_pr_instance_buffer_contents(core.0.as_ptr()) };
    NonNull::new(contents.cast::<InstanceRecord>())
        .map(|base| InstanceBuffer {
            base,
            capacity,
            scene_capacity: limits.max_quads,
        })
        .ok_or_else(|| "the instance buffer has no CPU-visible contents".to_owned())
}

/// Copies the upload store's cumulative counters and byte high-water marks into the scene stats. It only **reads** the ledger's
/// statistics (no submit, poll, reap or release), so it is allowed wherever the presenter may look at the store, the `Ending`
/// pass and the proof loop included. The peaks never decrease, so publishing again only adds what was charged since.
///
/// The published figures are the store's as of the presenter's **last look**: every pass with a scene (a failing one and the
/// `Ending` one too), once more right before the store is released, and once more before it is forgotten when the end is
/// `Unproven`. A worker the presenter could not prove finished (the `Unproven` end keeps it running) may still charge after
/// that last look, so for an unproven end the figures are a lower bound, not a completed-run maximum.
pub(super) fn publish_upload_counters(shared: &Shared, scene: &dyn Scene) {
    let uploads = scene.uploads();
    let mut stats = lock(&shared.scene_stats);
    stats.textures_ready = uploads.adopted;
    stats.first_ready_ns = uploads.first_adopted_ns;
    stats.last_ready_ns = uploads.last_adopted_ns;
    stats.textures_created = uploads.textures_created;
    stats.uploads_submitted = uploads.uploads_submitted;
    stats.uploads_completed = uploads.uploads_completed;
    stats.upload_texture_bytes_peak = uploads.texture_bytes_peak;
    stats.upload_staging_bytes_peak = uploads.staging_bytes_peak;
}

pub(super) fn publish_compat_stats(stats: &mut SceneStats, counters: CompatStats) {
    stats.gate_holds = counters.gate_holds;
    stats.gate_longest_hold_micros = counters.gate_longest_hold_micros;
    stats.held_compat_frames = counters.held_frames;
    stats.held_compat_revision = counters.held_revision;
    stats.compat_upload_failures = counters.upload_failures;
}

/// A setup that failed after the store started (r3, F1): the presenter has reported `Failed`; it asks the store to
/// stop and proves the store and ledger against a deadline formed now (now plus the stop budget). Only with a
/// complete proof does it release everything and end `Proven`; otherwise it retains the whole graph (the store, the
/// ledger, the presenter's holders, the context, the layer retain) and ends `Unproven`.
pub(super) fn roll_back(
    shared: &Shared,
    core: Core,
    context: Option<ManuallyDrop<Arc<MetalContext>>>,
    mut scene: Box<dyn Scene>,
    log: Option<&Arc<Mutex<Vec<&'static str>>>>,
) -> CleanupResult {
    let deadline = Instant::now() + shared.stop_budget;
    loop {
        match scene.prove() {
            None => {
                // The last look at the store's counters, before it is released (or, on a refused release, forgotten).
                publish_upload_counters(shared, &*scene);
                if let Err(reason) = scene.release() {
                    std::mem::forget(scene);
                    return CleanupResult::Unproven {
                        reason: format!(
                            "the setup failed and the texture store could not be released ({reason}); everything was kept"
                        ),
                    };
                }
                released(log, "store_and_ledger");
                // SAFETY: the store and ledger are proven finished and released; nothing was drawn, so no token of
                // the core is outstanding; nothing else uses the core.
                unsafe { ck_pr_release_all(core.0.as_ptr()) };
                released(log, "presenter");
                drop(scene);
                if let Some(context) = context {
                    released(log, "context");
                    drop(ManuallyDrop::into_inner(context));
                }
                shared.wake();
                return CleanupResult::Proven;
            }
            Some(outstanding) => {
                if Instant::now() >= deadline {
                    // Retained: the store, the ledger, the presenter's holders, the context and the layer retain.
                    publish_upload_counters(shared, &*scene);
                    std::mem::forget(scene);
                    return CleanupResult::Unproven {
                        reason: format!(
                            "the setup failed after the texture store started and its end was not proven by the deadline ({outstanding}); the device, queue, layer, store and ledger were kept"
                        ),
                    };
                }
                thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

pub(super) fn observer_presented_short(state: &Loop<'_>) -> bool {
    state.hooks.observer.as_ref().is_some_and(|observer| {
        observer.presented_handlers_run() < i64::try_from(state.committed).unwrap_or(0)
    })
}

/// Records one consumed timing result in the render thread's ingest path.
pub(super) fn apply_timing(
    metrics: &mut Recorder,
    sample: &NativeTiming,
    timing_override: Option<&TimingProbe>,
    shown_times: &Mutex<VecDeque<u64>>,
) {
    let (a, b) = timing_override.map_or((sample.a, sample.b), |probe| {
        (probe.0)(sample.kind, sample.t5, sample.a, sample.b)
    });
    match sample.kind {
        1 => metrics.gpu(sample.t5, a, b),
        2 => {
            metrics.presented(sample.t5, a);
            keep_shown_time(shown_times, a);
        }
        _ => {}
    }
}

/// Writes `text` into the native message buffer, truncated, NUL-terminated.
pub(super) fn write_message(buffer: *mut c_char, capacity: usize, text: &str) {
    if buffer.is_null() || capacity == 0 {
        return;
    }
    let bytes = text.as_bytes();
    let length = bytes.len().min(capacity - 1);
    // SAFETY: `buffer` is valid for `capacity` writable bytes (the native caller's array) and nothing else uses it
    // while this call runs.
    let target = unsafe { std::slice::from_raw_parts_mut(buffer.cast::<u8>(), capacity) };
    target[..length].copy_from_slice(&bytes[..length]);
    target[length] = 0;
}

/// The native frame step's request for its ledger token (`CKPrTicket::prepare`), made on the render thread inside
/// the step, after the frame is encoded and before the commit. It never unwinds into native code.
pub(super) unsafe extern "C" fn prepare_ticket(
    userdata: *mut c_void,
    error: *mut c_char,
    capacity: usize,
) -> *mut c_void {
    // SAFETY: `userdata` is the address of the `&mut dyn FrameSeam` the frame step holds, valid for the whole
    // native call that made this one, which runs on this thread only.
    let seam = unsafe { &mut *userdata.cast::<&mut dyn FrameSeam>() };
    match catch_unwind(AssertUnwindSafe(|| seam.prepare())) {
        Ok(Ok(token)) => token,
        Ok(Err(refusal)) => {
            write_message(error, capacity, &refusal);
            std::ptr::null_mut()
        }
        Err(payload) => {
            unwind::dispose(payload);
            write_message(error, capacity, "the ticket preparation panicked");
            std::ptr::null_mut()
        }
    }
}
