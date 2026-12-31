//! The text of the run's one `metrics` record (milestone 5, issue 10b-1; `docs/scene-design.md` §11.3).
//!
//! One `debug` record in category `metrics`, written when the presenter's end is observed. It carries the whole run's totals
//! and, when the script marked a window, the measured window beside them. Every duration is in microseconds, every time in
//! `CLOCK_UPTIME_RAW` nanoseconds. A percentile is the **upper bound** of its histogram bucket, so it is never below the true value and
//! above it by less than the bucket width, which is printed in parentheses (`p95=1350us(+25us)`); a percentile in the overflow
//! (200 ms or more) prints as out of range with the exact maximum, and a window with no samples prints `none`, never zero.
//!
//! **One formatter for both backends** (milestone 5.5, issue 6): the Metal and the Vulkan presenters have each their own statistics
//! types, so [`summary`] reads an app-local plain view of the figures ([`StatsView`], [`ReadingView`], [`UploadFigures`]), which each
//! backend fills from its own types. The text is the same on both; Vulkan adds the notes that say a source is unavailable on the
//! device (`gpu: unavailable (...)`, `presentation: unavailable (...)`), never a zero in their place.

use std::fmt::Write as _;

use ck_resources::LoaderStats;
use ck_window::{LoopReading, LoopWindowStats};

use crate::metrics::HubReport;

/// A percentile as the record prints it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Pct {
    /// No samples.
    #[default]
    None,
    /// The bucket's upper bound and its width.
    Value { upper_bound_ns: u64, error_ns: u64 },
    /// In the overflow, with the exact maximum.
    OutOfRange { at_most_ns: u64 },
}

/// One histogram as the record prints it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct HistView {
    pub(crate) count: u64,
    pub(crate) p50: Pct,
    pub(crate) p95: Pct,
    pub(crate) p99: Pct,
    pub(crate) max_ns: Option<u64>,
    pub(crate) overflow: u64,
    pub(crate) saturated: bool,
}

/// One set of presenter figures (the whole run, or the measured window).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct StatsView {
    pub(crate) frames: u64,
    pub(crate) skipped: u64,
    pub(crate) invalid_marks: u64,
    pub(crate) invalid_gpu: u64,
    pub(crate) presented: u64,
    pub(crate) not_presented: u64,
    /// Presentation intervals that crossed a window's edge (the Metal presenter; the Vulkan one admits an interval by its later
    /// frame's hand-off and has none to exclude: 0).
    pub(crate) excluded_intervals: u64,
    /// Presents whose timing never resolved (the Vulkan presenter's bounded protocol); `None` on Metal.
    pub(crate) presentation_expired: Option<u64>,
    pub(crate) outstanding: u64,
    pub(crate) draw_calls_max: u64,
    pub(crate) draw_calls_sum: u64,
    pub(crate) instances_max: u64,
    pub(crate) instances_sum: u64,
    pub(crate) texture_binds: u64,
    pub(crate) checker_instances: u64,
    /// `cpu_total, build, encode, ledger, acquire, gpu, presentation_interval`, in this order.
    pub(crate) histograms: [HistView; 7],
    pub(crate) saturated: bool,
}

/// A copy of the presenter's measured window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the window's independent flags, each printed on its own"
)]
pub(crate) struct ReadingView {
    pub(crate) adopted_at: Option<u64>,
    pub(crate) late_adopted: bool,
    pub(crate) end_overrun: bool,
    pub(crate) outside: u64,
    pub(crate) dropped_late: u64,
    pub(crate) stats: StatsView,
    pub(crate) complete: bool,
    pub(crate) outstanding: u64,
    /// Metal's bound on committed frames with an unconsumed presentation was exceeded.
    pub(crate) evidence_lost: bool,
    /// Metal's window still owes its closing interval.
    pub(crate) closing_pending: bool,
}

/// The upload pipeline's presenter-side figures.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct UploadFigures {
    pub(crate) uploads_submitted: u64,
    pub(crate) uploads_completed: u64,
    pub(crate) textures_created: u64,
    pub(crate) textures_ready: u64,
    pub(crate) first_ready_ns: u64,
    pub(crate) last_ready_ns: u64,
    pub(crate) upload_texture_bytes_peak: u64,
    pub(crate) upload_staging_bytes_peak: u64,
}

/// What a presenter gives the record: its figures for the whole run and for the measured window, and which sources are
/// unavailable on the device.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PresenterFigures {
    pub(crate) totals: StatsView,
    pub(crate) uploads: UploadFigures,
    pub(crate) timing_lost: u64,
    pub(crate) window: Option<ReadingView>,
    /// Why GPU time is unavailable on this device, if it is (Vulkan).
    pub(crate) gpu_unavailable: Option<String>,
    /// Why presentation intervals are unavailable on this device, if they are (Vulkan).
    pub(crate) presentation_unavailable: Option<String>,
}

/// What the record is made of, as plain values: what [`format`] prints, whichever backend's presenter the figures came from.
pub(crate) struct Report {
    /// The presenter's figures.
    pub(crate) presenter: PresenterFigures,
    /// The resource service's loader counters at the same moment.
    pub(crate) loaders: LoaderStats,
    /// The window loop's totals over the run.
    pub(crate) loop_totals: LoopWindowStats,
    /// What the mark and the end left in the hub.
    pub(crate) hub: HubReport,
    /// The window loop's reading of the same window.
    pub(crate) loop_window: Option<LoopReading>,
}

fn micros(ns: u64) -> u64 {
    ns / 1_000
}

fn percentile(value: Pct) -> String {
    match value {
        Pct::None => "none".to_owned(),
        Pct::Value {
            upper_bound_ns,
            error_ns,
        } => format!("{}us(+{}us)", micros(upper_bound_ns), micros(error_ns)),
        Pct::OutOfRange { at_most_ns } => {
            format!("out-of-range(max {}us)", micros(at_most_ns))
        }
    }
}

/// `name[n=.. p50=.. p95=.. p99=.. max=..]`, with the overflow count and a saturation flag when they matter.
fn histogram(name: &str, histogram: &HistView) -> String {
    let max = histogram
        .max_ns
        .map_or_else(|| "none".to_owned(), |ns| format!("{}us", micros(ns)));
    let mut text = format!(
        "{name}[n={} p50={} p95={} p99={} max={max}",
        histogram.count,
        percentile(histogram.p50),
        percentile(histogram.p95),
        percentile(histogram.p99),
    );
    if histogram.overflow != 0 {
        let _ = write!(text, " overflow={}", histogram.overflow);
    }
    if histogram.saturated {
        text.push_str(" saturated");
    }
    text.push(']');
    text
}

/// One set of presenter figures under `label`.
fn frames(label: &str, stats: &StatsView) -> String {
    let mut text = format!(
        "{label}: frames={} skipped={} invalid_marks={} invalid_gpu={} presented={} not_presented={} excluded_intervals={} outstanding={} draw_calls_max={} draw_calls_sum={} instances_max={} instances_sum={} texture_binds={} checker_instances={}",
        stats.frames,
        stats.skipped,
        stats.invalid_marks,
        stats.invalid_gpu,
        stats.presented,
        stats.not_presented,
        stats.excluded_intervals,
        stats.outstanding,
        stats.draw_calls_max,
        stats.draw_calls_sum,
        stats.instances_max,
        stats.instances_sum,
        stats.texture_binds,
        stats.checker_instances,
    );
    if let Some(expired) = stats.presentation_expired {
        let _ = write!(text, " presentation_expired={expired}");
    }
    for (name, part) in [
        "cpu_total",
        "build",
        "encode",
        "ledger",
        "acquire",
        "gpu",
        "presentation_interval",
    ]
    .into_iter()
    .zip(&stats.histograms)
    {
        text.push(' ');
        text.push_str(&histogram(name, part));
    }
    if stats.saturated {
        text.push_str(" counters_saturated");
    }
    text
}

fn time(ns: Option<u64>) -> String {
    ns.map_or_else(|| "none".to_owned(), |ns| ns.to_string())
}

/// `count` per second over `span_ns` in units of `per`, three decimals, from integers.
fn rate_per(count: u64, per: u64, span_ns: u64) -> String {
    if span_ns == 0 {
        return "none".to_owned();
    }
    let milli = u128::from(count) * 1_000_000_000_000 / (u128::from(span_ns) * u128::from(per));
    format!("{}.{:03}", milli / 1_000, milli % 1_000)
}

/// The upload pipeline, each figure from its own event source and labelled for what it counts:
/// - `files_decoded` / `decoded_bytes` / `queue_depth_peak`: the resource service's loaders (file sources only; an image made from
///   memory decodes no file);
/// - `batches_submitted` / `batches_completed` / `textures_created`: the presenter's upload store (`textures_created` counts native
///   textures, a CPU-source image or a repeated revision included, so it is **not** a file count);
/// - `textures_ready` and the ready times: the render thread's adoptions, the moment a revision became shown to the frames;
/// - the span runs from the script's first accepted `texture.load` to the latest ready, and the rates divide the file, byte and
///   batch counts by it.
fn uploads(scene: &UploadFigures, loaders: &LoaderStats, first_load_ns: u64) -> String {
    let mut text = format!(
        "uploads: files_decoded={} decoded_bytes={} queue_depth_peak={} batches_submitted={} batches_completed={} textures_created(native)={} textures_ready={} texture_peak={}B staging_peak={}B",
        loaders.files_decoded,
        loaders.decoded_bytes,
        loaders.queue_depth_peak,
        scene.uploads_submitted,
        scene.uploads_completed,
        scene.textures_created,
        scene.textures_ready,
        scene.upload_texture_bytes_peak,
        scene.upload_staging_bytes_peak,
    );
    if loaders.files_decoded == u64::MAX || loaders.decoded_bytes == u64::MAX {
        text.push_str(" counters_saturated");
    }
    let span = (first_load_ns != 0 && scene.last_ready_ns >= first_load_ns)
        .then(|| scene.last_ready_ns - first_load_ns);
    match span {
        Some(span) => {
            let _ = write!(
                text,
                " first_load={first_load_ns} first_ready={} last_ready={} time_to_last_ready={}us files_per_s={} decoded_mib_per_s={} uploads_per_s={}",
                scene.first_ready_ns,
                scene.last_ready_ns,
                micros(span),
                rate_per(loaders.files_decoded, 1, span),
                rate_per(loaders.decoded_bytes, 1 << 20, span),
                rate_per(scene.uploads_completed, 1, span),
            );
        }
        None => text.push_str(
            " time_to_last_ready=none files_per_s=none decoded_mib_per_s=none uploads_per_s=none",
        ),
    }
    text
}

fn updates(stats: &LoopWindowStats) -> String {
    format!(
        "updates delivered={} missed={}{}",
        stats.delivered,
        stats.missed,
        if stats.saturated() {
            " counters_saturated"
        } else {
            ""
        }
    )
}

/// The record's text, from the plain figures.
pub(crate) fn format(figures: &Report) -> String {
    let presenter = &figures.presenter;
    let mut text = frames("run", &presenter.totals);
    let _ = write!(
        text,
        "; run {}; timing_lost={}; {}",
        updates(&figures.loop_totals),
        presenter.timing_lost,
        uploads(
            &presenter.uploads,
            &figures.loaders,
            figures.hub.first_load_ns
        ),
    );
    // A source the device does not offer is said, never printed as a zero.
    if let Some(reason) = &presenter.gpu_unavailable {
        let _ = write!(text, "; gpu: unavailable ({reason})");
    }
    if let Some(reason) = &presenter.presentation_unavailable {
        let _ = write!(text, "; presentation: unavailable ({reason})");
    }
    match &figures.hub.window {
        None => text.push_str("; window: none (no metrics_mark)"),
        Some(window) => {
            let _ = write!(
                text,
                "; window id={} start={} end={} duration={}us marks_after_the_first={}",
                window.id,
                window.start,
                time(window.end),
                window.end.map_or_else(
                    || "none".to_owned(),
                    |end| format!("{}", micros(end.saturating_sub(window.start)))
                ),
                figures.hub.later_marks,
            );
            if let Some(refused) = &figures.hub.loop_refused {
                let _ = write!(text, " loop_refused={refused}");
            }
            if let Some(refused) = &figures.hub.presenter_refused {
                let _ = write!(text, " presenter_refused={refused}");
            }
            match &presenter.window {
                None => text.push_str("; presenter window: not received"),
                Some(reading) => {
                    let _ = write!(
                        text,
                        "; presenter window adopted={} late_adopted={} end_overrun={} outside={} dropped_late={} complete={} outstanding={}; {}",
                        time(reading.adopted_at),
                        reading.late_adopted,
                        reading.end_overrun,
                        reading.outside,
                        reading.dropped_late,
                        reading.complete,
                        reading.outstanding,
                        frames("window", &reading.stats),
                    );
                    if reading.evidence_lost {
                        text.push_str(" evidence_lost");
                    }
                    if reading.closing_pending {
                        text.push_str(" closing_pending");
                    }
                }
            }
            match &figures.loop_window {
                None if figures.hub.loop_attached => {
                    text.push_str("; loop window: not adopted");
                }
                None => text.push_str("; loop window: no update source"),
                Some(reading) => {
                    let _ = write!(
                        text,
                        "; loop window adopted={} late_adopted={} end_overrun={} outside={} dropped_late={} complete={} window {}",
                        time(reading.window.adopted_at),
                        reading.window.late_adopted,
                        reading.window.end_overrun,
                        reading.window.outside,
                        reading.window.dropped_late,
                        reading.complete,
                        updates(&reading.window.stats),
                    );
                }
            }
        }
    }
    text
}

/// What the record is made of for a native-metal run: the Metal presenter's own types. (The entry point native-metal runs have always
/// had; it reads them through [`metal_views`] into the plain figures [`format`] prints.)
#[cfg(all(feature = "metal", target_os = "macos"))]
pub(crate) struct Figures {
    /// The whole run's presenter figures.
    pub(crate) totals: ck_render_2d::FrameStats,
    /// The presenter's counters and charges at its end.
    pub(crate) scene: ck_render_2d::SceneStats,
    /// The resource service's loader counters at the same moment.
    pub(crate) loaders: LoaderStats,
    /// Timing results the native ring had no room for (never expected).
    pub(crate) timing_lost: u64,
    /// The window loop's totals over the run.
    pub(crate) loop_totals: LoopWindowStats,
    /// What the mark and the end left in the hub.
    pub(crate) hub: HubReport,
    /// The presenter's reading of the measured window, once marked.
    pub(crate) presenter_window: Option<ck_render_2d::MetricsReading>,
    /// The window loop's reading of the same window.
    pub(crate) loop_window: Option<LoopReading>,
}

/// The record's text for a native-metal run.
#[cfg(all(feature = "metal", target_os = "macos"))]
pub(crate) fn summary(figures: &Figures) -> String {
    format(&Report {
        presenter: PresenterFigures {
            totals: metal_views::stats(&figures.totals),
            uploads: metal_views::uploads(&figures.scene),
            timing_lost: figures.timing_lost,
            window: figures.presenter_window.as_ref().map(metal_views::reading),
            gpu_unavailable: None,
            presentation_unavailable: None,
        },
        loaders: figures.loaders,
        loop_totals: figures.loop_totals,
        hub: figures.hub.clone(),
        loop_window: figures.loop_window.clone(),
    })
}

/// The record's text for a `glfw-vulkan` run: the Vulkan entry point. The presenter's figures arrive as plain values, read from its
/// own types by [`vulkan_views`] (and, when it is the fake of the tests, supplied directly); the text is [`format`]'s, with the
/// notes that say a source is unavailable on the device.
pub(crate) fn vulkan_summary(
    presenter: PresenterFigures,
    loaders: LoaderStats,
    loop_totals: LoopWindowStats,
    hub: HubReport,
    loop_window: Option<LoopReading>,
) -> String {
    format(&Report {
        presenter,
        loaders,
        loop_totals,
        hub,
        loop_window,
    })
}

/// The views of the Metal presenter's types.
#[cfg(all(feature = "metal", target_os = "macos"))]
pub(crate) mod metal_views;

/// The views of the Vulkan presenter's types.
#[cfg(feature = "vulkan")]
pub(crate) mod vulkan_views;

#[cfg(test)]
mod plain_tests;

#[cfg(test)]
#[cfg(all(feature = "metal", target_os = "macos"))]
mod metal_tests;
