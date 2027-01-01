use crate::batch::FrameCounters;

use super::super::{
    FrameMarks, FrameStats, Histogram, MetricsWindow, PENDING_PRESENTATIONS, Recorder, gpu_ns,
};
use super::value;

// --- the marks (Vulkan's order) ---

/// Marks of a frame whose first mark is `t0`: ledger 10 us, setup before the acquire 5 us, acquire `hold` ns, build 20 us,
/// encode after the build 15 us.
fn frame_marks(t0: u64, hold: u64) -> FrameMarks {
    let t1 = t0 + 10_000;
    let t2 = t1 + 5_000;
    let t3 = t2 + hold;
    let t4 = t3 + 20_000;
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

#[test]
fn the_six_marks_in_the_vulkan_order_give_contiguous_intervals_and_the_total_excludes_the_acquire_exactly()
 {
    let marks = frame_marks(1_000_000, 123_456);
    let intervals = marks.intervals().expect("valid");
    assert_eq!(intervals.ledger, 10_000, "t1 - t0");
    assert_eq!(intervals.acquire, 123_456, "t3 - t2");
    assert_eq!(intervals.build, 20_000, "t4 - t3");
    assert_eq!(intervals.encode, 5_000 + 15_000, "(t2 - t1) + (t5 - t4)");
    assert_eq!(
        intervals.cpu_total,
        (marks.t2 - marks.t0) + (marks.t5 - marks.t3),
        "everything from the slot take to the hand-off except the acquire"
    );
    assert_eq!(
        intervals.ledger + intervals.build + intervals.encode + intervals.acquire,
        marks.t5 - marks.t0,
        "the components and the acquire sum to t5 - t0 exactly"
    );
    assert_eq!(intervals.cpu_total + intervals.acquire, marks.t5 - marks.t0);
}

#[test]
fn a_missing_or_decreasing_mark_is_invalid_and_so_is_metals_order() {
    let valid = frame_marks(1_000, 100);
    assert!(valid.intervals().is_some());
    for index in 0..6 {
        let mut marks = [valid.t0, valid.t1, valid.t2, valid.t3, valid.t4, valid.t5];
        marks[index] = 0;
        let missing = FrameMarks {
            t0: marks[0],
            t1: marks[1],
            t2: marks[2],
            t3: marks[3],
            t4: marks[4],
            t5: marks[5],
        };
        assert!(missing.intervals().is_none(), "mark {index} missing");
    }
    // Metal's order: the frame is built (a mark) before the acquisition. Supplied here as the build mark before the acquire
    // returned, it decreases and is invalid, counted and not sampled.
    let metals = FrameMarks {
        t0: 1_000,
        t1: 2_000,
        t2: 3_000,
        t3: 9_000,
        t4: 4_000,
        t5: 10_000,
    };
    assert!(metals.intervals().is_none());
    let mut recorder = Recorder::default();
    recorder
        .windows
        .request(MetricsWindow {
            id: 1,
            start: 0,
            end: None,
        })
        .expect("requested");
    recorder.windows.boundary(0);
    recorder.drawn(&metals, None, &FrameCounters::default(), 1);
    assert_eq!(recorder.totals.invalid_marks, 1);
    assert_eq!(recorder.totals.frames, 0, "not sampled");
    assert_eq!(recorder.totals.cpu_total.count(), 0);
}

#[test]
fn the_total_is_the_p95_of_per_frame_sums_not_the_sum_of_component_p95s() {
    // Anti-correlated components: in each frame one component is large and the other small, so the per-frame total is
    // constant while each component's p95 is large.
    let mut stats = FrameStats::default();
    for frame in 0..100_u64 {
        let (ledger, build) = if frame % 2 == 0 {
            (1_000_000, 100_000)
        } else {
            (100_000, 1_000_000)
        };
        let t0 = 10_000_000 * (frame + 1);
        let marks = FrameMarks {
            t0,
            t1: t0 + ledger,
            t2: t0 + ledger,
            t3: t0 + ledger,
            t4: t0 + ledger + build,
            t5: t0 + ledger + build,
        };
        stats.record_intervals(marks.intervals().expect("valid"));
    }
    let p95 = |histogram: &Histogram| value(histogram, 950);
    let total = p95(&stats.cpu_total);
    assert!(
        total < p95(&stats.ledger) + p95(&stats.build),
        "the total's p95 {total} is below the sum of the components' p95s"
    );
}

// --- GPU time ---

#[test]
fn a_supplied_tick_pair_is_converted_ticks_first_and_invalid_pairs_are_counted_not_sampled() {
    // 64 valid bits, a unit period: the plain difference.
    assert_eq!(gpu_ns(100, 600, 64, 1.0), Some(500));
    // An inverted pair and a zero delta are invalid, with 64 bits and with fewer.
    assert_eq!(gpu_ns(600, 100, 64, 1.0), None);
    assert_eq!(gpu_ns(77, 77, 64, 1.0), None);
    assert_eq!(
        gpu_ns(600, 100, 36, 1.0),
        None,
        "an end 'before' its start is a delta of half the range or more"
    );
    assert_eq!(gpu_ns(5, 5, 36, 1.0), None);
    // 36 valid bits: the counter wrapped between the two reads; the delta is taken modulo 2^36 and the undefined bits above
    // are masked.
    let wrap = 1_u64 << 36;
    assert_eq!(gpu_ns(wrap - 10, 15, 36, 1.0), Some(25), "wrapped");
    assert_eq!(
        gpu_ns((7 << 40) | (wrap - 10), (3 << 44) | 15, 36, 1.0),
        Some(25),
        "high bits masked"
    );
    // A delta of 2^(b-1) or more is invalid; one tick less is valid.
    assert_eq!(gpu_ns(0, 1 << 35, 36, 1.0), None);
    assert_eq!(gpu_ns(0, (1 << 35) - 1, 36, 1.0), Some((1 << 35) - 1));
    // A non-unit period scales exactly to rounding: 52.08 ns per tick.
    assert_eq!(gpu_ns(0, 1_000, 64, 52.08), Some(52_080));
    assert_eq!(gpu_ns(0, 3, 64, 52.08), Some(156));
    // No valid bits at all: no sample (the caller reports unavailable instead).
    assert_eq!(gpu_ns(0, 10, 0, 1.0), None);
    // Saturated, not wrapped.
    assert_eq!(gpu_ns(0, u64::MAX / 2, 64, 1.0e10), Some(u64::MAX));
}

// --- the recorder ---

fn counters() -> FrameCounters {
    FrameCounters {
        instances: 100,
        batches: 1,
        checker: 3,
        ..FrameCounters::default()
    }
}

fn recorder_with(start: u64, end: u64) -> Recorder {
    let mut recorder = Recorder::default();
    recorder
        .windows
        .request(MetricsWindow {
            id: 1,
            start,
            end: Some(end),
        })
        .expect("requested");
    recorder.windows.boundary(start.saturating_sub(1));
    recorder
}

fn current(recorder: &Recorder) -> FrameStats {
    recorder.windows.get(1).expect("the window").stats.clone()
}

#[test]
fn a_handed_off_frame_gives_components_that_sum_to_the_total_without_the_acquire() {
    let mut recorder = recorder_with(1_000, 100_000_000);
    let marks = frame_marks(10_000, 700_000);
    recorder.drawn(&marks, None, &counters(), 1);
    let stats = current(&recorder);
    assert_eq!(stats.frames, 1);
    assert_eq!(stats.cpu_total.count(), 1);
    assert_eq!(stats.instances_sum, 100);
    assert_eq!(stats.draw_calls_sum, 1);
    assert_eq!(stats.texture_binds, 1);
    assert_eq!(stats.checker_instances, 3);
    assert_eq!(stats.outstanding, 1, "its GPU time is still to come");
    recorder.gpu(marks.t5, Some(2_000_000));
    let stats = current(&recorder);
    assert_eq!(stats.gpu.count(), 1);
    assert_eq!(stats.outstanding, 0);
    // A frame whose GPU time is invalid is counted and not sampled.
    recorder.drawn(&frame_marks(20_000, 100), None, &counters(), 1);
    recorder.gpu(frame_marks(20_000, 100).t5, None);
    let stats = current(&recorder);
    assert_eq!((stats.gpu.count(), stats.invalid_gpu), (1, 1));
}

#[test]
fn without_valid_timestamp_bits_no_gpu_sample_is_owed_and_none_is_zero() {
    let mut recorder = Recorder::new(Some("timestampValidBits 0"), None);
    recorder
        .windows
        .request(MetricsWindow {
            id: 1,
            start: 0,
            end: None,
        })
        .expect("requested");
    recorder.windows.boundary(0);
    recorder.drawn(&frame_marks(10_000, 100), None, &counters(), 1);
    let stats = current(&recorder);
    assert_eq!((stats.frames, stats.outstanding), (1, 0), "nothing is owed");
    assert_eq!(
        (stats.gpu.count(), stats.invalid_gpu),
        (0, 0),
        "and no zero sample exists"
    );
    assert_eq!(recorder.gpu_unavailable, Some("timestampValidBits 0"));
}

#[test]
fn skipped_frames_are_counted_and_not_sampled() {
    let mut recorder = recorder_with(1_000, 100_000_000);
    recorder.not_drawn(5_000);
    recorder.not_drawn(6_000);
    assert_eq!(recorder.totals.skipped, 2);
    assert_eq!(current(&recorder).skipped, 2);
    assert_eq!(current(&recorder).cpu_total.count(), 0);
}

// --- presentation feedback (deterministic, supplied) ---

/// A recorder with presents `ids` handed off at `t5 = 10_000 * (index + 1)` and owing their feedback, the first window open
/// from 0 to `end`.
fn presenting(ids: &[u32], end: u64) -> Recorder {
    let mut recorder = recorder_with(1, end);
    for (index, &id) in ids.iter().enumerate() {
        let mut marks = frame_marks(10_000 * (index as u64 + 1), 100);
        marks.t5 = marks.t4 + 15_000;
        // Shift the whole frame so t5 is exactly the stated value.
        let shift = 10_000 * (index as u64 + 1) + 200_000 - marks.t5;
        let marks = FrameMarks {
            t0: marks.t0 + shift,
            t1: marks.t1 + shift,
            t2: marks.t2 + shift,
            t3: marks.t3 + shift,
            t4: marks.t4 + shift,
            t5: marks.t5 + shift,
        };
        recorder.drawn(&marks, Some(id), &counters(), 1);
    }
    recorder
}

#[test]
fn a_temporarily_empty_answer_leaves_the_record_pending_and_the_window_not_final() {
    let mut recorder = presenting(&[1, 2], 10_000_000);
    // Nothing has been reported yet: the window is not accounted for, however far the clock is past its end.
    assert!(!recorder.accounted_through(10_000_000));
    recorder.presentation_resolved(1, 5_000_000);
    assert!(
        !recorder.accounted_through(10_000_000),
        "the second is still pending"
    );
    // The next poll resolves it: the interval is admitted by the later frame's t5.
    recorder.presentation_resolved(2, 21_000_000);
    assert!(recorder.accounted_through(10_000_000));
    let stats = current(&recorder);
    assert_eq!(stats.presentation_interval.count(), 1);
    assert_eq!(stats.presented, 2);
    assert_eq!(recorder.totals.presentation_interval.count(), 1);
    let interval = value(&stats.presentation_interval, 500);
    assert!(
        (16_000_000..=16_000_000 + 250_000).contains(&interval),
        "the interval is the later actual time minus the earlier (16 ms), on its bucket's bound: {interval}"
    );
}

#[test]
fn an_interval_is_admitted_by_the_later_frames_hand_off_not_by_its_present_times() {
    // Present 1 is handed off inside the window; present 2 after its end. The interval belongs to the later frame, so it is
    // outside this window.
    let mut recorder = recorder_with(1, 220_000);
    let early = FrameMarks {
        t0: 100_000,
        t1: 100_100,
        t2: 100_200,
        t3: 100_300,
        t4: 100_400,
        t5: 200_000,
    };
    let late = FrameMarks {
        t0: 300_000,
        t1: 300_100,
        t2: 300_200,
        t3: 300_300,
        t4: 300_400,
        t5: 400_000,
    };
    recorder.drawn(&early, Some(1), &counters(), 1);
    recorder.drawn(&late, Some(2), &counters(), 1);
    recorder.presentation_resolved(1, 7_000);
    recorder.presentation_resolved(2, 17_000);
    assert_eq!(current(&recorder).presentation_interval.count(), 0);
    assert_eq!(
        recorder.totals.presentation_interval.count(),
        1,
        "the run's totals have it"
    );
}

#[test]
fn a_permanently_missing_record_expires_after_eight_later_resolved_presents_and_the_window_completes()
 {
    let ids: Vec<u32> = (1..=10).collect();
    let mut recorder = presenting(&ids, 10_000_000);
    // Present 1 never reports; 2 to 9 resolve (eight later ones).
    for id in 2..=9_u32 {
        recorder.presentation_resolved(id, 1_000_000 * u64::from(id));
        if id < 9 {
            assert_eq!(
                current(&recorder).presentation_expired,
                0,
                "after present {id}"
            );
        }
    }
    let stats = current(&recorder);
    assert_eq!(
        stats.presentation_expired, 1,
        "present 1 expired after eight later presents resolved"
    );
    assert_eq!(stats.presented, 8);
    // The pair (1, 2) formed no interval: 2 gave one with 3, and so on, but none with 1.
    assert_eq!(stats.presentation_interval.count(), 7);
    // Present 10 is still pending: the window is not final until it resolves.
    assert!(!recorder.accounted_through(10_000_000));
    recorder.presentation_resolved(10, 11_000_000);
    assert!(recorder.accounted_through(10_000_000));
}

#[test]
fn a_record_whose_fence_was_seen_a_second_ago_expires_with_an_idle_renderer() {
    let mut recorder = presenting(&[1], 10_000_000);
    recorder.fence_seen(1, 5_000_000_000);
    recorder.expire_due(5_999_999_999);
    assert!(recorder.has_pending(), "not yet a second");
    assert!(!recorder.accounted_through(10_000_000));
    recorder.expire_due(6_000_000_000);
    assert!(!recorder.has_pending());
    assert_eq!(current(&recorder).presentation_expired, 1);
    assert!(
        recorder.accounted_through(10_000_000),
        "the window now completes"
    );
    // A record whose fence was never seen does not expire by time.
    let mut waiting = presenting(&[1], 10_000_000);
    waiting.expire_due(u64::MAX);
    assert!(waiting.has_pending());
}

#[test]
fn a_seventeenth_pending_record_expires_the_oldest_counted() {
    let ids: Vec<u32> = (1..=17).collect();
    let recorder = presenting(&ids, 10_000_000);
    assert_eq!(recorder.pending_len, PENDING_PRESENTATIONS);
    assert_eq!(recorder.totals.presentation_expired, 1);
    assert_eq!(current(&recorder).presentation_expired, 1);
    assert!(
        recorder.pending[..recorder.pending_len]
            .iter()
            .all(|pending| pending.id != 1),
        "it was the oldest"
    );
}

#[test]
fn a_gap_in_present_ids_forms_no_interval_and_a_late_arrival_after_expiry_forms_none() {
    let mut gap = presenting(&[1, 3], 10_000_000);
    gap.presentation_resolved(1, 1_000_000);
    gap.presentation_resolved(3, 2_000_000);
    assert_eq!(
        current(&gap).presentation_interval.count(),
        0,
        "1 and 3 are not consecutive"
    );
    // 2 resolves after 3 expired?  Present 4 pairs with 3 even if 4 resolves first.
    let mut out_of_order = presenting(&[5, 6], 10_000_000);
    out_of_order.presentation_resolved(6, 9_000_000);
    out_of_order.presentation_resolved(5, 4_000_000);
    assert_eq!(
        current(&out_of_order).presentation_interval.count(),
        1,
        "formed by whichever resolves second"
    );
    // A partner that expired forms none: 8 later resolutions expire 7; then 7's late feedback is ignored.
    let ids: Vec<u32> = (7..=16).collect();
    let mut late = presenting(&ids, 10_000_000);
    for id in 9..=16_u32 {
        late.presentation_resolved(id, 1_000_000 * u64::from(id));
    }
    assert_eq!(current(&late).presentation_expired, 2, "7 and 8 expired");
    let before = current(&late).presentation_interval.count();
    late.presentation_resolved(8, 8_000_000);
    assert_eq!(
        current(&late).presentation_interval.count(),
        before,
        "a late arrival forms no interval"
    );
    assert_eq!(current(&late).presented, 8, "and is not counted presented");
}

#[test]
fn a_not_presented_record_is_counted_and_forms_no_interval() {
    let mut recorder = presenting(&[1, 2, 3], 10_000_000);
    recorder.presentation_resolved(1, 1_000_000);
    recorder.presentation_resolved(2, 0);
    recorder.presentation_resolved(3, 3_000_000);
    let stats = current(&recorder);
    assert_eq!((stats.presented, stats.not_presented), (2, 1));
    assert_eq!(stats.presentation_interval.count(), 0);
}

#[test]
fn the_end_of_the_thread_expires_whatever_never_resolved() {
    let mut recorder = presenting(&[1, 2], 10_000_000);
    recorder.stop();
    assert!(recorder.stopped());
    assert!(!recorder.has_pending());
    assert_eq!(recorder.totals.presentation_expired, 2);
    assert!(recorder.accounted_through(10_000_000));
}

#[test]
fn the_progress_fence_holds_while_a_step_that_began_before_the_end_is_unrecorded() {
    let mut recorder = recorder_with(1_000, 100_000);
    assert!(recorder.accounted_through(100_000));
    recorder.begin_step(50_000);
    assert!(!recorder.accounted_through(100_000));
    assert!(
        recorder.accounted_through(40_000),
        "a step that began at or after the end cannot matter"
    );
    recorder.end_step();
    assert!(recorder.accounted_through(100_000));
}

/// The ring of pending presents stays within its bound however many frames are recorded.
#[test]
fn recording_many_frames_and_results_leaves_every_ring_within_its_bound() {
    let mut recorder = recorder_with(1, u64::MAX / 2);
    for frame in 0..1_000_u32 {
        let t0 = 10_000 * (u64::from(frame) + 1);
        let marks = frame_marks(t0, 100);
        recorder.drawn(&marks, Some(frame), &counters(), 1);
        recorder.gpu(marks.t5, Some(1_000));
        if frame % 3 != 0 {
            recorder.presentation_resolved(frame, t0 * 1_000);
        }
        assert!(recorder.pending_len <= PENDING_PRESENTATIONS);
    }
    assert_eq!(recorder.totals.frames, 1_000);
}

mod allocation {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    use super::{counters, frame_marks, recorder_with};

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

    /// No allocation per frame: after the warm-up the recorder takes frames, GPU results and presentation feedback (resolved and
    /// expired) in fixed storage.
    #[test]
    fn recording_many_frames_and_results_allocates_nothing_after_warm_up() {
        let mut recorder = recorder_with(0, u64::MAX);
        // Warm-up: the first frame, GPU result and presentation (the lock, the windows and the first window's storage exist).
        recorder.drawn(&frame_marks(1_000, 1_000), Some(0), &counters(), 1);
        recorder.gpu(frame_marks(1_000, 1_000).t5, Some(10));
        recorder.presentation_resolved(0, 5_000);
        let before = ALLOCATIONS.with(Cell::get);
        for frame in 1..10_000_u32 {
            let t0 = 100_000 + u64::from(frame) * 20_000;
            let marks = frame_marks(t0, 1_000 + u64::from(frame) % 7);
            recorder.drawn(&marks, Some(frame), &counters(), 1);
            recorder.gpu(marks.t5, Some(100 + u64::from(frame) % 13));
            // Most resolve; every seventh never does and expires through the bounded rules.
            if frame % 7 != 0 {
                recorder.presentation_resolved(frame, 5_000 + u64::from(frame) * 16_667);
            }
            recorder.fence_seen(frame, marks.t5);
            recorder.expire_due(marks.t5 + 2_000_000_000);
            if frame % 100 == 0 {
                recorder.not_drawn(t0);
            }
        }
        let after = ALLOCATIONS.with(Cell::get);
        assert_eq!(after - before, 0, "recording 10,000 frames allocated");
        assert_eq!(recorder.totals.frames, 10_000);
        assert!(recorder.totals.presentation_expired > 0);
    }
}
