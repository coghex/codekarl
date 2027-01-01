use crate::batch::FrameCounters;

use super::super::{FrameMarks, Recorder};
use super::window;

// --- the recorder ---

#[test]
fn the_six_marks_give_contiguous_intervals_whose_components_sum_to_the_total_exactly() {
    let marks = FrameMarks {
        t0: 100,
        t1: 130,
        t2: 200,
        t3: 260,
        t4: 1260,
        t5: 1300,
    };
    let intervals = marks.intervals().expect("valid marks");
    assert_eq!(
        (
            intervals.ledger,
            intervals.build,
            intervals.acquire,
            intervals.encode
        ),
        (30, 70, 1000, (260 - 200) + (1300 - 1260))
    );
    assert_eq!(
        intervals.cpu_total,
        intervals.ledger + intervals.build + intervals.encode
    );
    assert_eq!(
        intervals.cpu_total,
        (marks.t3 - marks.t0) + (marks.t5 - marks.t4)
    );
    // Negative control: the acquisition (t4 - t3) is not in the total; adding it would make the total t5 - t0.
    assert_ne!(intervals.cpu_total, marks.t5 - marks.t0);
    assert_eq!(marks.t5 - marks.t0 - intervals.cpu_total, intervals.acquire);
}

#[test]
fn a_missing_or_decreasing_mark_is_invalid() {
    let good = FrameMarks {
        t0: 1,
        t1: 2,
        t2: 3,
        t3: 4,
        t4: 5,
        t5: 6,
    };
    assert!(good.intervals().is_some());
    for broken in [
        FrameMarks { t0: 0, ..good },
        FrameMarks { t5: 0, ..good },
        FrameMarks { t2: 9, ..good },
        FrameMarks { t4: 3, ..good },
    ] {
        assert_eq!(broken.intervals(), None, "{broken:?}");
    }
}

/// Marks of a frame whose first mark is `t0`: ledger 10 us, build 20 us, encode before `nextDrawable` 5 us, acquire `hold`
/// ns, encode after 15 us.
fn frame_marks(t0: u64, hold: u64) -> FrameMarks {
    let t1 = t0 + 10_000;
    let t2 = t1 + 20_000;
    let t3 = t2 + 5_000;
    let t4 = t3 + hold;
    let t5 = t4 + 15_000;
    FrameMarks {
        t0,
        t1,
        t2,
        t3,
        t4,
        t5,
    }
}

fn counters() -> FrameCounters {
    FrameCounters {
        instances: 9,
        batches: 3,
        texture_binds: 3,
        checker: 2,
        ..FrameCounters::default()
    }
}

fn recorder_with(start: u64, end: u64) -> Recorder {
    let mut recorder = Recorder::default();
    recorder
        .windows
        .request(window(1, start, Some(end)))
        .unwrap();
    recorder.windows.boundary(0);
    recorder
}

#[test]
fn a_committed_frame_gives_components_that_sum_to_the_total_without_the_acquisition() {
    let mut recorder = recorder_with(0, u64::MAX);
    let marks = frame_marks(1_000, 700_000);
    recorder.drawn(&marks, &counters());
    let stats = &recorder.windows.current().unwrap().stats;
    let intervals = marks.intervals().expect("valid");
    // ledger 10 + build 20 + encode (5 + 15) = 50 us; the 700 us acquisition is its own interval and not in the total.
    assert_eq!(intervals.cpu_total, 50_000);
    assert_eq!(
        intervals.ledger + intervals.build + intervals.encode,
        intervals.cpu_total
    );
    assert_eq!(intervals.acquire, 700_000);
    assert_eq!(stats.cpu_total.max_ns(), Some(50_000));
    assert_eq!(stats.acquire.max_ns(), Some(700_000));
    assert_eq!(
        (stats.frames, stats.draw_calls_max, stats.instances_max),
        (1, 3, 9)
    );
    assert_eq!(
        stats.outstanding, 2,
        "its GPU time and its presentation are still to come"
    );
}

#[test]
fn a_blocked_acquisition_adds_to_acquire_only_by_the_timestamp_arithmetic() {
    // Two frames with the same work and a 10 ms hold in the second: only the acquire interval differs, by exactly the hold.
    let free = frame_marks(1_000, 100_000).intervals().unwrap();
    let held = frame_marks(1_000, 100_000 + 10_000_000)
        .intervals()
        .unwrap();
    assert_eq!(held.acquire - free.acquire, 10_000_000);
    assert_eq!(held.cpu_total, free.cpu_total);
    assert_eq!(
        (held.ledger, held.build, held.encode),
        (free.ledger, free.build, free.encode)
    );
    // The same through the recorder: the total's histogram holds the one figure twice.
    let mut recorder = recorder_with(0, u64::MAX);
    recorder.drawn(&frame_marks(1_000, 100_000), &counters());
    recorder.drawn(&frame_marks(2_000_000, 10_100_000), &counters());
    let stats = &recorder.windows.current().unwrap().stats;
    assert_eq!(stats.cpu_total.count(), 2);
    assert_eq!(stats.cpu_total.max_ns(), Some(50_000));
    assert_eq!(stats.acquire.max_ns(), Some(10_100_000));
}

#[test]
fn skipped_frames_are_counted_and_not_sampled_and_invalid_marks_likewise() {
    let mut recorder = recorder_with(0, u64::MAX);
    recorder.not_drawn(500);
    recorder.not_drawn(600);
    let mut broken = frame_marks(1_000, 1_000);
    broken.t3 = broken.t2 - 1; // out of order
    recorder.drawn(&broken, &counters());
    let mut zero = frame_marks(1_000, 1_000);
    zero.t4 = 0;
    recorder.drawn(&zero, &counters());
    // No commit mark at all: nothing was committed that the native ring will ever report.
    let mut uncommitted = frame_marks(1_000, 1_000);
    uncommitted.t5 = 0;
    recorder.drawn(&uncommitted, &counters());
    let stats = &recorder.windows.current().unwrap().stats;
    assert_eq!(
        (stats.skipped, stats.invalid_marks, stats.frames),
        (2, 3, 0)
    );
    assert_eq!(stats.cpu_total.count(), 0, "nothing was sampled");
    assert_eq!(
        stats.outstanding, 4,
        "the two invalid-mark frames that were committed still owe their GPU time and presentation; the uncommitted one owes none"
    );
    // Their results arrive and are reconciled by the commit mark, so completion is not lost to the invalid marks.
    for frame in [&broken, &zero] {
        recorder.gpu(frame.t5, 10, 20);
        recorder.presented(frame.t5, 90_000);
    }
    let stats = &recorder.windows.current().unwrap().stats;
    assert_eq!(stats.outstanding, 0);
    assert_eq!(
        (recorder.totals.skipped, recorder.totals.invalid_marks),
        (2, 3)
    );
}

#[test]
fn an_inverted_gpu_pair_is_counted_invalid_and_not_sampled_and_a_valid_one_is() {
    let mut recorder = recorder_with(0, u64::MAX);
    let marks = frame_marks(1_000, 1_000);
    recorder.drawn(&marks, &counters());
    recorder.drawn(&frame_marks(100_000, 1_000), &counters());
    recorder.gpu(marks.t5, 900, 400); // the end before the start
    recorder.gpu(marks.t5 + 99_000, 5_000, 25_000);
    let stats = &recorder.windows.current().unwrap().stats;
    assert_eq!(stats.invalid_gpu, 1);
    assert_eq!(stats.gpu.count(), 1);
    assert_eq!(stats.gpu.max_ns(), Some(20_000));
    assert_eq!(
        stats.outstanding, 2,
        "two frames owed two results each; two were consumed"
    );
}

#[test]
fn presentation_intervals_are_recorded_for_presented_drawables_only_and_never_across_the_window() {
    let mut recorder = recorder_with(10_000_000, 40_000_000);
    // Presented times in ms: 8 (before the window), 12, 28, never shown, 30, 45 (after the window). Each belongs to a frame
    // committed at a time of its own (t5), which decides the window it counts in.
    for (frame_t5, presented) in [
        (9_000_000, 8_000_000),
        (13_000_000, 12_000_000),
        (29_000_000, 28_000_000),
        (31_000_000, 0),
        (32_000_000, 30_000_000),
        (41_000_000, 45_000_000),
    ] {
        recorder.presented(frame_t5, presented);
    }
    let stats = &recorder.windows.current().unwrap().stats;
    // Frames committed inside (13, 29, 31, 32 ms): presented 12 and 28 ms, never shown, 30 ms. Intervals by their own ends: 12 - 8
    // crosses the start (excluded), 28 - 12 = 16 ms and 30 - 28 = 2 ms are inside (the unshown drawable did not become the
    // previous one), and 45 - 30 crosses the end (excluded), though its frame was committed after the window.
    assert_eq!(stats.presented, 3);
    assert_eq!(stats.not_presented, 1);
    assert_eq!(stats.presentation_interval.count(), 2);
    assert_eq!(stats.presentation_interval.max_ns(), Some(16_000_000));
    assert_eq!(
        stats.excluded_intervals, 2,
        "12 ms - 8 ms crosses the start and 45 ms - 30 ms crosses the end"
    );
    // The whole run's totals hold every interval whatever the window: 4, 16, 2 and 15 ms.
    assert_eq!(recorder.totals.presentation_interval.count(), 4);
    assert_eq!(
        (recorder.totals.presented, recorder.totals.not_presented),
        (5, 1)
    );
}

#[test]
fn an_interval_inside_the_window_counts_though_its_frame_was_committed_before_the_window() {
    let mut recorder = recorder_with(100, 200);
    // Two drawables shown at 105 and 110, both inside; their frames were committed at 90 and 95, before the window opens.
    recorder.presented(90, 105);
    recorder.presented(95, 110);
    let tracked = recorder.windows.current().unwrap();
    assert_eq!(
        tracked.stats.presentation_interval.count(),
        1,
        "the 5 ns interval has both ends inside"
    );
    assert_eq!(tracked.stats.presentation_interval.max_ns(), Some(5));
    assert_eq!(
        (tracked.stats.presented, tracked.outside),
        (0, 2),
        "the frames themselves are outside: their commit marks decide their own counts"
    );
    // And the other way: a frame committed inside whose two shown times lie before the window gives the window nothing.
    let mut early = recorder_with(100, 200);
    early.presented(150, 20);
    early.presented(160, 30);
    let tracked = early.windows.current().unwrap();
    assert_eq!(tracked.stats.presentation_interval.count(), 0);
    assert_eq!(
        tracked.stats.excluded_intervals, 0,
        "an interval that touches the window nowhere is not its exclusion"
    );
    assert_eq!(tracked.stats.presented, 2);
}

#[test]
fn an_interval_across_two_kept_windows_is_excluded_from_both_and_sampled_in_neither() {
    let mut recorder = recorder_with(100, 200);
    recorder.windows.request(window(2, 200, Some(300))).unwrap();
    recorder.windows.boundary(250);
    recorder.presented(120, 190);
    recorder.presented(260, 210);
    let first = recorder.windows.get(1).unwrap();
    let second = recorder.windows.get(2).unwrap();
    assert_eq!(
        (
            first.stats.presentation_interval.count(),
            first.stats.excluded_intervals
        ),
        (0, 1),
        "190 -> 210 starts inside the first window and ends past it: it crosses its end"
    );
    assert_eq!(
        (
            second.stats.presentation_interval.count(),
            second.stats.excluded_intervals
        ),
        (0, 1)
    );
}

#[test]
fn a_window_is_not_final_while_a_frame_committed_before_it_still_has_its_presentation_to_come() {
    // W = [100_000, 200_000). Two frames were committed before it (t5 = 52_000 and 61_000); their drawables are shown at 105_000
    // and 110_000, inside the window. Until those results are consumed the window cannot be final: they add an interval to it.
    let mut recorder = recorder_with(100_000, 200_000);
    let (first, second) = (frame_marks(1_000, 1_000), frame_marks(10_000, 1_000));
    assert!(first.t5 < 100_000 && second.t5 < 100_000);
    recorder.drawn(&first, &counters());
    recorder.drawn(&second, &counters());
    assert_eq!(
        recorder.windows.current().unwrap().stats.outstanding,
        0,
        "no frame of the window owes anything"
    );
    assert!(
        !recorder.accounted_through(200_000),
        "two presentations are to come"
    );
    recorder.presented(first.t5, 105_000);
    assert!(!recorder.accounted_through(200_000), "one is still to come");
    recorder.presented(second.t5, 110_000);
    assert!(
        recorder.accounted_through(200_000),
        "everything committed before the end was consumed"
    );
    let stats = &recorder.windows.current().unwrap().stats;
    assert_eq!(
        stats.presentation_interval.count(),
        1,
        "the 5,000 ns interval between the two shown times"
    );
    assert_eq!(stats.presentation_interval.max_ns(), Some(5_000));
    // A frame committed at or after the end is shown after it and cannot change the window.
    let mut late = frame_marks(250_000, 1_000);
    late.t5 = 300_000;
    recorder.drawn(&late, &counters());
    assert!(recorder.accounted_through(200_000));
}

#[test]
fn a_late_commit_stamp_does_not_hide_a_presentation_that_can_already_have_happened() {
    // W = [100_000, 200_000); a drawable was shown at 150_000. A new command is submitted at 180_000 (the clock read before the
    // commit call) and shown at 190_000, but the render thread is descheduled after the submission and reads its commit mark
    // only at 210_000, after the window's end. The commit mark says "after the end"; the submission says it may already be shown.
    let mut recorder = recorder_with(100_000, 200_000);
    recorder.presented(1, 150_000);
    let late = FrameMarks {
        t0: 170_000,
        t1: 171_000,
        t2: 172_000,
        t3: 173_000,
        t4: 174_000,
        t5: 210_000,
    };
    recorder.drawn_at(&late, 180_000, &counters());
    assert!(
        !recorder.accounted_through(200_000),
        "submitted before the end: its presentation can fall inside the window whatever the commit mark says"
    );
    recorder.presented(late.t5, 190_000);
    assert!(recorder.accounted_through(200_000));
    let stats = &recorder.windows.current().unwrap().stats;
    assert_eq!(
        stats.presentation_interval.count(),
        1,
        "the 150_000 -> 190_000 interval is in the window"
    );
    assert_eq!(stats.presentation_interval.max_ns(), Some(40_000));
    // A frame submitted after the end cannot be shown inside the window.
    let after = FrameMarks {
        t0: 230_000,
        t1: 231_000,
        t2: 232_000,
        t3: 233_000,
        t4: 234_000,
        t5: 240_000,
    };
    recorder.drawn_at(&after, 236_000, &counters());
    assert!(recorder.accounted_through(200_000));
}

#[test]
fn the_closing_interval_keeps_a_window_open_until_a_drawable_is_shown_after_its_end() {
    let mut recorder = recorder_with(100_000, 200_000);
    let window = window(1, 100_000, Some(200_000));
    assert!(
        !recorder.closing_pending(&window),
        "nothing was shown yet: no interval can close"
    );
    recorder.presented(1, 150_000);
    assert!(
        recorder.closing_pending(&window),
        "the latest shown drawable is inside the window"
    );
    recorder.presented(2, 260_000);
    let stats = &recorder.windows.current().unwrap().stats;
    assert_eq!(
        stats.excluded_intervals, 1,
        "150_000 -> 260_000 crosses the end"
    );
    assert!(
        !recorder.closing_pending(&window),
        "a drawable was shown after the end"
    );
    // The thread ending resolves it too: nothing will be shown again.
    let mut idle = recorder_with(100_000, 200_000);
    idle.presented(1, 150_000);
    assert!(idle.closing_pending(&window));
    idle.stop();
    assert!(!idle.closing_pending(&window));
    // A window whose latest shown drawable is before it has no closing interval to wait for.
    let mut before = recorder_with(100_000, 200_000);
    before.presented(1, 50_000);
    assert!(!before.closing_pending(&window));
}

#[test]
fn a_closing_drawable_that_is_never_shown_does_not_resolve_the_closing_interval() {
    let mut recorder = recorder_with(100_000, 200_000);
    let window = window(1, 100_000, Some(200_000));
    recorder.presented(1, 150_000);
    assert!(recorder.closing_pending(&window));
    // A drawable after the end whose presented time is zero (never shown, as when the window is occluded) closes nothing.
    recorder.presented(2, 0);
    assert!(
        recorder.closing_pending(&window),
        "still pending: nothing was shown after the end"
    );
    assert_eq!(
        recorder.windows.current().unwrap().stats.excluded_intervals,
        0
    );
    recorder.stop();
    assert!(!recorder.closing_pending(&window));
}

#[test]
fn exceeding_the_tracking_bound_is_explicit_insufficient_evidence_that_never_clears() {
    let mut recorder = recorder_with(100_000, 200_000);
    let mut committed = Vec::new();
    for index in 0..17_u64 {
        let marks = frame_marks(1_000 + index * 2, 1_000);
        committed.push(marks.t5);
        recorder.drawn(&marks, &counters());
    }
    assert!(recorder.evidence_lost());
    for t5 in committed {
        recorder.presented(t5, 150_000);
    }
    assert!(recorder.evidence_lost());
    assert!(
        !recorder.accounted_through(200_000),
        "the window can no longer be shown as final"
    );
}

#[test]
fn the_progress_fence_holds_while_a_step_that_began_before_the_end_is_unrecorded() {
    let mut recorder = recorder_with(100, 200);
    assert!(recorder.accounted_through(200), "no step in flight");
    recorder.begin_step(150);
    assert!(
        !recorder.accounted_through(200),
        "a step began before the end and is not recorded"
    );
    recorder.end_step();
    assert!(recorder.accounted_through(200));
    recorder.begin_step(250);
    assert!(
        recorder.accounted_through(200),
        "a step that began after the end cannot own work before it"
    );
}

#[test]
fn a_result_arriving_after_the_end_belongs_to_the_frame_that_was_committed_before_it() {
    let mut recorder = recorder_with(1_000, 100_000);
    let inside = frame_marks(2_000, 1_000); // t5 = 2_000 + 51_000 = 53_000, inside
    let after = frame_marks(120_000, 1_000); // committed after the end
    recorder.drawn(&inside, &counters());
    recorder.drawn(&after, &counters());
    recorder.windows.boundary(130_000);
    // The window has ended (the boundary ended it), and the GPU and presentation of the inside frame arrive now.
    recorder.gpu(inside.t5, 10, 30);
    recorder.presented(inside.t5, 90_000);
    let window = recorder.windows.get(1).expect("kept");
    assert_eq!(
        window.stats.frames, 1,
        "the frame committed after the end is outside"
    );
    assert_eq!(window.outside, 1);
    assert_eq!(
        window.stats.gpu.count(),
        1,
        "admitted to the window though it arrived after the end"
    );
    assert_eq!(window.stats.presented, 1);
    assert_eq!(window.stats.outstanding, 0);
}

// --- recording allocates nothing ---

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

/// Counts the allocations of the calling thread; every other thread's go through unchanged.
struct Counting;

// SAFETY: every method forwards to `System` unchanged; the count is a thread-local cell that allocates nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.with(|count| count.set(count.get() + 1));
        // SAFETY: the caller's layout contract is passed on as it came.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the pointer and layout are the ones `alloc` gave, passed on as they came.
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        ALLOCATIONS.with(|count| count.set(count.get() + 1));
        // SAFETY: the arguments are the ones the caller guaranteed, passed on as they came.
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

#[test]
fn recording_many_frames_and_results_allocates_nothing_after_warm_up() {
    let mut recorder = recorder_with(0, u64::MAX);
    // Warm-up: the first frame, GPU result and presentation (the lock, the windows and the first window's storage exist already).
    recorder.drawn(&frame_marks(1_000, 1_000), &counters());
    recorder.gpu(1_000, 10, 20);
    recorder.presented(1_000, 5_000);
    let before = ALLOCATIONS.with(Cell::get);
    for frame in 0..10_000_u64 {
        let t0 = 100_000 + frame * 20_000;
        let marks = frame_marks(t0, 1_000 + frame % 7);
        recorder.drawn(&marks, &counters());
        recorder.gpu(marks.t5, 100, 100 + frame % 13);
        recorder.presented(marks.t5, 5_000 + (frame + 1) * 16_667);
        if frame % 100 == 0 {
            recorder.not_drawn(t0);
        }
    }
    let after = ALLOCATIONS.with(Cell::get);
    assert_eq!(after - before, 0, "recording 10,000 frames allocated");
    assert_eq!(recorder.totals.frames, 10_001);
}
