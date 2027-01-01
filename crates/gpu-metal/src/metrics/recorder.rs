use crate::batch::FrameCounters;

use super::{FrameMarks, FrameStats, MetricsWindow, Tracked, Windows};

// ---------------------------------------------------------------------------------------------
// The recorder
// ---------------------------------------------------------------------------------------------

/// The presenter's measurement windows and whole-run totals, with the rules that put a finished frame or a consumed timing result in
/// them. It lives behind the presenter's one lock and is written by the render thread only; it holds fixed storage (two windows, each
/// seven histograms), so recording allocates nothing and is O(1).
#[derive(Default)]
pub(crate) struct Recorder {
    /// The pending, current and last ended windows.
    pub(crate) windows: Windows<FrameStats>,
    /// The whole run's figures, every sample whatever its window (the end-of-run record's totals).
    pub(crate) totals: FrameStats,
    /// Timing results the native ring had no room for (never expected: the ring holds more than can be outstanding).
    pub(crate) timing_lost: u64,
    /// The previous drawable's presented time (zero until one was shown): presentation intervals are between consecutive presented
    /// times.
    previous_presented: u64,
    /// The first mark of the frame step in flight, from when the render thread started it until it has recorded it: the owner's
    /// progress fence. A step that began before a window's end may still register a frame committed before that end, so the window
    /// is not final while one is in flight.
    in_flight_since: Option<u64>,
    /// The commit marks of committed frames whose presentation result is not yet consumed, whatever window they belong to: a drawable
    /// committed before a window opens can be shown inside it, and the interval it closes is that window's sample. Bounded by the
    /// drawable pool and the one-frame-in-flight rule; `pending_overflow` says the bound was exceeded (the figures are then
    /// insufficient evidence, never final).
    pending_presentations: [PendingPresentation; PENDING_PRESENTATIONS],
    pending_len: usize,
    pending_overflow: bool,
    /// The render thread has ended: no frame will be committed or shown again, so a window's closing interval cannot appear.
    stopped: bool,
}

/// A committed frame whose presentation is to come: its commit mark (`t5`, what the result is settled by) and the earliest instant it
/// can have been shown: the clock read **before** `commit` was called (`t5` is read after it returns and can be late).
#[derive(Clone, Copy, Default)]
struct PendingPresentation {
    t5: u64,
    not_before: u64,
}

/// How many committed frames' presentations the recorder tracks at once.
const PENDING_PRESENTATIONS: usize = 16;

impl Recorder {
    /// The render thread starts a frame step whose first mark is `t0`.
    pub(crate) fn begin_step(&mut self, t0: u64) {
        self.in_flight_since = Some(t0);
    }

    /// The render thread has recorded the step (or found nothing to record).
    pub(crate) fn end_step(&mut self) {
        self.in_flight_since = None;
    }

    /// Whether this owner has accounted for everything that can still change a window ending at `end`: no step that began before it
    /// is unrecorded, and no frame committed before it still has its presentation to come (its drawable can be shown inside the
    /// window whatever its commit time, and the interval it closes belongs to the window). A frame committed at or after `end` is
    /// shown after it and cannot matter.
    pub(crate) fn accounted_through(&self, end: u64) -> bool {
        self.in_flight_since.is_none_or(|since| since >= end)
            && !self.pending_overflow
            && !self.pending_presentations[..self.pending_len]
                .iter()
                .any(|pending| pending.not_before < end)
    }

    /// The tracking bound was exceeded at some point: a reading can never be shown as final after that.
    pub(crate) fn evidence_lost(&self) -> bool {
        self.pending_overflow
    }

    /// A frame was committed (`t5`, with `submitted` read before the commit call): its presentation is to come, and cannot be earlier
    /// than `submitted`, nor, in a clock that is monotonic, than `t5` unless `t5` was read late.
    fn owe_presentation(&mut self, t5: u64, submitted: u64) {
        let not_before = if submitted == 0 {
            t5
        } else {
            submitted.min(t5)
        };
        if self.pending_len < PENDING_PRESENTATIONS {
            self.pending_presentations[self.pending_len] = PendingPresentation { t5, not_before };
            self.pending_len += 1;
        } else {
            self.pending_overflow = true;
        }
    }

    /// The presentation of the frame committed at `t5` was consumed.
    fn settle_presentation(&mut self, t5: u64) {
        if let Some(index) = self.pending_presentations[..self.pending_len]
            .iter()
            .position(|pending| pending.t5 == t5)
        {
            self.pending_len -= 1;
            self.pending_presentations[index] = self.pending_presentations[self.pending_len];
        }
    }

    /// A committed frame step: with valid marks its intervals (the CPU total once, as that frame's own sum) and counts, and two
    /// results still to come (its GPU time and its presentation); with invalid marks it is counted and not sampled. Admitted by the
    /// frame's commit mark `t5`.
    #[cfg(test)]
    pub(crate) fn drawn(&mut self, marks: &FrameMarks, counters: &FrameCounters) {
        self.drawn_at(marks, marks.t5, counters);
    }

    /// [`drawn`](Self::drawn) with the clock read before the commit call (`submitted`, zero if unknown): the earliest the frame's
    /// drawable can have been shown, which finality rests on.
    pub(crate) fn drawn_at(
        &mut self,
        marks: &FrameMarks,
        submitted: u64,
        counters: &FrameCounters,
    ) {
        let Some(intervals) = marks.intervals() else {
            // Counted and not sampled, but the command buffer was committed (when `t5` is set) and its GPU time and presentation will
            // arrive: they are owed to the window of the commit mark, so completion reconciliation does not lose them.
            self.totals.count_invalid_marks();
            if marks.t5 != 0 {
                self.owe_presentation(marks.t5, submitted);
            }
            let at = if marks.t5 != 0 { marks.t5 } else { marks.t0 };
            if let Some(tracked) = self.windows.admit(at) {
                tracked.stats.count_invalid_marks();
                if marks.t5 != 0 {
                    tracked.stats.outstanding = tracked.stats.outstanding.saturating_add(2);
                }
            }
            return;
        };
        let (instances, calls, binds, checker) = (
            counters.instances,
            counters.batches,
            counters.texture_binds,
            counters.checker,
        );
        self.totals.record_intervals(intervals);
        self.totals.count_frame(instances, calls, binds, checker);
        self.owe_presentation(marks.t5, submitted);
        if let Some(tracked) = self.windows.admit(marks.t5) {
            tracked.stats.record_intervals(intervals);
            tracked.stats.count_frame(instances, calls, binds, checker);
            tracked.stats.outstanding = tracked.stats.outstanding.saturating_add(2);
        }
    }

    /// A frame step that committed nothing (skipped or abandoned): counted, admitted by its first mark, never sampled.
    pub(crate) fn not_drawn(&mut self, t0: u64) {
        self.totals.count_skipped();
        if let Some(tracked) = self.windows.admit(t0) {
            tracked.stats.count_skipped();
        }
    }

    /// A command buffer's GPU timestamps, belonging to the frame committed at `t5`.
    pub(crate) fn gpu(&mut self, t5: u64, start_ns: u64, end_ns: u64) {
        self.totals.record_gpu(start_ns, end_ns);
        if let Some(tracked) = self.windows.admit(t5) {
            tracked.stats.record_gpu(start_ns, end_ns);
            tracked.stats.outstanding = tracked.stats.outstanding.saturating_sub(1);
        }
    }

    /// A drawable's presented time (zero: never shown), belonging to the frame committed at `t5`. The frame's own counts (presented or
    /// not, and the result it owed) go to the window of its commit mark. The presentation **interval** from the previous presented
    /// drawable is a pair of timestamps and is attributed by them, not by the commit: for each window the owner keeps, an interval
    /// whose two ends lie inside it is sampled there; one with exactly one end inside crosses the window's start or end and is
    /// counted as excluded there; any other is not that window's. A frame committed before a window whose drawable is shown inside it
    /// therefore still gives the window its interval. A window is final once every frame submitted before its end has had its
    /// presentation consumed ([`accounted_through`](Self::accounted_through)) **and** its closing interval is known
    /// ([`closing_pending`](Self::closing_pending)).
    pub(crate) fn presented(&mut self, t5: u64, presented_ns: u64) {
        self.settle_presentation(t5);
        let previous = self.previous_presented;
        let interval = (presented_ns != 0 && previous != 0 && presented_ns >= previous)
            .then_some((previous, presented_ns));
        if presented_ns == 0 {
            Self::note(&mut self.totals.not_presented);
        } else {
            Self::note(&mut self.totals.presented);
            if let Some((from, to)) = interval {
                self.totals.presentation_interval.record(to - from);
            }
            self.previous_presented = presented_ns;
        }
        if let Some(tracked) = self.windows.admit(t5) {
            tracked.stats.outstanding = tracked.stats.outstanding.saturating_sub(1);
            if presented_ns == 0 {
                Self::note(&mut tracked.stats.not_presented);
            } else {
                Self::note(&mut tracked.stats.presented);
            }
        }
        if let Some((from, to)) = interval {
            if let Some(tracked) = self.windows.current_mut() {
                Self::interval_in(tracked, from, to);
            }
            if let Some(tracked) = self.windows.last_ended_mut() {
                Self::interval_in(tracked, from, to);
            }
        }
    }

    /// One presentation interval against one window: sampled when both ends lie inside; counted as excluded when exactly one does (it
    /// crosses the window's start or its end); not that window's when neither does.
    fn interval_in(tracked: &mut Tracked<FrameStats>, from: u64, to: u64) {
        match (tracked.window.contains(from), tracked.window.contains(to)) {
            (true, true) => tracked.stats.presentation_interval.record(to - from),
            (true, false) | (false, true) => Self::note(&mut tracked.stats.excluded_intervals),
            (false, false) => {}
        }
    }

    /// The render thread has ended: nothing will be committed or shown again.
    pub(crate) fn stop(&mut self) {
        self.stopped = true;
    }

    /// Whether the window's **closing interval** is still to come: its latest shown drawable lies inside it (`previous_presented`), so
    /// the next drawable shown after the end closes an interval that crosses the end, which r3 counts as excluded. Until a drawable
    /// has been shown at or after the end (or the thread has ended), that count can still grow by one, so the reading is not final.
    pub(crate) fn closing_pending(&self, window: &MetricsWindow) -> bool {
        !self.stopped && self.previous_presented != 0 && window.contains(self.previous_presented)
    }

    fn note(counter: &mut u64) {
        *counter = counter.saturating_add(1);
    }
}
