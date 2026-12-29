//! The main-thread [`MetalPresenter`] handle: startup, configuration, metrics and teardown.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::hash::Hash;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::bindless::BindlessLimits;
use crate::frame::{MetalFrameSlot, SceneStats};
use crate::ledger::LedgerLimits;
use crate::metrics::{EndError, FrameStats, MetricsWindow, Recorder, RequestError, now_ns};
use crate::quad::MetalQuadSlot;
use crate::scene::{SceneLimits, SceneSetup, TextureDriver};
use crate::textures::{MetalContext, TextureLimits};
use crate::{Error, unwind};

use super::ffi::{
    Core, ck_pr_core_new, ck_pr_layer_release, ck_pr_layer_retain, ck_pr_release_all,
};
use super::render_loop::render_main;
use super::{
    CleanupResult, FrameLimitSetter, METRICS_WAIT_SLICE, MetricsEndGuard, MetricsReading, Observer,
    POLL, PresentedTimesReader, PresenterReport, STOP_BUDGET, Shared, Slot, TestHooks, Wake, lock,
    set_display_sync_enabled, set_draw_every_refresh, set_frame_limit, texture_marker,
};

/// The Metal presenter's handle, driven from the main thread. Its methods never wait beyond a brief lock
/// to copy a small value. Dropping it sets the stop request and never waits; it does not join and
/// releases nothing the thread owns.
pub struct MetalPresenter {
    pub(super) shared: Arc<Shared>,
    #[cfg(feature = "test-support")]
    pub(super) observer: Arc<Observer>,
    pub(super) thread: Option<JoinHandle<()>>,
    pub(super) ended: Option<CleanupResult>,
}

impl std::fmt::Debug for MetalPresenter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("MetalPresenter")
    }
}

impl MetalPresenter {
    /// Spawns the render thread for `layer` and returns at once. The thread creates the device and queue,
    /// configures the layer and draws the first frame; a failure on the thread (no device, a failed
    /// configuration) comes through [`take_report`](Self::take_report) as `Failed`.
    ///
    /// `wake` is called on the render thread after each report and after its cleanup result. It must be
    /// short and must not block; a panic in it is caught and ignored and never changes a result already
    /// sent.
    ///
    /// # Errors
    ///
    /// `Err` means no thread was spawned and no GPU object exists (the retain on the layer is undone).
    ///
    /// # Safety
    ///
    /// `layer` must point to a live `CAMetalLayer` that stays alive at least until the presenter's end is
    /// proven ([`poll_end`](Self::poll_end) returned [`CleanupResult::Proven`]) or the process ends. The
    /// presenter takes its own retain on it and releases that retain only on a proven end.
    pub unsafe fn start(
        layer: *mut c_void,
        pixel_size: (u32, u32),
        clear: [f32; 3],
        wake: Wake,
    ) -> Result<Self, Error> {
        // SAFETY: the contract is this function's own.
        unsafe { Self::start_with_test_hooks(layer, pixel_size, clear, wake, TestHooks::default()) }
    }

    /// [`start`](Self::start) with a textured-quad slot: the render thread draws the slot's quad, if it holds
    /// one, over the clear in the same render pass, and reads the slot before its first frame.
    ///
    /// Everything else is as for `start`, which stays as it was and draws the clear only.
    ///
    /// # Errors
    ///
    /// As [`start`](Self::start).
    ///
    /// # Safety
    ///
    /// The same layer lifetime contract as [`start`](Self::start): `layer` must point to a live
    /// `CAMetalLayer` that stays alive at least until the presenter's end is proven or the process ends.
    pub unsafe fn start_2d(
        layer: *mut c_void,
        pixel_size: (u32, u32),
        clear: [f32; 3],
        wake: Wake,
        quads: Arc<MetalQuadSlot>,
    ) -> Result<Self, Error> {
        let hooks = TestHooks {
            quads: Some(quads),
            ..TestHooks::default()
        };
        // SAFETY: the contract is this function's own.
        unsafe { Self::start_with_test_hooks(layer, pixel_size, clear, wake, hooks) }
    }

    /// [`start_2d`](Self::start_2d), sharing its shown-time history with a reader obtained before start.
    ///
    /// # Safety
    ///
    /// The same layer lifetime contract as [`start_2d`](Self::start_2d).
    #[doc(hidden)]
    pub unsafe fn start_2d_with_times(
        layer: *mut c_void,
        pixel_size: (u32, u32),
        clear: [f32; 3],
        wake: Wake,
        quads: Arc<MetalQuadSlot>,
        reader: &PresentedTimesReader,
    ) -> Result<Self, Error> {
        let hooks = TestHooks {
            quads: Some(quads),
            ..TestHooks::default()
        };
        // SAFETY: the contract is this function's own.
        unsafe {
            Self::start_with_test_hooks_and_times(
                layer, pixel_size, clear, wake, hooks, reader, true,
            )
        }
    }

    /// **The ordinary baseline** (hidden): [`start_scene_bindless`](Self::start_scene_bindless) without the bindless table,
    /// drawing CK-116's per-texture batches (one draw per run of adjacent equal textures). It exists only so that the
    /// scale acceptance (M5-10b) can measure the same content before and after, and for the tests of the ordinary path; the
    /// application's composition never names it, and the hook-isolation guard rejects any reference to it there.
    ///
    /// [`start_2d`](Self::start_2d) on a shared device context, with the texture store, ledger and driver
    /// of milestone 5, drawing a scene. The render thread takes its device and queue from `context` (the caller's, created
    /// by [`MetalContext::new`]), starts the upload store and the revision ledger on that context during setup, uploads the
    /// checker, runs `driver` on itself at every frame boundary and whenever texture work wakes it, ends every frame's
    /// ledger ticket by the frame's fate, and proves the presenter, the store, the checker and every submitted upload and
    /// frame in **one** teardown before anything device-dependent is released.
    ///
    /// Each frame is the latest [`MetalFrame`](crate::MetalFrame) of `frames`: the clear, the legacy quad (below
    /// everything), then the scene's quads in painter order, each resolved on the render thread through the frame's ticket
    /// (a key with nothing shown draws the checker) and drawn as one instanced draw per run of adjacent equal textures.
    /// **No frame is committed until the checker is resident**: the window opens and the presenter starts at once, and the
    /// checker's upload completion alone makes the waiting first frame run. `limits` size the one instance buffer
    /// (scene `max_quads`, the top-layer allowance and one compatibility slot), whose measured allocation is charged to
    /// `binding_geometry_bytes`; a configuration that does not fit is a setup failure.
    ///
    /// # Errors
    ///
    /// As [`start`](Self::start).
    ///
    /// # Safety
    ///
    /// The same layer lifetime contract as [`start`](Self::start).
    #[expect(
        clippy::too_many_arguments,
        reason = "start_2d's arguments plus the context, the two limits and the driver the specification names"
    )]
    #[doc(hidden)]
    pub unsafe fn start_scene_ordinary_baseline<K, D>(
        layer: *mut c_void,
        pixel_size: (u32, u32),
        clear: [f32; 3],
        wake: Wake,
        frames: Arc<MetalFrameSlot<K>>,
        context: Arc<MetalContext>,
        texture_limits: TextureLimits,
        ledger_limits: LedgerLimits,
        limits: SceneLimits,
        driver: D,
    ) -> Result<Self, Error>
    where
        K: Copy + Eq + Hash + Send + 'static,
        D: TextureDriver<K> + 'static,
    {
        let hooks = TestHooks {
            scene: Some(SceneSetup::new(
                context,
                texture_limits,
                ledger_limits,
                limits,
                driver,
                frames,
                None,
                None,
            )),
            ..TestHooks::default()
        };
        // SAFETY: the contract is this function's own.
        unsafe { Self::start_with_test_hooks(layer, pixel_size, clear, wake, hooks) }
    }

    /// The scene presenter of the application: `bindless` names the table's slot count and the capacities it must cover
    /// (`BindlessLimits::validate`). The capability gate runs at setup and **a refusal is the presenter's `Failed` report with
    /// the gate's diagnostic** (the missing feature or limit and both values), with no fallback drawing; every scene frame is
    /// drawn through the table, one draw for the scene. There is no way to ask this entry for the ordinary per-texture
    /// path: that is the hidden `start_scene_ordinary_baseline`.
    ///
    /// # Errors
    ///
    /// As [`start`](Self::start).
    ///
    /// # Safety
    ///
    /// The same layer lifetime contract as [`start`](Self::start).
    #[expect(
        clippy::too_many_arguments,
        reason = "start_scene's arguments plus the bindless limits the specification names"
    )]
    pub unsafe fn start_scene_bindless<K, D>(
        layer: *mut c_void,
        pixel_size: (u32, u32),
        clear: [f32; 3],
        wake: Wake,
        frames: Arc<MetalFrameSlot<K>>,
        context: Arc<MetalContext>,
        texture_limits: TextureLimits,
        ledger_limits: LedgerLimits,
        bindless: BindlessLimits,
        limits: SceneLimits,
        driver: D,
    ) -> Result<Self, Error>
    where
        K: Copy + Eq + Hash + Send + 'static,
        D: TextureDriver<K> + 'static,
    {
        let hooks = TestHooks {
            scene: Some(SceneSetup::new_with_bindless_limits(
                context,
                texture_limits,
                ledger_limits,
                Some(bindless),
                limits,
                driver,
                frames,
                None,
                None,
            )),
            ..TestHooks::default()
        };
        // SAFETY: the contract is this function's own.
        unsafe { Self::start_with_test_hooks(layer, pixel_size, clear, wake, hooks) }
    }

    /// [`start_scene_bindless`](Self::start_scene_bindless) with a caller-owned reader created before the run.
    ///
    /// # Safety
    ///
    /// The same layer lifetime contract as [`start_scene_bindless`](Self::start_scene_bindless).
    #[expect(
        clippy::too_many_arguments,
        reason = "the scene, backend limits and pre-start timing handle are required by the existing entry"
    )]
    #[doc(hidden)]
    pub unsafe fn start_scene_bindless_with_times<K, D>(
        layer: *mut c_void,
        pixel_size: (u32, u32),
        clear: [f32; 3],
        wake: Wake,
        frames: Arc<MetalFrameSlot<K>>,
        context: Arc<MetalContext>,
        texture_limits: TextureLimits,
        ledger_limits: LedgerLimits,
        bindless: BindlessLimits,
        limits: SceneLimits,
        driver: D,
        reader: &PresentedTimesReader,
        display_sync_enabled: bool,
    ) -> Result<Self, Error>
    where
        K: Copy + Eq + Hash + Send + 'static,
        D: TextureDriver<K> + 'static,
    {
        let hooks = TestHooks {
            scene: Some(SceneSetup::new_with_bindless_limits(
                context,
                texture_limits,
                ledger_limits,
                Some(bindless),
                limits,
                driver,
                frames,
                None,
                None,
            )),
            ..TestHooks::default()
        };
        // SAFETY: this function has the same layer contract as start_scene_bindless.
        unsafe {
            Self::start_with_test_hooks_and_times(
                layer,
                pixel_size,
                clear,
                wake,
                hooks,
                reader,
                display_sync_enabled,
            )
        }
    }

    /// A handle that marks "texture work pending" and wakes the render thread, for the driver's owner to give its
    /// own producers (the resource service's upload and retirement wakes). It never blocks and holds the presenter
    /// weakly: it does nothing after the presenter ended.
    #[must_use]
    pub fn texture_wake(&self) -> Wake {
        texture_marker(&self.shared)
    }

    /// [`start`](Self::start) with faults injected by the tests. Not part of the interface.
    ///
    /// # Errors
    ///
    /// As [`start`](Self::start), and a forced `fail_start`.
    ///
    /// # Safety
    ///
    /// The same contract as [`start`](Self::start): `layer` must point to a live `CAMetalLayer` that stays
    /// alive until the end is proven or the process ends. `doc(hidden)` does not make the pointer safe.
    #[doc(hidden)]
    pub unsafe fn start_with_test_hooks(
        layer: *mut c_void,
        pixel_size: (u32, u32),
        clear: [f32; 3],
        wake: Wake,
        hooks: TestHooks,
    ) -> Result<Self, Error> {
        // SAFETY: preserves the caller's layer contract and uses a fresh history.
        unsafe {
            Self::start_with_test_hooks_and_times(
                layer,
                pixel_size,
                clear,
                wake,
                hooks,
                &PresentedTimesReader::default(),
                true,
            )
        }
    }

    /// Starts with a reader handle shared with the caller.
    ///
    /// # Safety
    ///
    /// The same layer lifetime contract as [`start_with_test_hooks`](Self::start_with_test_hooks).
    #[doc(hidden)]
    pub unsafe fn start_with_test_hooks_and_times(
        layer: *mut c_void,
        pixel_size: (u32, u32),
        clear: [f32; 3],
        wake: Wake,
        hooks: TestHooks,
        reader: &PresentedTimesReader,
        display_sync_enabled: bool,
    ) -> Result<Self, Error> {
        if layer.is_null() {
            return Err(Error("the layer pointer is null".to_owned()));
        }
        let observer = hooks
            .observer
            .clone()
            .unwrap_or_else(|| Arc::new(Observer::new()));
        // SAFETY: the caller promises `layer` is a live `CAMetalLayer`; this takes one retain on it.
        let retained = unsafe { ck_pr_layer_retain(layer, observer.raw.as_ptr()) };
        if hooks.fail_start {
            // SAFETY: undoes the retain just taken; nothing else holds it.
            unsafe { ck_pr_layer_release(retained, observer.raw.as_ptr()) };
            return Err(Error(
                "a forced failure before the thread was spawned".to_owned(),
            ));
        }
        // SAFETY: `retained` is the retain just taken, whose ownership passes to the core; the observer is
        // retained by the core and outlives it.
        let core = unsafe { ck_pr_core_new(retained, observer.raw.as_ptr()) };
        let Some(core) = NonNull::new(core).map(Core) else {
            // SAFETY: no core took the retain, so it is still ours to undo.
            unsafe { ck_pr_layer_release(retained, observer.raw.as_ptr()) };
            return Err(Error("the presenter core could not be created".to_owned()));
        };
        let shared = Arc::new(Shared {
            slot: Mutex::new(Slot {
                clear,
                size: pixel_size,
                dirty: true,
                draw_every_refresh: false,
                texture_work: false,
                stop: false,
                stop_deadline: None,
                metrics_check: false,
                frame_limit: None,
                display_sync_enabled,
                display_sync_pending: true,
            }),
            signal: Condvar::new(),
            reports: Mutex::new(VecDeque::new()),
            result: Mutex::new(None),
            wake,
            stop_budget: hooks.stop_budget.unwrap_or(STOP_BUDGET),
            drawn_generation: AtomicU64::new(0),
            drawn_any: AtomicBool::new(false),
            display_sync_applied: AtomicI32::new(-1),
            display_sync_wait: Mutex::new(()),
            display_sync_changed: Condvar::new(),
            scene_stats: Mutex::new(SceneStats::default()),
            metrics: Mutex::new(Recorder::default()),
            shown_times: Arc::clone(&reader.times),
            metrics_changed: Condvar::new(),
        });
        if let Some(setup) = &hooks.scene {
            // A frame published to the scene's slot wants a frame; the wake holds the presenter's state weakly. A frame
            // published before this point is read by the first frame, which the slot's initial `dirty` guarantees.
            let weak = Arc::downgrade(&shared);
            setup.0.register_wake(Arc::new(move || {
                if let Some(shared) = weak.upgrade() {
                    lock(&shared.slot).dirty = true;
                    shared.signal.notify_all();
                }
            }));
        }
        if let Some(quads) = &hooks.quads {
            // A change in the slot wants a frame. The wake holds the presenter's state weakly, so a slot that
            // outlives the presenter keeps nothing of it alive. A value published before this point is read by
            // the first frame, which the slot's initial `dirty` guarantees.
            let weak = Arc::downgrade(&shared);
            quads.register_wake(Arc::new(move || {
                if let Some(shared) = weak.upgrade() {
                    lock(&shared.slot).dirty = true;
                    shared.signal.notify_all();
                }
            }));
        }
        let thread_shared = Arc::clone(&shared);
        let spawned = thread::Builder::new()
            .name("ck-metal-render".to_owned())
            .spawn(move || render_main(&thread_shared, core, hooks));
        match spawned {
            Ok(thread) => Ok(Self {
                shared,
                #[cfg(feature = "test-support")]
                observer,
                thread: Some(thread),
                ended: None,
            }),
            Err(error) => {
                // SAFETY: no thread exists, so nothing but this function holds the core: releasing it
                // undoes the layer retain.
                unsafe { ck_pr_release_all(core.0.as_ptr()) };
                Err(Error(format!(
                    "the render thread could not be spawned: {error}"
                )))
            }
        }
    }

    /// Sets the clear colour (components 0..=1). A different colour gives one new frame.
    pub fn set_clear(&self, rgb: [f32; 3]) {
        let mut slot = lock(&self.shared.slot);
        // Bit-for-bit: a colour set again to the very same value is no change.
        if slot.clear.map(f32::to_bits) != rgb.map(f32::to_bits) {
            slot.clear = rgb;
            slot.dirty = true;
            drop(slot);
            self.shared.signal.notify_all();
        }
    }

    /// Sets the drawable's size in pixels (a zero dimension is ignored). A different size gives one new
    /// frame, with `drawableSize` set on the render thread first.
    pub fn set_pixel_size(&self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        let mut slot = lock(&self.shared.slot);
        if slot.size != (width, height) {
            slot.size = (width, height);
            slot.dirty = true;
            drop(slot);
            self.shared.signal.notify_all();
        }
    }

    /// Asks for a frame.
    pub fn request_redraw(&self) {
        lock(&self.shared.slot).dirty = true;
        self.shared.signal.notify_all();
    }

    /// Sets the frame-rate limit in frames per second (`None`: no limit, a frame per display refresh as before). With a limit of
    /// N the render thread starts no frame sooner than one N-th of a second after it started the frame before; a frame wanted
    /// sooner waits until then and is drawn once. Nothing is drawn that nothing wanted. A change applies from the next frame.
    pub fn set_frame_limit(&self, limit: Option<u32>) {
        set_frame_limit(&self.shared, limit);
    }

    /// A handle that sets the frame-rate limit and holds the presenter weakly: once the presenter ends it does nothing.
    #[must_use]
    pub fn frame_limit_setter(&self) -> FrameLimitSetter {
        let weak = Arc::downgrade(&self.shared);
        Arc::new(move |limit| {
            if let Some(shared) = weak.upgrade() {
                set_frame_limit(&shared, limit);
            }
        })
    }

    /// Sets continuous drawing until disabled or the presenter stops.
    pub fn set_draw_every_refresh(&self, enabled: bool) {
        set_draw_every_refresh(&self.shared, enabled);
    }

    /// Requests a layer display-sync change; the render thread applies it at its next boundary.
    pub fn set_vsync(&self, enabled: bool) {
        set_display_sync_enabled(&self.shared, enabled);
    }

    /// A weak setting handle: after the presenter stops, writes do nothing.
    #[must_use]
    pub fn vsync_setter(&self) -> Arc<dyn Fn(bool) + Send + Sync> {
        let weak = Arc::downgrade(&self.shared);
        Arc::new(move |enabled| {
            if let Some(shared) = weak.upgrade() {
                set_display_sync_enabled(&shared, enabled);
            }
        })
    }

    /// Waits for the render thread to read back the layer's actual display-sync property.
    #[doc(hidden)]
    pub fn wait_display_sync_enabled(&self, expected: bool, within: Duration) -> Option<bool> {
        let deadline = Instant::now() + within;
        let mut wait = lock(&self.shared.display_sync_wait);
        loop {
            let applied = self.shared.display_sync_applied.load(Ordering::Acquire);
            if applied >= 0 {
                let actual = applied != 0;
                if actual == expected {
                    return Some(actual);
                }
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            let (next, result) = self
                .shared
                .display_sync_changed
                .wait_timeout(wait, deadline - now)
                .unwrap_or_else(PoisonError::into_inner);
            wait = next;
            if result.timed_out() {
                let applied = self.shared.display_sync_applied.load(Ordering::Acquire);
                if applied >= 0 {
                    let actual = applied != 0;
                    if actual == expected {
                        return Some(actual);
                    }
                }
                return None;
            }
        }
    }

    /// A weak setting handle: after the presenter stops, writes do nothing.
    #[must_use]
    pub fn draw_every_refresh_setter(&self) -> Arc<dyn Fn(bool) + Send + Sync> {
        let weak = Arc::downgrade(&self.shared);
        Arc::new(move |enabled| {
            if let Some(shared) = weak.upgrade() {
                set_draw_every_refresh(&shared, enabled);
            }
        })
    }

    /// A reader of the latest 512 nonzero shown-frame times.
    #[must_use]
    pub fn presented_times_reader(&self) -> PresentedTimesReader {
        PresentedTimesReader {
            times: Arc::clone(&self.shared.shown_times),
        }
    }

    /// The scene presenter's counters and charges (all zero for a presenter without a scene): per committed frame the latest
    /// value and the peak, the instance buffer's measured allocation against `binding_geometry_bytes`, and the checker's
    /// baseline bytes. A single latest value, read without waiting.
    #[must_use]
    pub fn stats(&self) -> SceneStats {
        *lock(&self.shared.scene_stats)
    }

    /// Requests the common measurement window `window` (`[start, end)` on `CLOCK_UPTIME_RAW` nanoseconds, the same definition sent to
    /// every owner). The render thread adopts it at its next boundary (before its next frame step, or when this request wakes it) and
    /// publishes its adoption time ([`metrics_adopted`](Self::metrics_adopted)); a sample enters the window only by its **own
    /// timestamp** in `[start, end)`, whatever the adoption times.
    ///
    /// # Errors
    ///
    /// A request that overlaps the current window, whose id is not new or whose end is not after its start is refused and changes
    /// nothing.
    pub fn request_metrics(&self, window: MetricsWindow) -> Result<(), RequestError> {
        lock(&self.shared.metrics).windows.request(window)?;
        lock(&self.shared.slot).metrics_check = true;
        self.shared.signal.notify_all();
        Ok(())
    }

    /// Sets the end of window `id`, once (the application's run end).
    ///
    /// # Errors
    ///
    /// The window is unknown, already ended, or `end` is not after its start.
    pub fn end_metrics(&self, id: u32, end: u64) -> Result<(), EndError> {
        lock(&self.shared.metrics).windows.end(id, end)?;
        self.shared.metrics_changed.notify_all();
        Ok(())
    }

    /// When the render thread adopted window `id`, once it has.
    #[must_use]
    pub fn metrics_adopted(&self, id: u32) -> Option<u64> {
        lock(&self.shared.metrics).windows.adopted(id)
    }

    /// Holds the presenter's admission lock, so that an end can be set while the render thread admits nothing (see
    /// [`MetricsEndGuard`]). Hold it briefly; the render thread's recording waits for it.
    #[must_use]
    pub fn lock_metrics_end(&self) -> MetricsEndGuard<'_> {
        MetricsEndGuard {
            metrics: lock(&self.shared.metrics),
            changed: &self.shared.metrics_changed,
        }
    }

    /// The whole run's figures so far, every sample whatever its window.
    #[must_use]
    pub fn metrics_totals(&self) -> FrameStats {
        lock(&self.shared.metrics).totals.clone()
    }

    /// A copy of window `id` as it stands, without waiting. `None` for a window the presenter does not keep (it keeps the current and
    /// the last ended one).
    #[must_use]
    pub fn metrics_snapshot(&self, id: u32) -> Option<MetricsReading> {
        let metrics = lock(&self.shared.metrics);
        let window = metrics.windows.get(id)?.clone();
        let closing_pending = metrics.closing_pending(&window.window);
        Some(MetricsReading::of(
            window,
            metrics.timing_lost,
            false,
            metrics.evidence_lost(),
            closing_pending,
        ))
    }

    /// Window `id` once this owner has passed its end and the window's **outstanding** work (frames committed in it whose GPU time or
    /// presentation is not yet consumed) is zero, waiting at most `within` for that. A reading that is not `complete`
    /// (`MetricsReading::complete`) says what was still outstanding at the bound.
    #[must_use]
    pub fn read_metrics(&self, id: u32, within: Duration) -> Option<MetricsReading> {
        let deadline = Instant::now() + within;
        let mut metrics = lock(&self.shared.metrics);
        loop {
            let (passed, outstanding, closing_pending) = {
                let tracked = metrics.windows.get(id)?;
                (
                    // Past the end on the clock AND this owner has recorded every step that began before it AND consumed the
                    // presentation of every frame submitted before it: a frame committed before the end may still be between its
                    // commit and its registration, or shown inside the window with its result still to come.
                    tracked
                        .window
                        .end
                        .is_some_and(|end| now_ns() >= end && metrics.accounted_through(end)),
                    tracked.stats.outstanding,
                    // And the window's closing interval is known.
                    metrics.closing_pending(&tracked.window),
                )
            };
            let complete = passed && outstanding == 0 && !closing_pending;
            let now = Instant::now();
            if complete || now >= deadline {
                let window = metrics.windows.get(id)?.clone();
                return Some(MetricsReading::of(
                    window,
                    metrics.timing_lost,
                    complete,
                    metrics.evidence_lost(),
                    closing_pending,
                ));
            }
            // The end is a point on the clock and nothing signals it passing, so the wait is in slices.
            let slice = (deadline - now).min(METRICS_WAIT_SLICE);
            metrics = self
                .shared
                .metrics_changed
                .wait_timeout(metrics, slice)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// The generation of the last frame committed: that of the quad it drew, or of the change that left it
    /// without one. `None` until a frame was committed (and always for a presenter started without a slot).
    /// A single latest value, read without waiting; it is not a report per frame.
    #[must_use]
    pub fn drawn_generation(&self) -> Option<u64> {
        // The render thread writes the generation first and the flag second, so a set flag has a generation.
        self.shared
            .drawn_any
            .load(Ordering::Acquire)
            .then(|| self.shared.drawn_generation.load(Ordering::Acquire))
    }

    /// Whether every drawable acquired so far has a presented-handler token marked done.
    ///
    /// This is an observation for callers that need to wait for presentation callbacks before requesting stop. It does not
    /// replace teardown's token proof, whose bounded check remains authoritative.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn presented_handlers_settled(&self) -> bool {
        self.observer.drawables_acquired() == self.observer.presented_handlers_settled()
    }

    /// The next report, if any.
    #[must_use]
    pub fn take_report(&self) -> Option<PresenterReport> {
        lock(&self.shared.reports).pop_front()
    }

    /// Asks the thread to stop. The first call records the one **absolute stop deadline** (now plus 1.5 s)
    /// that the thread's teardown, and a `nextDrawable` that was blocking when the stop arrived, share; a
    /// repeated call does not move it.
    pub fn request_stop(&self) {
        let mut slot = lock(&self.shared.slot);
        if slot.stop_deadline.is_none() {
            slot.stop_deadline = Some(Instant::now() + self.shared.stop_budget);
        }
        slot.stop = true;
        drop(slot);
        self.shared.signal.notify_all();
    }

    /// Waits at most `within` for the render thread to end. `Some` only once the thread has been observed
    /// finished (`is_finished`, then joined); the result is [`CleanupResult::Proven`] only if the thread
    /// sent an explicit successful result before ending.
    pub fn poll_end(&mut self, within: Duration) -> Option<CleanupResult> {
        if let Some(result) = &self.ended {
            return Some(result.clone());
        }
        let give_up = Instant::now().checked_add(within);
        loop {
            if self.thread.as_ref().is_none_or(JoinHandle::is_finished) {
                if let Some(thread) = self.thread.take() {
                    unwind::join(thread);
                }
                let result =
                    lock(&self.shared.result)
                        .take()
                        .unwrap_or_else(|| CleanupResult::Unproven {
                            reason: "the render thread ended without a cleanup result".to_owned(),
                        });
                self.ended = Some(result.clone());
                return Some(result);
            }
            let left = give_up.map_or(POLL, |limit| {
                limit.saturating_duration_since(Instant::now())
            });
            if left.is_zero() {
                return None;
            }
            thread::sleep(left.min(Duration::from_millis(1)));
        }
    }
}

impl Drop for MetalPresenter {
    fn drop(&mut self) {
        // The same stop operation, deadline and all; it never waits, never joins and releases nothing.
        self.request_stop();
    }
}
