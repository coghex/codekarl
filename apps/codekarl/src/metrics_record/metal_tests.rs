use ck_render_2d::{
    FrameIntervals, FrameStats, Histogram, MetricsReading, MetricsWindow, SceneStats,
};

use super::*;

fn stats(frames: u64) -> FrameStats {
    let mut stats = FrameStats::default();
    for index in 0..frames {
        stats.record_intervals(FrameIntervals {
            ledger: 10_000,
            build: 100_000 + index * 1_000,
            acquire: 500_000,
            encode: 200_000,
            cpu_total: 310_000 + index * 1_000,
        });
        stats.count_frame(7, 3, 2, 1);
    }
    stats
}

fn figures() -> Figures {
    Figures {
        totals: stats(4),
        scene: SceneStats {
            textures_created: 6,
            uploads_submitted: 3,
            uploads_completed: 3,
            textures_ready: 5,
            first_ready_ns: 1_500_000_000,
            last_ready_ns: 3_000_000_000,
            ..SceneStats::default()
        },
        // Five files decoded (10 MiB), one texture made natively from memory or twice from one file: 6 native creations.
        loaders: LoaderStats {
            files_decoded: 5,
            decoded_bytes: 10 * 1_048_576,
            queue_depth_peak: 4,
            ..LoaderStats::default()
        },
        timing_lost: 0,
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
        presenter_window: None,
        loop_window: None,
    }
}

#[test]
fn a_run_without_a_mark_reports_the_totals_only() {
    let text = summary(&figures());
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
}

#[test]
fn a_run_that_never_loaded_a_texture_reports_the_rates_as_none_not_zero() {
    let mut figures = figures();
    figures.hub.first_load_ns = 0;
    figures.loaders = LoaderStats::default();
    figures.scene.textures_ready = 0;
    figures.scene.first_ready_ns = 0;
    figures.scene.last_ready_ns = 0;
    let text = summary(&figures);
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
    let mut figures = figures();
    figures.totals.gpu = Histogram::new();
    let text = summary(&figures);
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
fn a_marked_window_reports_its_common_start_end_adoptions_and_both_owners_figures() {
    let mut figures = figures();
    let window = MetricsWindow {
        id: 1,
        start: 5_250_000_000,
        end: Some(9_250_000_000),
    };
    figures.hub.window = Some(ck_window::MetricsWindow {
        id: 1,
        start: window.start,
        end: window.end,
    });
    figures.hub.later_marks = 2;
    figures.presenter_window = Some(MetricsReading {
        window: ck_render_2d::Tracked {
            window,
            adopted_at: Some(5_100_000_000),
            late_adopted: false,
            outside: 3,
            dropped_late: 0,
            last_admitted_ns: 9_200_000_000,
            end_overrun: false,
            stats: stats(2),
        },
        outstanding: 0,
        complete: true,
        timing_lost: 0,
        evidence_lost: false,
        closing_pending: false,
    });
    figures.loop_window = Some(LoopReading {
        window: ck_window::Tracked {
            window: ck_window::MetricsWindow {
                id: 1,
                start: window.start,
                end: window.end,
            },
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
    let text = summary(&figures);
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
