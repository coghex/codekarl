//! The Metal presenter: a render thread that owns every GPU object and clears a window's `CAMetalLayer`.
//!
//! See the crate documentation for the contract. The pieces: [`MetalPresenter`] is the handle the main
//! thread drives; the render thread (below) owns the device, the command queue, the layer retain and the
//! tokens, in a native core that nothing releases except the explicit teardown; [`TestHooks`] is the
//! only way to inject a fault, and only through [`MetalPresenter::start_with_test_hooks`].

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::frame::SceneStats;
use crate::metrics::{EndError, FrameStats, Recorder, Tracked};
use crate::unwind;

mod ffi;
mod handle;
mod hooks;
mod loop_frame;
mod loop_scheduling;
mod readback;
mod render_loop;
#[cfg(test)]
mod tests;

pub(crate) use ffi::NativeQuad;
pub use handle::MetalPresenter;
pub use hooks::{
    ErrorPoll, Gate, MarksProbe, NeverComplete, Observer, PauseSite, TestHooks, TimingProbe,
    TimingReplacement, WaitPause,
};
pub use readback::{
    ReadbackImage, ReadbackInstance, ReadbackPath, ReadbackTexture, readback_clear, readback_quad,
    readback_scene, readback_scene_counted,
};

/// The compiled quad shader library (`shaders/quad.metal`), embedded by the build script.
pub(crate) const QUAD_LIBRARY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/quad.metallib"));

/// The stop budget: the moment of the first `request_stop` plus this.
const STOP_BUDGET: Duration = Duration::from_millis(1500);
/// How long the render thread waits between looks at outstanding completions.
const POLL: Duration = Duration::from_millis(2);

/// How long [`MetalPresenter::read_metrics`] waits between looks while a window's end has not passed on the clock.
const METRICS_WAIT_SLICE: Duration = Duration::from_millis(5);

/// A copy of one measurement window of the presenter (CK-129), as [`MetalPresenter::metrics_snapshot`] and
/// [`MetalPresenter::read_metrics`] return it.
#[derive(Debug, Clone)]
pub struct MetricsReading {
    /// The window, its adoption time, whether it was adopted late, the samples counted outside it and the results dropped late, with
    /// the presenter's statistics for it.
    pub window: Tracked<FrameStats>,
    /// Frames committed in the window whose GPU time or presentation was still outstanding when the reading was taken.
    pub outstanding: u64,
    /// This owner had passed the window's end and had nothing outstanding: the reading is the window's final one.
    pub complete: bool,
    /// Timing results the native ring had no room for (never expected).
    pub timing_lost: u64,
    /// The presenter's bound on committed frames with an unconsumed presentation was exceeded at some point (never expected: it
    /// holds more than the drawable pool and the one-frame-in-flight rule allow): the figures are insufficient evidence and
    /// `complete` stays false.
    pub evidence_lost: bool,
    /// The window's latest shown drawable lies inside it and no drawable has been shown at or after its end yet (the presenter is still
    /// running): the interval that will close across the end is still to come and `excluded_intervals` can gain it, so `complete`
    /// stays false until a drawable is shown after the end or the presenter has ended.
    pub closing_pending: bool,
}

/// The presenter's admission lock held for setting the end of a window ([`MetalPresenter::lock_metrics_end`]). With the window
/// loop's lock also held, one timestamp read under both is the instant before which everything either owner admitted lies, and at or
/// after which nothing was: both owners then cover exactly the same `[start, end)`.
pub struct MetricsEndGuard<'a> {
    metrics: MutexGuard<'a, Recorder>,
    changed: &'a Condvar,
}

impl MetricsEndGuard<'_> {
    /// Sets the end of window `id`, once, while nothing is being admitted.
    ///
    /// # Errors
    ///
    /// The window is unknown, already ended, or `end` is not after its start.
    pub fn end(&mut self, id: u32, end: u64) -> Result<(), EndError> {
        self.metrics.windows.end(id, end)
    }
}

impl Drop for MetricsEndGuard<'_> {
    fn drop(&mut self) {
        self.changed.notify_all();
    }
}

impl MetricsReading {
    fn of(
        window: Tracked<FrameStats>,
        timing_lost: u64,
        complete: bool,
        evidence_lost: bool,
        closing_pending: bool,
    ) -> Self {
        Self {
            outstanding: window.stats.outstanding,
            window,
            complete,
            timing_lost,
            evidence_lost,
            closing_pending,
        }
    }
}

/// What the render thread reports through [`MetalPresenter::take_report`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresenterReport {
    /// The first frame was committed (queued for presentation, not proof that it is visible). Once.
    FirstFrameQueued,
    /// Setup or a frame failed. The thread draws nothing more.
    Failed {
        /// What failed.
        message: String,
    },
}

/// A frame captured off screen by [`TestHooks::capture_frames`].
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedFrame {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// BGRA8, rows top first.
    pub pixels: Vec<u8>,
    /// How many captures had completed when this was read.
    pub sequence: i64,
}

/// How the presenter's cleanup ended, once the thread has been observed finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CleanupResult {
    /// The thread sent an explicit success after every completion and drawable token arrived and every
    /// holder it owned was released.
    Proven,
    /// Anything else (a panic, a missing result, a token that did not arrive by the stop deadline). The
    /// holders the thread still owned were kept.
    Unproven {
        /// Why.
        reason: String,
    },
}

/// The wake callback type.
type Wake = Arc<dyn Fn() + Send + Sync>;

/// The latest-value slot the main thread writes and the render thread reads.
#[expect(
    clippy::struct_excessive_bools,
    reason = "the wants and the stop are independent flags read and cleared under this one mutex, so a wake is never lost"
)]
struct Slot {
    clear: [f32; 3],
    size: (u32, u32),
    /// A frame is wanted: a changed colour or size, a redraw request, or the first frame.
    dirty: bool,
    /// Independent continuous-draw want; it never consumes or clears the ordinary dirty want.
    draw_every_refresh: bool,
    /// Texture work is pending: a store wake, `texture_wake()`, or a pass that reported runnable work left.
    /// Read and cleared under this slot's mutex like `dirty` and `stop`, and every wake sets it under the mutex
    /// before signalling, so a wake arriving while the thread decides to sleep is never lost.
    texture_work: bool,
    stop: bool,
    /// The absolute stop deadline, set once, by the first `request_stop`.
    stop_deadline: Option<Instant>,
    /// A measurement window was requested: the thread adopts it at its next boundary. Set under this mutex like the other wants.
    metrics_check: bool,
    /// The frame-rate limit in frames per second (`None`: none). Read under this mutex by the render thread each time it looks at
    /// a wanted frame, so a change applies from the next frame (CK-313).
    frame_limit: Option<u32>,
    /// Desired layer sync state, updated by settings and consumed only on the render thread.
    display_sync_enabled: bool,
    display_sync_pending: bool,
}

fn wants_frame(slot: &Slot) -> bool {
    slot.dirty || slot.draw_every_refresh
}

fn may_start_frame(slot: &Slot, failed: bool, checker_resident: bool, gate_open: bool) -> bool {
    wants_frame(slot) && !failed && checker_resident && gate_open
}

fn keep_shown_time(times: &Mutex<VecDeque<u64>>, shown_ns: u64) {
    if shown_ns == 0 {
        return;
    }
    let mut times = lock(times);
    let index = times.partition_point(|time| *time <= shown_ns);
    times.insert(index, shown_ns);
    while times.len() > 512 {
        times.pop_front();
    }
}

struct Shared {
    slot: Mutex<Slot>,
    signal: Condvar,
    reports: Mutex<VecDeque<PresenterReport>>,
    /// The cleanup result the render thread sent, if it did.
    result: Mutex<Option<CleanupResult>>,
    wake: Wake,
    stop_budget: Duration,
    /// The generation of the last frame committed (with a quad, or with none), and whether there was one.
    /// Written by the render thread only; read without waiting.
    drawn_generation: AtomicU64,
    drawn_any: AtomicBool,
    display_sync_applied: AtomicI32,
    display_sync_wait: Mutex<()>,
    display_sync_changed: Condvar,
    /// The scene presenter's counters and charges; written by the render thread, read by [`MetalPresenter::stats`].
    scene_stats: Mutex<SceneStats>,
    /// The frame-timing windows (CK-129): recorded by the render thread (one lock per frame, nothing allocated), read by anyone.
    metrics: Mutex<Recorder>,
    /// Latest shown drawable times, independent of measured windows and bounded to 512 entries.
    shown_times: Arc<Mutex<VecDeque<u64>>>,
    /// Signalled by the render thread when it records or consumes timing, for [`MetalPresenter::read_metrics`].
    metrics_changed: Condvar,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The handle that marks texture work pending under the slot's mutex and signals the render thread. It holds the
/// presenter weakly.
fn texture_marker(shared: &Arc<Shared>) -> Wake {
    let weak = Arc::downgrade(shared);
    Arc::new(move || {
        if let Some(shared) = weak.upgrade() {
            lock(&shared.slot).texture_work = true;
            shared.signal.notify_all();
        }
    })
}

/// The handle [`MetalPresenter::frame_limit_setter`] returns.
pub type FrameLimitSetter = Arc<dyn Fn(Option<u32>) + Send + Sync>;

/// A cheap, nonblocking snapshot reader for the presenter's bounded shown-frame history.
#[derive(Clone)]
pub struct PresentedTimesReader {
    times: Arc<Mutex<VecDeque<u64>>>,
}

impl std::fmt::Debug for PresentedTimesReader {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PresentedTimesReader")
    }
}

impl PresentedTimesReader {
    /// Whether two readers observe the same presenter's shown-frame history.
    #[must_use]
    pub fn shares_history_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.times, &other.times)
    }

    /// Creates an empty history handle that can be retained before the presenter starts.
    #[must_use]
    pub fn new() -> Self {
        Self {
            times: Arc::new(Mutex::new(VecDeque::with_capacity(512))),
        }
    }

    /// Copies shown times strictly newer than `cursor`, in shown-time order.
    #[must_use]
    pub fn after(&self, cursor: u64) -> Vec<u64> {
        lock(&self.times)
            .iter()
            .copied()
            .filter(|time| *time > cursor)
            .collect()
    }
}

impl Default for PresentedTimesReader {
    fn default() -> Self {
        Self::new()
    }
}

/// Writes the limit under the slot's mutex and signals the render thread, which may be waiting for the end of an interval.
fn set_frame_limit(shared: &Shared, limit: Option<u32>) {
    let mut slot = lock(&shared.slot);
    if slot.frame_limit != limit {
        slot.frame_limit = limit;
        drop(slot);
        shared.signal.notify_all();
    }
}

fn set_draw_every_refresh(shared: &Shared, enabled: bool) {
    let mut slot = lock(&shared.slot);
    if !slot.stop && slot.draw_every_refresh != enabled {
        slot.draw_every_refresh = enabled;
        drop(slot);
        shared.signal.notify_all();
    }
}

fn set_display_sync_enabled(shared: &Shared, enabled: bool) {
    let mut slot = lock(&shared.slot);
    if !slot.stop && slot.display_sync_enabled != enabled {
        slot.display_sync_enabled = enabled;
        slot.display_sync_pending = true;
        drop(slot);
        shared.signal.notify_all();
    }
}

impl Shared {
    /// Calls the wake. A panic in it is caught and ignored: it never changes a result already sent.
    fn wake(&self) {
        if let Err(payload) = catch_unwind(AssertUnwindSafe(|| (self.wake)())) {
            unwind::dispose(payload);
        }
    }

    fn report(&self, report: PresenterReport) {
        lock(&self.reports).push_back(report);
        self.wake();
    }
}
