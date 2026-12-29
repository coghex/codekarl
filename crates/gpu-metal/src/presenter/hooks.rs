//! Test gates, pause points, native observer and fault-injection hooks for [`MetalPresenter`](super::MetalPresenter).

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use crate::metrics::FrameMarks;
use crate::quad::MetalQuadSlot;
use crate::scene::{SceneSetup, TicketEnding};

use super::ffi::{
    ck_pr_observer_abandoned_alive, ck_pr_observer_capture, ck_pr_observer_free,
    ck_pr_observer_get, ck_pr_observer_new,
};
use super::{CapturedFrame, POLL, lock};

/// A gate on frame progress, for the tests: the render thread waits for a permit before each frame.
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct Gate {
    pub(super) permits: Mutex<usize>,
    pub(super) changed: Condvar,
}

impl Gate {
    /// A closed gate.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Lets `count` more frames through.
    pub fn open(&self, count: usize) {
        *lock(&self.permits) += count;
        self.changed.notify_all();
    }

    /// Takes a permit, waiting in short slices while `keep_waiting` says to.
    pub(super) fn take(&self, keep_waiting: impl Fn() -> bool) -> bool {
        let mut permits = lock(&self.permits);
        loop {
            if *permits > 0 {
                *permits -= 1;
                return true;
            }
            if !keep_waiting() {
                return false;
            }
            permits = self
                .changed
                .wait_timeout(permits, POLL)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

/// A pause of the render thread at the point where it has found nothing to do and is about to decide whether to wait, for the
/// tests: the window in which a publication must not be lost. Armed by the test, the thread arrives at it once, tells the
/// test, and goes on when the test releases it.
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct WaitPause {
    state: Mutex<WaitPauseState>,
    pub(super) changed: Condvar,
}

#[derive(Debug, Default)]
struct WaitPauseState {
    armed: bool,
    arrived: bool,
    released: bool,
}

impl WaitPause {
    /// A pause that is not armed.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The next time the render thread is about to decide whether to wait, it stops until [`release`](Self::release).
    pub fn arm(&self) {
        *lock(&self.state) = WaitPauseState {
            armed: true,
            ..WaitPauseState::default()
        };
    }

    /// Whether the render thread is stopped at the pause now.
    #[must_use]
    pub fn arrived(&self) -> bool {
        let state = lock(&self.state);
        state.arrived && !state.released
    }

    /// Lets the stopped render thread go on.
    pub fn release(&self) {
        lock(&self.state).released = true;
        self.changed.notify_all();
    }

    /// The render thread's side: stops here if armed, in short slices while `keep_waiting` says to.
    pub(super) fn pause(&self, keep_waiting: impl Fn() -> bool) {
        let mut state = lock(&self.state);
        if !state.armed || state.arrived {
            return;
        }
        state.arrived = true;
        while !state.released && keep_waiting() {
            state = self
                .changed
                .wait_timeout(state, POLL)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        state.armed = false;
    }
}

/// A record of what the presenter did, read by the tests through counters that outlive every callback.
#[doc(hidden)]
#[derive(Debug)]
pub struct Observer {
    pub(super) raw: NonNull<c_void>,
    pub(super) first_frame_hook_report: AtomicI32,
}

// SAFETY: the native observer's counters are atomics and its weak reference is read atomically; nothing
// in it is tied to a thread.
unsafe impl Send for Observer {}
// SAFETY: as above: every access is an atomic read.
unsafe impl Sync for Observer {}

impl Default for Observer {
    fn default() -> Self {
        Self::new()
    }
}

impl Observer {
    /// A new observer.
    ///
    /// # Panics
    ///
    /// If the native observer cannot be allocated.
    #[must_use]
    pub fn new() -> Self {
        // SAFETY: creates one retained native object, which this value owns and frees on drop.
        let raw = unsafe { ck_pr_observer_new() };
        Self {
            raw: NonNull::new(raw).expect("the native observer"),
            first_frame_hook_report: AtomicI32::new(0),
        }
    }

    /// Whether `FirstFrameQueued` was already in the report queue when the first frames test hook advanced.
    #[doc(hidden)]
    #[must_use]
    pub fn first_frame_hook_report_visible(&self) -> Option<bool> {
        match self.first_frame_hook_report.load(Ordering::SeqCst) {
            1 => Some(false),
            2 => Some(true),
            _ => None,
        }
    }

    pub(super) fn record_first_frame_hook_report_visibility(&self, visible: bool) {
        let observed = if visible { 2 } else { 1 };
        let _ = self.first_frame_hook_report.compare_exchange(
            0,
            observed,
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
    }

    pub(super) fn get(&self, counter: i32) -> i64 {
        // SAFETY: `raw` is live while `self` is; the call reads one atomic counter.
        unsafe { ck_pr_observer_get(self.raw.as_ptr(), counter) }
    }

    /// Strong drawable references the presenter holds right now (zero between frame steps).
    #[must_use]
    pub fn drawable_refs(&self) -> i64 {
        self.get(0)
    }

    /// The most strong drawable references it ever held at once.
    #[must_use]
    pub fn drawable_refs_max(&self) -> i64 {
        self.get(1)
    }

    /// Drawables acquired.
    #[must_use]
    pub fn drawables_acquired(&self) -> i64 {
        self.get(2)
    }

    /// Presented handlers that ran.
    #[must_use]
    pub fn presented_handlers_run(&self) -> i64 {
        self.get(3)
    }

    /// Drawable presented-handler tokens that have been marked done.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn presented_handlers_settled(&self) -> i64 {
        self.get(47)
    }

    /// Completion handlers that ran.
    #[must_use]
    pub fn completion_handlers_run(&self) -> i64 {
        self.get(4)
    }

    /// The most command buffers in flight at once.
    #[must_use]
    pub fn command_buffers_in_flight_max(&self) -> i64 {
        self.get(5)
    }

    /// Holders (command buffer, queue, device, layer) the teardown released: zero unless `Proven`.
    #[must_use]
    pub fn holders_released(&self) -> i64 {
        self.get(6)
    }

    /// The size of the last drawable's texture, in pixels.
    #[must_use]
    pub fn last_drawable_size(&self) -> (i64, i64) {
        (self.get(7), self.get(8))
    }

    /// Frame steps run.
    #[must_use]
    pub fn frame_steps(&self) -> i64 {
        self.get(9)
    }

    /// Handlers that ran after the holders were released.
    #[must_use]
    pub fn late_handlers(&self) -> i64 {
        self.get(10)
    }

    /// Command buffers committed.
    #[must_use]
    pub fn committed(&self) -> i64 {
        self.get(11)
    }

    /// The most drawable tokens outstanding at once.
    #[must_use]
    pub fn drawable_tokens_max(&self) -> i64 {
        self.get(12)
    }

    /// Retains taken on the layer minus releases of them: zero after a failed start or a proven end,
    /// one while the presenter (or an unproven end) still holds its retain.
    #[must_use]
    pub fn layer_retains_outstanding(&self) -> i64 {
        self.get(13) - self.get(14)
    }

    /// Command buffers the core holds right now: one from a commit until the next commit replaces it or
    /// the explicit release lets it go, and never fewer because of a look at the tokens.
    #[must_use]
    pub fn buffer_holders_now(&self) -> i64 {
        self.get(16) - self.get(17)
    }

    /// Times the core let go of a command buffer (a replacement by the next commit, or the explicit
    /// release): zero for a presenter whose first frame is its only one and whose end is unproven.
    #[must_use]
    pub fn buffer_drops(&self) -> i64 {
        self.get(17)
    }

    /// Quad textures allocated and filled.
    #[must_use]
    pub fn quad_textures_created(&self) -> i64 {
        self.get(18)
    }

    /// Quad textures the core holds right now (the resident one and at most one retired one).
    #[must_use]
    pub fn quad_textures_alive(&self) -> i64 {
        self.get(19)
    }

    /// The most quad textures alive at once.
    #[must_use]
    pub fn quad_textures_max(&self) -> i64 {
        self.get(20)
    }

    /// Quad textures the core let go of.
    #[must_use]
    pub fn quad_textures_released(&self) -> i64 {
        self.get(21)
    }

    /// Quad textures let go of before the token of the last command buffer that used them: zero.
    #[must_use]
    pub fn quad_released_early(&self) -> i64 {
        self.get(22)
    }

    /// Resident quad textures retired (replaced or removed).
    #[must_use]
    pub fn quad_retired(&self) -> i64 {
        self.get(23)
    }

    /// Frame steps that waited because a retired quad texture still waited for its token.
    #[must_use]
    pub fn quad_admission_waits(&self) -> i64 {
        self.get(24)
    }

    /// The size, in pixels, of the quad texture made last: (0, 0) before any.
    #[must_use]
    pub fn quad_last_texture_size(&self) -> (i64, i64) {
        (self.get(27), self.get(28))
    }

    /// Quad textures, pipeline and samplers the explicit teardown released: zero unless `Proven`.
    #[must_use]
    pub fn quad_holders_released(&self) -> i64 {
        self.get(25)
    }

    /// Command buffers committed with a quad in them.
    #[must_use]
    pub fn quad_draws(&self) -> i64 {
        self.get(26)
    }

    /// Command buffers committed with a map pass in them.
    #[must_use]
    pub fn map_passes(&self) -> i64 {
        self.get(32)
    }

    /// Map inputs made resident (grid A, grid B and the palette, counted as one).
    #[must_use]
    pub fn map_grids_created(&self) -> i64 {
        self.get(33)
    }

    /// Map targets allocated.
    #[must_use]
    pub fn map_targets_created(&self) -> i64 {
        self.get(34)
    }

    /// Map targets the core still holds: the current one and a retired one awaiting its proof.
    #[must_use]
    pub fn map_targets_alive(&self) -> i64 {
        self.get(35)
    }

    /// The most map targets alive at once.
    #[must_use]
    pub fn map_targets_max(&self) -> i64 {
        self.get(36)
    }

    /// Map resources retired: a replaced input and a replaced target, one count each.
    #[must_use]
    pub fn map_retired(&self) -> i64 {
        self.get(37)
    }

    /// Retired map resources let go of after the proof of the last command buffer that used them.
    #[must_use]
    pub fn map_retired_released(&self) -> i64 {
        self.get(38)
    }

    /// Retired map resources let go of **before** that proof: zero, always.
    #[must_use]
    pub fn map_released_early(&self) -> i64 {
        self.get(39)
    }

    /// Frame steps that waited because retired map resources still waited for their proof.
    #[must_use]
    pub fn map_admission_waits(&self) -> i64 {
        self.get(40)
    }

    /// Map inputs the core still holds: the current one and a retired one awaiting its proof.
    #[must_use]
    pub fn map_grids_alive(&self) -> i64 {
        self.get(41)
    }

    /// Map-generation overlay palettes uploaded to Metal.
    #[must_use]
    pub fn map_palettes_created(&self) -> i64 {
        self.get(44)
    }

    /// Resident and retired map-generation palettes still held by the core.
    #[must_use]
    pub fn map_palettes_alive(&self) -> i64 {
        self.get(45)
    }

    /// Retired map palettes released after their completion proof.
    #[must_use]
    pub fn map_palettes_released(&self) -> i64 {
        self.get(46)
    }

    /// The size, in map pixels, of the map target made last.
    #[must_use]
    pub fn map_last_target_size(&self) -> (i64, i64) {
        (self.get(42), self.get(43))
    }

    /// Frames captured off screen whose command buffer completed (see [`TestHooks::capture_frames`]).
    #[must_use]
    pub fn captures(&self) -> i64 {
        self.get(31)
    }

    /// The latest captured frame: its size, its BGRA8 pixels (rows top first) and the number of captures completed when it
    /// was read. `None` before the first.
    #[must_use]
    pub fn captured_frame(&self) -> Option<CapturedFrame> {
        self.captured(-1)
    }

    /// The `index`-th captured frame (0-based, in commit order), if it is still kept (the last 64 are).
    #[must_use]
    pub fn captured_frame_at(&self, index: u32) -> Option<CapturedFrame> {
        self.captured(i64::from(index))
    }

    pub(super) fn captured(&self, which: i64) -> Option<CapturedFrame> {
        let (mut width, mut height) = (0_u32, 0_u32);
        // SAFETY: the observer is live; a null pixel pointer with length zero asks for the size alone.
        let probe = unsafe {
            ck_pr_observer_capture(
                self.raw.as_ptr(),
                which,
                &raw mut width,
                &raw mut height,
                std::ptr::null_mut(),
                0,
            )
        };
        if probe != -2 {
            return None;
        }
        let mut pixels = vec![0_u8; (width as usize) * (height as usize) * 4];
        // SAFETY: the observer is live and `pixels` is exactly width x height x 4 bytes, as the call requires.
        let sequence = unsafe {
            ck_pr_observer_capture(
                self.raw.as_ptr(),
                which,
                &raw mut width,
                &raw mut height,
                pixels.as_mut_ptr(),
                pixels.len(),
            )
        };
        (sequence >= 0).then_some(CapturedFrame {
            width,
            height,
            pixels,
            sequence,
        })
    }

    /// The identity (object address) of the device the presenter took from its context; compare with
    /// [`MetalContext::device_identity`].
    #[must_use]
    pub fn device_identity(&self) -> i64 {
        self.get(29)
    }

    /// The identity of the command queue the presenter took from its context; compare with
    /// [`MetalContext::queue_identity`].
    #[must_use]
    pub fn queue_identity(&self) -> i64 {
        self.get(30)
    }

    /// Whether the last abandoned drawable is still alive (a weak reference).
    #[must_use]
    pub fn abandoned_drawable_alive(&self) -> bool {
        // SAFETY: `raw` is live while `self` is; the call reads one weak reference.
        unsafe { ck_pr_observer_abandoned_alive(self.raw.as_ptr()) != 0 }
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        // SAFETY: this consumes the one reference this value owns; callbacks hold their own.
        unsafe { ck_pr_observer_free(self.raw.as_ptr()) };
    }
}

/// Which handler tokens never arrive (lost callbacks), for the tests.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NeverComplete {
    /// Every handler sets its token.
    #[default]
    Nothing,
    /// No handler ever sets its token.
    Everything,
    /// Only the drawables' presented handlers are lost.
    Drawables,
    /// Only the command buffers' completion handlers are lost.
    Commands,
}

/// How the render thread looks for command buffer errors while it runs, for the tests.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ErrorPoll {
    /// The thread polls after each frame step and each wait.
    #[default]
    Normal,
    /// After the first completion, the thread asks whether anything is outstanding before it polls (the
    /// order that used to lose the error).
    OutstandingFirst,
    /// The thread never polls while running: the error must come through the next frame step or the
    /// teardown.
    Never,
}

/// Where a test places a completion between the native read of a command token and what its caller does
/// with the answer.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PauseSite {
    /// No pause.
    #[default]
    Nowhere,
    /// In the idle "is anything outstanding" look, which decides whether the thread waits without a timer.
    IdleLook,
    /// In the frame step's look at the previous command buffer, which decides whether a new frame may
    /// replace its token.
    FrameStep,
}

impl PauseSite {
    pub(super) fn code(self) -> i32 {
        match self {
            Self::Nowhere => 0,
            Self::IdleLook => 1,
            Self::FrameStep => 2,
        }
    }
}

/// The faults the tests inject, passed only through [`MetalPresenter::start_with_test_hooks`]. There is
/// no Cargo feature, environment variable or flag: nothing reachable from the `codekarl` binary can
/// enable a hook.
#[doc(hidden)]
#[derive(Debug, Clone, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "a bag of independent test switches, each documented, is the point of this type"
)]
pub struct TestHooks {
    /// `start` fails before it spawns anything.
    pub fail_start: bool,
    /// The thread's setup finds no device.
    pub fail_setup: bool,
    /// Acquire and give back this many drawables without drawing.
    pub abandon_frames: u32,
    /// For this many frames, no command buffer after the drawable was acquired.
    pub nil_command_buffer_frames: u32,
    /// ... no render pass descriptor.
    pub nil_render_pass_frames: u32,
    /// ... no encoder.
    pub nil_encoder_frames: u32,
    /// ... an encoder started and ended, then the frame abandoned before it is committed.
    pub partial_encoding_frames: u32,
    /// For this many frames, the completion reports an `Error`.
    pub error_completion_frames: u32,
    /// Handlers that never set their tokens (lost callbacks).
    pub never_complete: NeverComplete,
    /// The handlers linger this long after setting their tokens (late callbacks).
    pub handler_delay: Duration,
    /// The completion handler waits this long before it sets its token (a late completion).
    pub completion_delay: Duration,
    /// While this reads non-zero (read on the render thread, with an atomic load), `nextDrawable` is not
    /// called (a blocked acquisition).
    pub hold_next_drawable: Option<Arc<AtomicI32>>,
    /// A gate on frame progress.
    pub gate: Option<Arc<Gate>>,
    /// A pause where the render thread has found nothing to do and is about to decide whether to wait.
    pub wait_pause: Option<Arc<WaitPause>>,
    /// Counts the frames committed.
    pub frames: Option<Arc<AtomicU64>>,
    /// Records the colour of every frame committed.
    pub clear_log: Option<Arc<Mutex<Vec<[f32; 3]>>>>,
    /// Records the generation of every frame committed, in commit order: entry `k` is the generation of the frame whose
    /// capture is `captured_frame_at(k)` (one frame in flight, every frame captured), so a capture can be bound to the frame
    /// that produced it.
    pub generation_log: Option<Arc<Mutex<Vec<u64>>>>,
    /// The observer, shared with the test.
    pub observer: Option<Arc<Observer>>,
    /// Set when the render thread starts.
    pub thread_started: Option<Arc<AtomicBool>>,
    /// The render thread panics after this many committed frames.
    pub panic_after_frames: Option<u64>,
    /// That panic raises the payload this function raises (a function so the hooks stay `Clone`), instead of
    /// its text: a payload whose `Drop` panics, for instance.
    pub forced_panic_payload: Option<fn() -> !>,
    /// The stop budget (default 1.5 s).
    pub stop_budget: Option<Duration>,
    /// The teardown thread is delayed this long inside its wait for the tokens, once (a late schedule).
    pub pause_in_wait: Option<Duration>,
    /// How the thread polls for command buffer errors while it runs.
    pub error_poll: ErrorPoll,
    /// Where, once, the thread is descheduled right after a native look read the command token as not
    /// done (the completion lands during the pause).
    pub pause_site: PauseSite,
    /// How long that pause lasts.
    pub pause_for: Duration,
    /// Receives what the `OutstandingFirst` look returned: -1 before it ran, then 0 or 1.
    pub outstanding_seen: Option<Arc<AtomicI32>>,
    /// The quad slot to start with (what [`MetalPresenter::start_2d`] passes).
    pub quads: Option<Arc<MetalQuadSlot>>,
    /// The quad pipeline cannot be created.
    pub fail_pipeline: bool,
    /// For this many frames, the quad texture cannot be allocated.
    pub fail_texture_allocation_frames: u32,
    /// The next this many attempts to make the map's images or target are refused (counted only in frame steps that need a creation:
    /// a new input, or a view of another size).
    pub fail_map_allocations: u32,
    /// For this many attempts, the newly admitted map generation's overlay palette cannot be allocated.
    pub fail_map_palette_allocations: u32,
    /// The first this many such attempts succeed before `fail_map_allocations` begins to refuse (a refusal of a resize, with the old
    /// target resident).
    pub skip_map_allocations: u32,
    /// For this many frames, the quad cannot be encoded.
    pub fail_quad_encode_frames: u32,
    /// The scene to start (what [`MetalPresenter::start_scene`] passes).
    pub scene: Option<SceneSetup>,
    /// For this many frames, the frame is abandoned after its ledger token was prepared and before the commit.
    pub abandon_after_prepare_frames: u32,
    /// For this many frames, `nextDrawable` is not called and the step is skipped.
    pub skipped_frames: u32,
    /// How each scene frame's ticket ended, in order.
    pub ticket_log: Option<Arc<Mutex<Vec<TicketEnding>>>>,
    /// The order of a proven end's releases: `"store_and_ledger"`, then `"presenter"`, then `"context"`.
    pub release_log: Option<Arc<Mutex<Vec<&'static str>>>>,
    /// A resident texture retired now is held by a stand-in token that arrives this much later, as if a
    /// command buffer still used it (zero: the token of the last command buffer, which has completed).
    pub retired_token_delay: Duration,
    /// The frame step waits, right after its first look at a retired texture, until that texture's pending
    /// token has arrived: a completion between the reap and the admission, placed deterministically.
    pub pause_after_reap_for_token: bool,
    /// Every frame is also rendered, by the same encoding, into an off-screen shared texture that the observer keeps once
    /// the frame's command buffer completes ([`Observer::captured_frame`]): the pixels of what the presenter drew.
    pub capture_frames: bool,
    /// A committed frame's completion waits (bounded at 30 s) until this reads non-zero: the test decides when it may arrive.
    pub frame_completion_gate: Option<Arc<AtomicI32>>,
    /// A bindless frame's draws take at most this many instances each (a test-injected small per-draw limit; the scene is
    /// split into runs, in painter order, with the same pixels). Unset: only the instance buffer's capacity limits a draw.
    pub draw_chunk_limit: Option<u32>,
    /// The native step waits **inside the acquisition** (between the marks t3 and t4, so it adds to the acquire interval only)
    /// while this reads non-zero, at most 30 s: a blocked `nextDrawable`.
    pub hold_in_acquire: Option<Arc<AtomicI32>>,
    /// The `n`-th instance a bindless frame draws has its slot forced out of the table: it is skipped and counted
    /// (`FrameCounters::slot_skipped`), never read by the GPU.
    pub force_out_of_range_slot_at: Option<usize>,
    /// Called with the six marks of every committed frame whose step finished (the frame's own timestamps, before they are recorded).
    pub frame_marks: Option<MarksProbe>,
    /// Replaces a consumed timing result before it is recorded: called with the kind (1 GPU: start and end; 2 presentation: the
    /// presented time and zero), the commit mark `t5` of the frame it belongs to and the two values, returns the pair to record. A
    /// test's inverted GPU pair, or a drawable that was never shown.
    pub timing_override: Option<TimingProbe>,
    /// The render thread waits (at most 30 s) before it adopts a requested measurement window while this reads non-zero: a delayed
    /// adoption, placed by the test.
    pub hold_metrics_adoption: Option<Arc<AtomicI32>>,
    /// The render thread waits (at most 30 s) after a frame step committed and before it records it while this reads non-zero: a
    /// frame committed before a window's end and not yet registered, placed by the test.
    pub hold_before_record: Option<Arc<AtomicI32>>,
    /// The thread keeps the presentation results it takes from the native ring (at most 16) instead of recording them while this
    /// reads non-zero, and records them, in order, at the first look after it reads zero: committed work whose presentation is
    /// still to come, placed by the test.
    pub hold_presentations: Option<Arc<AtomicI32>>,
    /// The native step waits (at most 30 s) after `commit` returned and before it reads the mark `t5` while this reads non-zero:
    /// a render thread descheduled right after the submission, so that `t5` is late and the drawable can already be shown.
    pub hold_after_commit: Option<Arc<AtomicI32>>,
    /// The thread waits (at most 30 s) between recording a frame step and moving its ready results into the windows while this
    /// reads non-zero; it stores `-1` on entry so the test can synchronize on the held seam, and the test stores zero to release it.
    pub hold_before_drain: Option<Arc<AtomicI32>>,
}

/// A test's observer of a frame's marks (see [`TestHooks::frame_marks`]).
#[doc(hidden)]
#[derive(Clone)]
pub struct MarksProbe(pub Arc<dyn Fn(&FrameMarks) + Send + Sync>);

impl std::fmt::Debug for MarksProbe {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("MarksProbe")
    }
}

/// A test's replacement of a timing result (see [`TestHooks::timing_override`]).
#[doc(hidden)]
#[derive(Clone)]
pub struct TimingProbe(pub Arc<TimingReplacement>);

/// What a [`TimingProbe`] calls: kind, commit mark, and the two values in; the two values to record out.
#[doc(hidden)]
pub type TimingReplacement = dyn Fn(u32, u64, u64, u64) -> (u64, u64) + Send + Sync;

impl std::fmt::Debug for TimingProbe {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("TimingProbe")
    }
}

impl TestHooks {
    /// Takes one fault from `remaining` if any is left.
    pub(super) fn consume(remaining: &mut u32) -> i32 {
        if *remaining > 0 {
            *remaining -= 1;
            1
        } else {
            0
        }
    }
}
