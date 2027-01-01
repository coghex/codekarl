use super::{FrameMarks, FrameStats, PENDING_PRESENTATIONS, Windows, default_clock};

// ---------------------------------------------------------------------------------------------
// The recorder
// ---------------------------------------------------------------------------------------------

/// A pending record expires when this many **later** presents have resolved without it.
const EXPIRES_AFTER_LATER_RESOLVED: u32 = 8;
/// A pending record expires this long after its own present fence was seen signalled.
const EXPIRES_AFTER_FENCE_NS: u64 = 1_000_000_000;
/// The resolved presents remembered for pairing: a pair is formed by whichever of its two resolves second.
const REMEMBERED_RESOLVED: usize = 16;

/// A present whose timing feedback has not arrived: its `presentID` (the frame's number), its hand-off mark `t5` (what the result is
/// settled by), how many later presents have resolved, and when its present fence was seen signalled (zero: not yet).
#[derive(Clone, Copy, Default)]
pub(super) struct PendingPresent {
    pub(super) id: u32,
    t5: u64,
    later_resolved: u32,
    fence_seen: u64,
}

/// A present whose timing resolved: kept so that a neighbour that resolves later forms its interval.
#[derive(Clone, Copy, Default)]
struct ResolvedPresent {
    id: u32,
    t5: u64,
    actual: u64,
}

/// The presenter's measurement windows and whole-run totals, with the rules that put a finished frame, a timestamp result or a
/// presentation feedback record in them. It lives behind the presenter's one lock and is written by the render thread only; it holds
/// fixed storage (two windows, each seven histograms, two rings of 16), so recording allocates nothing and is O(1).
///
/// **The presentation protocol (bounded).** Feedback is asynchronous: the presentation engine returns timings when it has them and
/// keeps only a bounded history. Each present with timing adds a pending record to a ring of [`PENDING_PRESENTATIONS`]; a record
/// leaves the ring only by being **resolved** (its actual present time read) or **expired**: 8 later presents resolved, or 1 s after
/// its own present fence was seen signalled, or the ring is full and a new record must enter (the oldest expires). An expired record
/// is final: its frame counts as presentation expired in its window and neither interval that needs it is sampled. An interval is
/// formed only from two **consecutive** `presentID`s both resolved (a gap forms none), the later one's time minus the earlier one's,
/// and is admitted by the `t5` of its later frame. A window's reading stays not final while any pending record handed off before its
/// end is unresolved and unexpired, so a temporarily empty answer never finalises a window.
#[derive(Default)]
pub(crate) struct Recorder {
    /// The pending, current and last ended windows.
    pub(crate) windows: Windows<FrameStats>,
    /// The whole run's figures, every sample whatever its window (the end-of-run record's totals).
    pub(crate) totals: FrameStats,
    /// Why GPU time is unavailable (the queue family has no valid timestamp bits), if it is.
    pub(crate) gpu_unavailable: Option<&'static str>,
    /// Why presentation intervals are unavailable (the extension is not advertised), if they are.
    pub(crate) presentation_unavailable: Option<&'static str>,
    /// The first mark of the frame step in flight, from when the render thread started it until it has recorded it: the owner's
    /// progress fence.
    in_flight_since: Option<u64>,
    pub(super) pending: [PendingPresent; PENDING_PRESENTATIONS],
    pub(super) pending_len: usize,
    resolved: [ResolvedPresent; REMEMBERED_RESOLVED],
    resolved_next: usize,
    resolved_len: usize,
    /// The render thread has ended: no frame will be presented or resolved again.
    stopped: bool,
}

impl Recorder {
    /// A recorder that says why GPU time or presentation intervals are unavailable, if they are.
    #[cfg(test)]
    pub(crate) fn new(
        gpu_unavailable: Option<&'static str>,
        presentation_unavailable: Option<&'static str>,
    ) -> Self {
        Self {
            gpu_unavailable,
            presentation_unavailable,
            ..Self::default()
        }
    }

    /// The render thread starts a frame step whose first mark is `t0`.
    pub(crate) fn begin_step(&mut self, t0: u64) {
        self.in_flight_since = Some(t0);
    }

    /// The render thread has recorded the step (or found nothing to record).
    pub(crate) fn end_step(&mut self) {
        self.in_flight_since = None;
    }

    /// Whether this owner has accounted for everything that can still change a window ending at `end`: no step that began before it
    /// is unrecorded, and no present handed off before it still has its feedback to come (unresolved and unexpired: it resolves or
    /// expires within a second of its fence). A present handed off at or after `end` cannot matter.
    pub(crate) fn accounted_through(&self, end: u64) -> bool {
        self.in_flight_since.is_none_or(|since| since >= end)
            && !self.pending[..self.pending_len]
                .iter()
                .any(|pending| pending.t5 < end)
    }

    /// Whether any present is still pending (idle polling continues while one is).
    pub(crate) fn has_pending(&self) -> bool {
        self.pending_len != 0
    }

    /// A frame handed off with valid or invalid marks. With valid marks its intervals (the CPU total once, as that frame's own sum)
    /// and counts, and one result still to come when GPU time is available; with invalid marks it is counted and not sampled. A
    /// frame presented with timing (`present_id`) enters the pending ring. Admitted by the frame's hand-off mark `t5`.
    pub(crate) fn drawn(
        &mut self,
        marks: &FrameMarks,
        present_id: Option<u32>,
        counters: &crate::batch::FrameCounters,
        table_binds: u64,
    ) {
        let owed_gpu = u64::from(self.gpu_unavailable.is_none() && marks.t5 != 0);
        let Some(intervals) = marks.intervals() else {
            self.totals.count_invalid_marks();
            let at = if marks.t5 != 0 { marks.t5 } else { marks.t0 };
            if let Some(tracked) = self.windows.admit(at) {
                tracked.stats.count_invalid_marks();
                tracked.stats.outstanding = tracked.stats.outstanding.saturating_add(owed_gpu);
            }
            if marks.t5 != 0
                && let Some(id) = present_id
            {
                self.owe_presentation(id, marks.t5);
            }
            return;
        };
        let (instances, calls, binds, checker) = (
            counters.instances,
            counters.batches,
            table_binds,
            counters.checker,
        );
        self.totals.record_intervals(intervals);
        self.totals.count_frame(instances, calls, binds, checker);
        if let Some(tracked) = self.windows.admit(marks.t5) {
            tracked.stats.record_intervals(intervals);
            tracked.stats.count_frame(instances, calls, binds, checker);
            tracked.stats.outstanding = tracked.stats.outstanding.saturating_add(owed_gpu);
        }
        if let Some(id) = present_id {
            self.owe_presentation(id, marks.t5);
        }
    }

    /// A frame step that presented nothing (skipped or abandoned): counted, admitted by its first mark, never sampled.
    pub(crate) fn not_drawn(&mut self, t0: u64) {
        self.totals.count_skipped();
        if let Some(tracked) = self.windows.admit(t0) {
            tracked.stats.count_skipped();
        }
    }

    /// A frame's GPU time (`None`: invalid, counted and not sampled), belonging to the frame handed off at `t5`.
    pub(crate) fn gpu(&mut self, t5: u64, nanoseconds: Option<u64>) {
        self.totals.record_gpu(nanoseconds);
        if let Some(tracked) = self.windows.admit(t5) {
            tracked.stats.record_gpu(nanoseconds);
            tracked.stats.outstanding = tracked.stats.outstanding.saturating_sub(1);
        }
    }

    /// The present with `presentID` `id`, handed off at `t5`, was presented with timing: its feedback is to come.
    fn owe_presentation(&mut self, id: u32, t5: u64) {
        if self.pending_len == PENDING_PRESENTATIONS {
            // The ring is full: the oldest (the first, the ring being in arrival order) expires to make room.
            self.expire_at(0);
        }
        self.pending[self.pending_len] = PendingPresent {
            id,
            t5,
            later_resolved: 0,
            fence_seen: 0,
        };
        self.pending_len += 1;
    }

    /// The present fence of the frame whose `presentID` is `id` was seen signalled at `now`: its record expires a second later.
    pub(crate) fn fence_seen(&mut self, id: u32, now: u64) {
        if let Some(pending) = self.pending[..self.pending_len]
            .iter_mut()
            .find(|pending| pending.id == id)
        {
            pending.fence_seen = pending.fence_seen.max(now.max(1));
        }
    }

    /// Expires the records whose fence was seen a second ago or more.
    pub(crate) fn expire_due(&mut self, now: u64) {
        let mut index = 0;
        while index < self.pending_len {
            let pending = self.pending[index];
            if pending.fence_seen != 0
                && now.saturating_sub(pending.fence_seen) >= EXPIRES_AFTER_FENCE_NS
            {
                self.expire_at(index);
            } else {
                index += 1;
            }
        }
    }

    /// Removes the pending record at `index` (keeping arrival order) as expired: final, counted in its frame's window.
    fn expire_at(&mut self, index: usize) {
        let expired = self.pending[index];
        self.pending.copy_within(index + 1..self.pending_len, index);
        self.pending_len -= 1;
        FrameStats::add(&mut self.totals.presentation_expired, 1);
        if let Some(tracked) = self.windows.admit(expired.t5) {
            FrameStats::add(&mut tracked.stats.presentation_expired, 1);
        }
    }

    /// The feedback for the present `id` arrived: its actual present time on the presentation engine's own clock (zero: never shown). A record that is not pending (it expired, or was never owed) is ignored. The present is counted presented or not
    /// in its frame's window; with a resolved neighbour on either side, the interval to it is sampled and admitted by the `t5` of the
    /// later of the two frames.
    pub(crate) fn presentation_resolved(&mut self, id: u32, actual_ns: u64) {
        let Some(index) = self.pending[..self.pending_len]
            .iter()
            .position(|pending| pending.id == id)
        else {
            return;
        };
        let resolved = self.pending[index];
        self.pending.copy_within(index + 1..self.pending_len, index);
        self.pending_len -= 1;
        let (presented, not_presented) = if actual_ns == 0 { (0, 1) } else { (1, 0) };
        FrameStats::add(&mut self.totals.presented, presented);
        FrameStats::add(&mut self.totals.not_presented, not_presented);
        if let Some(tracked) = self.windows.admit(resolved.t5) {
            FrameStats::add(&mut tracked.stats.presented, presented);
            FrameStats::add(&mut tracked.stats.not_presented, not_presented);
        }
        if actual_ns != 0 {
            for neighbour in [id.wrapping_sub(1), id.wrapping_add(1)] {
                if let Some(other) = self.remembered(neighbour) {
                    let (earlier, later) = if neighbour == id.wrapping_sub(1) {
                        (other, resolved_present(resolved, actual_ns))
                    } else {
                        (resolved_present(resolved, actual_ns), other)
                    };
                    if later.actual >= earlier.actual {
                        let interval = later.actual - earlier.actual;
                        self.totals.presentation_interval.record(interval);
                        if let Some(tracked) = self.windows.admit(later.t5) {
                            tracked.stats.presentation_interval.record(interval);
                        }
                    }
                }
            }
            self.remember(resolved_present(resolved, actual_ns));
        }
        // Every older pending record has a later present resolved: the eighth expires it.
        let mut index = 0;
        while index < self.pending_len {
            if wrapping_older(self.pending[index].id, id) {
                self.pending[index].later_resolved += 1;
                if self.pending[index].later_resolved >= EXPIRES_AFTER_LATER_RESOLVED {
                    self.expire_at(index);
                    continue;
                }
            }
            index += 1;
        }
    }

    /// The resolved present `id`, if it is among the remembered.
    fn remembered(&self, id: u32) -> Option<ResolvedPresent> {
        self.resolved[..self.resolved_len]
            .iter()
            .copied()
            .find(|present| present.id == id)
    }

    fn remember(&mut self, present: ResolvedPresent) {
        self.resolved[self.resolved_next] = present;
        self.resolved_next = (self.resolved_next + 1) % REMEMBERED_RESOLVED;
        self.resolved_len = (self.resolved_len + 1).min(REMEMBERED_RESOLVED);
    }

    /// The render thread has ended: nothing will be presented or resolved again. The pending records that remain will never
    /// resolve: they expire now, final and counted.
    pub(crate) fn stop(&mut self) {
        self.stopped = true;
        while self.pending_len != 0 {
            self.expire_at(0);
        }
    }

    /// Whether the thread has ended.
    #[cfg(test)]
    pub(crate) fn stopped(&self) -> bool {
        self.stopped
    }
}

fn resolved_present(pending: PendingPresent, actual: u64) -> ResolvedPresent {
    ResolvedPresent {
        id: pending.id,
        t5: pending.t5,
        actual,
    }
}

/// Whether present `a` was made before present `b` (the ids are a wrapping counter of presents in order).
fn wrapping_older(a: u32, b: u32) -> bool {
    a != b && b.wrapping_sub(a) < u32::MAX / 2
}

// ---------------------------------------------------------------------------------------------
// The presenter's shared state
// ---------------------------------------------------------------------------------------------

/// The clock the caller gives the presenter: nanoseconds, monotonic, never zero. The application passes its own, so one window is
/// one interval on one clock for every owner.
pub type MetricsClock = std::sync::Arc<dyn Fn() -> u64 + Send + Sync>;

/// What the presenter shares with its handle for metrics: the recorder under its one lock, the condition that says it changed, the
/// clock, and the flag that says a window was requested and not yet adopted.
pub(crate) struct MetricsShared {
    pub(crate) recorder: std::sync::Mutex<Recorder>,
    pub(crate) changed: std::sync::Condvar,
    pub(crate) clock: MetricsClock,
    /// A window was requested: the render thread adopts it at its next boundary.
    pub(crate) check: std::sync::atomic::AtomicBool,
}

impl MetricsShared {
    pub(crate) fn new(clock: Option<MetricsClock>) -> Self {
        Self {
            recorder: std::sync::Mutex::new(Recorder::default()),
            changed: std::sync::Condvar::new(),
            clock: clock.unwrap_or_else(default_clock),
            check: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// The recorder, locked (a poisoned lock is read through: the recorder is plain data).
    pub(crate) fn recorder(&self) -> std::sync::MutexGuard<'_, Recorder> {
        self.recorder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn now(&self) -> u64 {
        (self.clock)()
    }
}
