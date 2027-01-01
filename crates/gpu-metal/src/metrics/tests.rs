mod recorder;

use super::{
    BUCKETS, EndError, FrameMarks, FrameStats, Histogram, MetricsWindow, Percentile, RANGE_END_NS,
    RequestError, Windows, bounds, bucket_of, now_ns, seconds_to_ns,
};

#[repr(C)]
struct Timebase {
    numer: u32,
    denom: u32,
}
unsafe extern "C" {
    fn mach_absolute_time() -> u64;
    fn mach_timebase_info(info: *mut Timebase) -> i32;
}

fn value(histogram: &Histogram, permille: u32) -> u64 {
    match histogram.percentile(permille) {
        Percentile::Value { upper_bound_ns, .. } => upper_bound_ns,
        other => panic!("expected a value, got {other:?}"),
    }
}

#[test]
fn the_buckets_tile_zero_to_two_hundred_milliseconds_with_the_stated_widths() {
    assert_eq!(BUCKETS, 512);
    assert_eq!(RANGE_END_NS, 200_000_000);
    assert_eq!(bounds(0), (0, 25_000));
    assert_eq!(bounds(319), (7_975_000, 8_000_000));
    assert_eq!(bounds(320), (8_000_000, 8_250_000));
    assert_eq!(bounds(447), (39_750_000, 40_000_000));
    assert_eq!(bounds(448), (40_000_000, 42_500_000));
    assert_eq!(bounds(511), (197_500_000, 200_000_000));
    for index in 1..BUCKETS {
        assert_eq!(
            bounds(index).0,
            bounds(index - 1).1,
            "bucket {index} follows"
        );
    }
    // Every boundary value belongs to the bucket it opens; the last nanosecond below 200 ms is in the last bucket.
    for ns in [
        0,
        24_999,
        25_000,
        7_999_999,
        8_000_000,
        39_999_999,
        40_000_000,
        199_999_999,
    ] {
        let index = bucket_of(ns).expect("in range");
        let (lower, upper) = bounds(index);
        assert!(
            lower <= ns && ns < upper,
            "{ns} in bucket {index} [{lower}, {upper})"
        );
    }
    assert_eq!(bucket_of(200_000_000), None);
}

#[test]
fn a_sample_in_the_overflow_is_counted_and_the_maximum_is_exact() {
    let mut histogram = Histogram::new();
    histogram.record(1_000_000);
    histogram.record(200_000_000);
    histogram.record(731_000_123);
    assert_eq!((histogram.count(), histogram.overflow()), (3, 2));
    assert_eq!(
        histogram.max_ns(),
        Some(731_000_123),
        "the exact maximum, not a bucket's bound"
    );
}

#[test]
fn nearest_rank_percentiles_are_never_below_the_true_value_and_within_one_bucket() {
    // 100 samples of 1 ms, 2 ms, ..., 100 ms. The true nearest-rank p95 is the 95th sample, 95 ms.
    let mut histogram = Histogram::new();
    for step in 1..=100_u64 {
        histogram.record(step * 1_000_000);
    }
    for (permille, true_ns) in [
        (500, 50_000_000_u64),
        (950, 95_000_000),
        (990, 99_000_000),
        (1000, 100_000_000),
    ] {
        let Percentile::Value {
            upper_bound_ns,
            error_ns,
        } = histogram.percentile(permille)
        else {
            panic!("p{permille}");
        };
        assert!(
            upper_bound_ns >= true_ns,
            "p{permille}: {upper_bound_ns} is not below {true_ns}"
        );
        assert!(
            upper_bound_ns - true_ns <= error_ns,
            "p{permille}: within one bucket ({error_ns})"
        );
    }
}

#[test]
fn samples_straddling_a_boundary_are_ranked_in_their_own_buckets() {
    let mut histogram = Histogram::new();
    // 90 samples just below 8 ms (last fine bucket) and 10 just above (first medium bucket).
    for _ in 0..90 {
        histogram.record(7_999_999);
    }
    for _ in 0..10 {
        histogram.record(8_000_000);
    }
    assert_eq!(
        value(&histogram, 900),
        8_000_000,
        "the 90th sample is the last in the fine bucket"
    );
    assert_eq!(
        value(&histogram, 910),
        8_250_000,
        "the 91st is the first in the medium bucket"
    );
}

#[test]
fn all_samples_in_one_bucket_give_that_buckets_bound_for_every_percentile() {
    let mut histogram = Histogram::new();
    for _ in 0..1000 {
        histogram.record(3_010_000);
    }
    for permille in [1, 500, 950, 990, 1000] {
        assert_eq!(value(&histogram, permille), 3_025_000, "p{permille}");
    }
}

#[test]
fn a_percentile_in_the_overflow_is_out_of_range_with_the_exact_maximum_never_200_ms() {
    let mut histogram = Histogram::new();
    for _ in 0..90 {
        histogram.record(1_000_000);
    }
    for _ in 0..10 {
        histogram.record(450_000_000);
    }
    assert_eq!(value(&histogram, 900), 1_025_000);
    assert_eq!(
        histogram.percentile(950),
        Percentile::OutOfRange {
            at_most_ns: 450_000_000
        },
        "p95 falls in the overflow"
    );
}

#[test]
fn an_empty_histogram_has_no_value_never_zero() {
    let histogram = Histogram::new();
    assert_eq!(histogram.percentile(950), Percentile::NoValue);
    assert_eq!((histogram.count(), histogram.max_ns()), (0, None));
    let mut zero = Histogram::new();
    zero.record(0);
    assert_eq!(
        value(&zero, 950),
        25_000,
        "a zero sample is a sample, reported at its bucket's bound"
    );
}

#[test]
fn a_saturated_counter_is_flagged_and_reset_empties_everything() {
    let mut histogram = Histogram::new();
    histogram.preload(1_000_000, u64::MAX);
    assert!(!histogram.saturated());
    histogram.record(1_000_000);
    assert!(histogram.saturated(), "the saturating add is flagged");
    assert_eq!(histogram.count(), u64::MAX);
    histogram.reset();
    assert_eq!(
        (histogram.count(), histogram.saturated(), histogram.max_ns()),
        (0, false, None)
    );
}

#[test]
fn a_total_that_overflows_while_every_bucket_is_below_the_maximum_is_flagged() {
    // Two buckets each at u64::MAX / 2 + 1: neither saturated on its own, their sum does.
    let mut histogram = Histogram::new();
    histogram.preload(1_000, u64::MAX / 2 + 1);
    histogram.preload(500_000, u64::MAX / 2 + 1);
    assert_eq!(histogram.count(), u64::MAX, "the total saturates");
    assert!(
        histogram.saturated(),
        "and says so, though no single bucket did"
    );
}

#[test]
fn every_frame_counter_that_can_saturate_is_covered_by_the_flag() {
    let counters: [fn(&mut FrameStats); 8] = [
        |stats| stats.invalid_gpu = u64::MAX,
        |stats| stats.not_presented = u64::MAX,
        |stats| stats.excluded_intervals = u64::MAX,
        |stats| stats.outstanding = u64::MAX,
        |stats| stats.skipped = u64::MAX,
        |stats| stats.invalid_marks = u64::MAX,
        |stats| stats.presented = u64::MAX,
        |stats| stats.frames = u64::MAX,
    ];
    assert!(!FrameStats::default().saturated());
    for (index, saturate) in counters.iter().enumerate() {
        let mut stats = FrameStats::default();
        saturate(&mut stats);
        assert!(stats.saturated(), "counter {index} is not covered");
    }
}

#[test]
fn the_total_is_the_p95_of_per_frame_sums_not_the_sum_of_component_p95s() {
    // Anti-correlated components: a large build pairs with a small encode and the reverse. Every frame's total is 10 ms.
    let mut stats = FrameStats::default();
    for frame in 0..100_u64 {
        let (build, encode) = if frame % 2 == 0 {
            (9_000_000, 1_000_000)
        } else {
            (1_000_000, 9_000_000)
        };
        let t0 = 1_000;
        let marks = FrameMarks {
            t0,
            t1: t0,
            t2: t0 + build,
            t3: t0 + build + encode / 2,
            t4: t0 + build + encode / 2,
            t5: t0 + build + encode,
        };
        stats.record_intervals(marks.intervals().expect("valid"));
    }
    let total = value(&stats.cpu_total, 950);
    let sum_of_parts = value(&stats.build, 950) + value(&stats.encode, 950);
    assert_eq!(
        total, 10_250_000,
        "every frame's total is 10 ms, at its bucket's upper bound"
    );
    assert!(
        total < sum_of_parts,
        "the total's p95 {total} is below the sum of the components' p95s {sum_of_parts}"
    );
    // Negative control: the wrong computation (sum of component p95s) is the larger value, 18.5 ms.
    assert_eq!(sum_of_parts, 18_500_000, "9.25 ms + 9.25 ms");
}

#[test]
fn an_inverted_or_zero_start_gpu_pair_is_counted_invalid_not_sampled() {
    let mut stats = FrameStats::default();
    stats.record_gpu(100, 5_100);
    stats.record_gpu(5_000, 4_000);
    stats.record_gpu(0, 4_000);
    assert_eq!((stats.gpu.count(), stats.invalid_gpu), (1, 2));
    assert_eq!(stats.gpu.max_ns(), Some(5_000));
}

#[test]
#[expect(
    clippy::cast_precision_loss,
    reason = "a mach tick count in a test is far below 2^52, where u64 to f64 is exact"
)]
fn the_clock_is_monotonic_and_a_seconds_value_converts_to_the_same_base() {
    let a = now_ns();
    let b = now_ns();
    assert!(a > 0 && b >= a);
    assert_eq!(seconds_to_ns(1.5), 1_500_000_000);
    assert_eq!(seconds_to_ns(0.0), 0);
    assert_eq!(seconds_to_ns(f64::NAN), 0);
    assert_eq!(seconds_to_ns(-3.0), 0);
    // `mach_absolute_time` scaled by the host time base is `CLOCK_UPTIME_RAW`: a mach time taken between two `now_ns` reads, in
    // seconds, lies between them.
    let mut timebase = Timebase { numer: 0, denom: 0 };
    // SAFETY: `timebase` is a valid writable struct for the call.
    assert_eq!(unsafe { mach_timebase_info(&raw mut timebase) }, 0);
    let before = now_ns();
    // SAFETY: no preconditions.
    let ticks = unsafe { mach_absolute_time() };
    let after = now_ns();
    let seconds = (ticks as f64 * f64::from(timebase.numer) / f64::from(timebase.denom)) / 1.0e9;
    let ns = seconds_to_ns(seconds);
    let slack = 1_000; // a mach tick rounds; allow a microsecond
    assert!(
        ns + slack >= before && ns <= after + slack,
        "{before} <= {ns} <= {after}"
    );
}

// --- windows ---

fn window(id: u32, start: u64, end: Option<u64>) -> MetricsWindow {
    MetricsWindow { id, start, end }
}

#[test]
fn a_sample_enters_the_window_only_by_its_own_timestamp() {
    let mut windows: Windows<u64> = Windows::new();
    windows
        .request(window(1, 1_000, Some(2_000)))
        .expect("a first request");
    windows.boundary(500);
    assert!(!windows.current().expect("adopted").late_adopted);
    for ns in [999, 2_000, 5_000] {
        assert!(windows.admit(ns).is_none(), "{ns} is outside");
    }
    for ns in [1_000, 1_500, 1_999] {
        assert!(windows.admit(ns).is_some(), "{ns} is inside");
    }
    assert_eq!(windows.current().expect("adopted").outside, 3);
}

#[test]
fn samples_between_the_two_adoptions_but_before_start_are_in_neither_owner() {
    // Owner A adopts at 100, owner B at 400; start is 500. A sample at 300 (between the adoptions, before start) is outside both:
    // admission is by timestamp, not by who had adopted. Negative control: adoption-time admission would take it into A.
    let mut a: Windows<u64> = Windows::new();
    let mut b: Windows<u64> = Windows::new();
    let common = window(1, 500, Some(900));
    a.request(common).unwrap();
    b.request(common).unwrap();
    a.boundary(100);
    b.boundary(400);
    assert!(a.admit(300).is_none() && b.admit(300).is_none());
    assert!(a.admit(500).is_some() && b.admit(500).is_some());
    assert!(a.admit(899).is_some() && b.admit(899).is_some());
    assert!(a.admit(900).is_none() && b.admit(900).is_none());
    assert_eq!(
        (
            a.current().unwrap().adopted_at,
            b.current().unwrap().adopted_at
        ),
        (Some(100), Some(400))
    );
}

#[test]
fn adopting_after_start_marks_the_window_late_adopted() {
    let mut windows: Windows<u64> = Windows::new();
    windows.request(window(1, 1_000, Some(3_000))).unwrap();
    windows.boundary(1_001);
    let tracked = windows.current().expect("adopted late");
    assert!(tracked.late_adopted);
    assert_eq!(tracked.adopted_at, Some(1_001));
    // Adopting exactly at start is not late.
    let mut on_time: Windows<u64> = Windows::new();
    on_time.request(window(1, 1_000, Some(3_000))).unwrap();
    on_time.boundary(1_000);
    assert!(!on_time.current().unwrap().late_adopted);
}

#[test]
fn an_end_set_after_work_past_it_was_admitted_flags_the_overrun() {
    let mut windows: Windows<u64> = Windows::new();
    windows.request(window(1, 100, None)).unwrap();
    windows.boundary(50);
    assert!(windows.admit(150).is_some());
    assert!(windows.admit(260).is_some());
    windows.end(1, 200).expect("set the end once");
    let tracked = windows.current().unwrap();
    assert_eq!(tracked.last_admitted_ns, 260);
    assert!(
        tracked.end_overrun,
        "260 ns was admitted before the end of 200 ns was known"
    );
    // An end that no admitted sample passed is not flagged.
    let mut clean: Windows<u64> = Windows::new();
    clean.request(window(1, 100, None)).unwrap();
    clean.boundary(50);
    assert!(clean.admit(150).is_some());
    clean.end(1, 200).expect("set the end once");
    assert!(!clean.current().unwrap().end_overrun);
    assert_eq!(clean.current().unwrap().last_admitted_ns, 150);
}

#[test]
fn an_open_window_takes_everything_from_start_until_its_end_is_set() {
    let mut windows: Windows<u64> = Windows::new();
    windows.request(window(7, 100, None)).unwrap();
    windows.boundary(50);
    assert!(windows.admit(99).is_none());
    assert!(windows.admit(10_000_000).is_some(), "open end");
    windows.end(7, 200).expect("set the end once");
    assert!(windows.admit(200).is_none() && windows.admit(199).is_some());
    assert_eq!(windows.end(7, 300), Err(EndError::AlreadyEnded));
    assert_eq!(windows.end(8, 300), Err(EndError::UnknownWindow));
}

#[test]
fn an_overlapping_request_is_refused_and_changes_nothing_and_ids_are_never_reused() {
    let mut windows: Windows<u64> = Windows::new();
    windows.request(window(1, 1_000, Some(2_000))).unwrap();
    windows.boundary(0);
    // Starts before the current window's end: refused.
    assert_eq!(
        windows.request(window(2, 1_999, Some(3_000))),
        Err(RequestError::Overlaps)
    );
    // A refused request neither took the id nor replaced anything.
    assert_eq!(windows.current().unwrap().window.id, 1);
    windows
        .request(window(2, 2_000, Some(3_000)))
        .expect("starts at the previous end: not overlapping");
    assert_eq!(
        windows.request(window(2, 5_000, Some(6_000))),
        Err(RequestError::IdNotNew),
        "an id is never reused"
    );
    assert_eq!(
        windows.request(window(1, 5_000, Some(6_000))),
        Err(RequestError::IdNotNew)
    );
    // A window with no end yet blocks any later request.
    let mut open: Windows<u64> = Windows::new();
    open.request(window(1, 100, None)).unwrap();
    open.boundary(0);
    assert_eq!(
        open.request(window(2, 10_000, Some(20_000))),
        Err(RequestError::Overlaps)
    );
    // An empty window is refused.
    assert_eq!(
        Windows::<u64>::new().request(window(1, 5, Some(5))),
        Err(RequestError::EmptyWindow)
    );
}

#[test]
fn the_id_counter_running_out_refuses_further_requests() {
    let mut windows: Windows<u64> = Windows::new();
    windows.request(window(u32::MAX, 10, Some(20))).unwrap();
    windows.boundary(0);
    assert_eq!(
        windows.request(window(u32::MAX, 30, Some(40))),
        Err(RequestError::IdNotNew)
    );
}

#[test]
fn a_late_result_is_attributed_to_its_own_window_and_an_older_one_is_dropped_late() {
    let mut windows: Windows<u64> = Windows::new();
    windows.request(window(1, 1_000, Some(2_000))).unwrap();
    windows.boundary(0);
    windows.request(window(2, 2_000, Some(3_000))).unwrap();
    windows.boundary(2_500); // window 1 ended; window 2 adopted
    assert_eq!(windows.current().unwrap().window.id, 2);
    assert_eq!(windows.last_ended().unwrap().window.id, 1);
    // A result stamped inside window 1 that arrives now belongs to window 1, not to the current window.
    let late = windows.admit(1_500).expect("window 1 is still kept");
    assert_eq!(late.window.id, 1);
    // A third window retires window 1: a result stamped inside it is now older than anything kept.
    windows.request(window(3, 4_000, Some(5_000))).unwrap();
    windows.boundary(3_500);
    assert_eq!(windows.last_ended().unwrap().window.id, 2);
    assert!(
        windows.admit(1_500).is_none(),
        "older than the last ended window"
    );
    assert_eq!(windows.dropped_late(), 1);
    assert_eq!(windows.current().unwrap().dropped_late, 1);
}

#[test]
fn a_second_request_while_one_is_unadopted_is_refused_and_the_first_is_kept() {
    let mut windows: Windows<u64> = Windows::new();
    windows.request(window(1, 100, Some(200))).unwrap();
    // A disjoint later request, before any boundary: refused, nothing changes, the id is not consumed.
    assert_eq!(
        windows.request(window(2, 200, Some(300))),
        Err(RequestError::Pending)
    );
    assert!(windows.has_pending());
    windows.boundary(50);
    assert_eq!(
        windows.current().unwrap().window.id,
        1,
        "the first request was adopted"
    );
    // Identity state is unchanged: id 2 is still new, and is accepted once nothing is waiting and the window is clear.
    windows
        .request(window(2, 200, Some(300)))
        .expect("accepted after the adoption");
    windows.boundary(250);
    assert_eq!(windows.current().unwrap().window.id, 2);
    assert_eq!(windows.last_ended().unwrap().window.id, 1);
}

#[test]
fn a_range_of_timestamps_is_admitted_exactly_in_bounded_work() {
    // 5,000 timestamps 0 .. 4,999: the measured window holds exactly the 100 of 4,500 .. 4,599, wherever the prefix lies.
    let mut windows: Windows<u64> = Windows::new();
    windows.request(window(1, 4_500, Some(4_600))).unwrap();
    windows.boundary(0);
    let admitted = windows.admit_range(0, 1, 5_000);
    assert_eq!((admitted.current, admitted.last_ended), (100, 0));
    let tracked = windows.current().unwrap();
    assert_eq!(tracked.outside, 4_900);
    assert_eq!(tracked.last_admitted_ns, 4_599);
    // Whatever the count, the work does not grow: a count of u64::MAX returns at once, exactly (the same 100 lie in the window).
    let huge = windows.admit_range(0, 1, u64::MAX);
    assert_eq!(huge.current, 100);
}

#[test]
fn a_range_agrees_with_admitting_every_timestamp_one_by_one() {
    // Two retained windows and an older one dropped: the arithmetic equals the loop over `admit`, for many ranges.
    let build = || {
        let mut windows: Windows<u64> = Windows::new();
        windows.request(window(1, 100, Some(200))).unwrap();
        windows.boundary(0);
        windows.request(window(2, 300, Some(400))).unwrap();
        windows.boundary(250);
        windows
    };
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        seed >> 33
    };
    for _ in 0..300 {
        let (first, step, count) = (next() % 450, 1 + next() % 40, next() % 60);
        let mut counted = build();
        let admitted = counted.admit_range(first, step, count);
        let mut one_by_one = build();
        let (mut current, mut last) = (0_u64, 0_u64);
        for k in 0..count {
            let ns = first + k * step;
            if let Some(tracked) = one_by_one.admit(ns) {
                if tracked.window.id == 2 {
                    current += 1;
                } else {
                    last += 1;
                }
            }
        }
        assert_eq!(
            (admitted.current, admitted.last_ended),
            (current, last),
            "{first} {step} {count}"
        );
        assert_eq!(
            counted.dropped_late(),
            one_by_one.dropped_late(),
            "{first} {step} {count}"
        );
        assert_eq!(
            counted.current().unwrap().outside,
            one_by_one.current().unwrap().outside,
            "{first} {step} {count}"
        );
        assert_eq!(
            counted.current().unwrap().dropped_late,
            one_by_one.current().unwrap().dropped_late,
            "{first} {step} {count}"
        );
    }
}

#[test]
fn a_sample_with_no_current_window_is_outside_not_lost() {
    let mut windows: Windows<u64> = Windows::new();
    assert!(windows.admit(5).is_none());
    assert_eq!(windows.outside_without_window(), 1);
}
