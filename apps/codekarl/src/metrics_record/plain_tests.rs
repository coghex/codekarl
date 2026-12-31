use super::*;

fn hist(count: u64, upper_bound_ns: u64, error_ns: u64, max_ns: u64) -> HistView {
    let value = Pct::Value {
        upper_bound_ns,
        error_ns,
    };
    HistView {
        count,
        p50: value,
        p95: value,
        p99: value,
        max_ns: Some(max_ns),
        overflow: 0,
        saturated: false,
    }
}

fn empty() -> HistView {
    HistView {
        count: 0,
        p50: Pct::None,
        p95: Pct::None,
        p99: Pct::None,
        max_ns: None,
        overflow: 0,
        saturated: false,
    }
}

/// `frames` frames of 7 instances in 3 draws, 2 table binds and 1 checker each; every encode sample is exactly 200 us.
fn stats(frames: u64) -> StatsView {
    StatsView {
        frames,
        skipped: 0,
        invalid_marks: 0,
        invalid_gpu: 0,
        presented: 0,
        not_presented: 0,
        excluded_intervals: 0,
        presentation_expired: None,
        outstanding: 0,
        draw_calls_max: 3,
        draw_calls_sum: 3 * frames,
        instances_max: 7,
        instances_sum: 7 * frames,
        texture_binds: 2 * frames,
        checker_instances: frames,
        histograms: [
            hist(frames, 325_000, 25_000, 313_000),
            hist(frames, 125_000, 25_000, 103_000),
            hist(frames, 225_000, 25_000, 200_000),
            hist(frames, 25_000, 25_000, 10_000),
            hist(frames, 525_000, 25_000, 500_000),
            empty(),
            empty(),
        ],
        saturated: false,
    }
}

fn figures() -> Report {
    Report {
        presenter: PresenterFigures {
            totals: stats(4),
            uploads: UploadFigures {
                textures_created: 6,
                uploads_submitted: 3,
                uploads_completed: 3,
                textures_ready: 5,
                first_ready_ns: 1_500_000_000,
                last_ready_ns: 3_000_000_000,
                ..UploadFigures::default()
            },
            timing_lost: 0,
            window: None,
            gpu_unavailable: None,
            presentation_unavailable: None,
        },
        // Five files decoded (10 MiB), one texture made natively from memory or twice from one file: 6 native creations.
        loaders: LoaderStats {
            files_decoded: 5,
            decoded_bytes: 10 * 1_048_576,
            queue_depth_peak: 4,
            ..LoaderStats::default()
        },
        loop_totals: LoopWindowStats {
            delivered: 9,
            missed: 2,
        },
        hub: HubReport {
            window: None,
            later_marks: 0,
            first_load_ns: 1_000_000_000,
            loop_attached: true,
            loop_refused: None,
            presenter_refused: None,
        },
        loop_window: None,
    }
}

#[test]
fn a_run_without_a_mark_reports_the_totals_only() {
    let text = format(&figures());
    assert!(text.starts_with("run: frames=4 skipped=0"), "{text}");
    assert!(text.contains("draw_calls_max=3"), "{text}");
    assert!(text.contains("run updates delivered=9 missed=2"), "{text}");
    assert!(text.contains("window: none (no metrics_mark)"), "{text}");
    assert!(!text.contains("presenter window"), "{text}");
    // Five files (10 MiB) and three completed batches over the 2 s from the first load to the last ready: 2.500 files/s, 5.000
    // MiB/s, 1.500 uploads/s. The six native creations are labelled as such and are not the file count.
    assert!(
        text.contains("files_decoded=5 decoded_bytes=10485760 queue_depth_peak=4 batches_submitted=3 batches_completed=3 textures_created(native)=6 textures_ready=5"),
        "{text}"
    );
    assert!(
        text.contains(
            "time_to_last_ready=2000000us files_per_s=2.500 decoded_mib_per_s=5.000 uploads_per_s=1.500"
        ),
        "{text}"
    );
    assert_eq!(text.lines().count(), 1, "one line, one record");
    assert!(
        !text.contains("unavailable"),
        "a device with both sources says nothing: {text}"
    );
    assert!(!text.contains("presentation_expired"), "{text}");
}

#[test]
fn a_run_that_never_loaded_a_texture_reports_the_rates_as_none_not_zero() {
    let mut figures = figures();
    figures.hub.first_load_ns = 0;
    figures.loaders = LoaderStats::default();
    figures.presenter.uploads.textures_ready = 0;
    figures.presenter.uploads.first_ready_ns = 0;
    figures.presenter.uploads.last_ready_ns = 0;
    let text = format(&figures);
    assert!(
        text.contains("files_decoded=0 decoded_bytes=0 queue_depth_peak=0"),
        "{text}"
    );
    assert!(
        text.contains(
            "time_to_last_ready=none files_per_s=none decoded_mib_per_s=none uploads_per_s=none"
        ),
        "{text}"
    );
}

#[test]
fn every_histogram_prints_its_error_and_an_empty_one_prints_none() {
    let text = format(&figures());
    assert!(
        text.contains("gpu[n=0 p50=none p95=none p99=none max=none]"),
        "{text}"
    );
    // Every encode sample is exactly 200 us: the bucket's upper bound is 225 us, within its 25 us width, never below the value.
    assert!(
        text.contains("encode[n=4 p50=225us(+25us) p95=225us(+25us) p99=225us(+25us) max=200us]"),
        "{text}"
    );
    for name in [
        "cpu_total[",
        "build[",
        "encode[",
        "ledger[",
        "acquire[",
        "gpu[",
        "presentation_interval[",
    ] {
        assert!(text.contains(name), "{name} missing: {text}");
    }
}

#[test]
fn a_percentile_in_the_overflow_prints_out_of_range_with_the_exact_maximum() {
    let mut figures = figures();
    figures.presenter.totals.histograms[2] = HistView {
        count: 3,
        p50: Pct::Value {
            upper_bound_ns: 225_000,
            error_ns: 25_000,
        },
        p95: Pct::OutOfRange {
            at_most_ns: 312_000_000,
        },
        p99: Pct::OutOfRange {
            at_most_ns: 312_000_000,
        },
        max_ns: Some(312_000_000),
        overflow: 1,
        saturated: false,
    };
    let text = format(&figures);
    assert!(
        text.contains("encode[n=3 p50=225us(+25us) p95=out-of-range(max 312000us) p99=out-of-range(max 312000us) max=312000us overflow=1]"),
        "{text}"
    );
}

#[test]
fn a_source_the_device_does_not_offer_is_said_and_never_a_zero() {
    let mut figures = figures();
    figures.presenter.gpu_unavailable = Some("timestampValidBits 0".to_owned());
    figures.presenter.presentation_unavailable =
        Some("VK_GOOGLE_display_timing not advertised".to_owned());
    figures.presenter.totals.presentation_expired = Some(2);
    let text = format(&figures);
    assert!(
        text.contains("gpu: unavailable (timestampValidBits 0)"),
        "{text}"
    );
    assert!(
        text.contains("presentation: unavailable (VK_GOOGLE_display_timing not advertised)"),
        "{text}"
    );
    assert!(text.contains("presentation_expired=2"), "{text}");
    // The histograms of the unavailable sources are empty, and print none: the note is the statement, not a number.
    assert!(text.contains("gpu[n=0 p50=none"), "{text}");
    assert_eq!(text.lines().count(), 1, "still one line, one record");
}

#[test]
fn a_marked_window_reports_its_common_start_end_adoptions_and_both_owners_figures() {
    let mut figures = figures();
    let window = ck_window::MetricsWindow {
        id: 1,
        start: 5_250_000_000,
        end: Some(9_250_000_000),
    };
    figures.hub.window = Some(window);
    figures.hub.later_marks = 2;
    figures.presenter.window = Some(ReadingView {
        adopted_at: Some(5_100_000_000),
        late_adopted: false,
        end_overrun: false,
        outside: 3,
        dropped_late: 0,
        stats: stats(2),
        complete: true,
        outstanding: 0,
        evidence_lost: false,
        closing_pending: false,
    });
    figures.loop_window = Some(LoopReading {
        window: ck_window::Tracked {
            window,
            adopted_at: Some(5_050_000_000),
            late_adopted: false,
            outside: 0,
            dropped_late: 0,
            last_admitted_ns: 9_100_000_000,
            end_overrun: false,
            stats: LoopWindowStats {
                delivered: 4,
                missed: 1,
            },
        },
        complete: true,
    });
    let text = format(&figures);
    assert!(
        text.contains(
            "window id=1 start=5250000000 end=9250000000 duration=4000000us marks_after_the_first=2"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "presenter window adopted=5100000000 late_adopted=false end_overrun=false outside=3"
        ),
        "{text}"
    );
    assert!(
        text.contains("loop window adopted=5050000000 late_adopted=false end_overrun=false"),
        "{text}"
    );
    assert!(
        text.contains("window updates delivered=4 missed=1"),
        "{text}"
    );
    assert!(text.contains("window: frames=2"), "{text}");
}
