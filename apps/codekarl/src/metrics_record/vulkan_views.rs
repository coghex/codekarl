use ck_render_2d::vulkan_timing::{FrameStats, Histogram, MetricsReading, Percentile, SceneStats};

use super::{HistView, Pct, ReadingView, StatsView, UploadFigures};

fn pct(value: Percentile) -> Pct {
    match value {
        Percentile::NoValue => Pct::None,
        Percentile::Value {
            upper_bound_ns,
            error_ns,
        } => Pct::Value {
            upper_bound_ns,
            error_ns,
        },
        Percentile::OutOfRange { at_most_ns } => Pct::OutOfRange { at_most_ns },
    }
}

fn histogram(histogram: &Histogram) -> HistView {
    HistView {
        count: histogram.count(),
        p50: pct(histogram.percentile(500)),
        p95: pct(histogram.percentile(950)),
        p99: pct(histogram.percentile(990)),
        max_ns: histogram.max_ns(),
        overflow: histogram.overflow(),
        saturated: histogram.saturated(),
    }
}

/// The statistics of the Vulkan presenter, as the record prints them.
pub(crate) fn stats(stats: &FrameStats) -> StatsView {
    StatsView {
        frames: stats.frames,
        skipped: stats.skipped,
        invalid_marks: stats.invalid_marks,
        invalid_gpu: stats.invalid_gpu,
        presented: stats.presented,
        not_presented: stats.not_presented,
        excluded_intervals: 0,
        presentation_expired: Some(stats.presentation_expired),
        outstanding: stats.outstanding,
        draw_calls_max: stats.draw_calls_max,
        draw_calls_sum: stats.draw_calls_sum,
        instances_max: stats.instances_max,
        instances_sum: stats.instances_sum,
        texture_binds: stats.texture_binds,
        checker_instances: stats.checker_instances,
        histograms: [
            histogram(&stats.cpu_total),
            histogram(&stats.build),
            histogram(&stats.encode),
            histogram(&stats.ledger),
            histogram(&stats.acquire),
            histogram(&stats.gpu),
            histogram(&stats.presentation_interval),
        ],
        saturated: stats.saturated(),
    }
}

/// The presenter's reading of the measured window.
pub(crate) fn reading(reading: &MetricsReading) -> ReadingView {
    ReadingView {
        adopted_at: reading.window.adopted_at,
        late_adopted: reading.window.late_adopted,
        end_overrun: reading.window.end_overrun,
        outside: reading.window.outside,
        dropped_late: reading.window.dropped_late,
        stats: stats(&reading.window.stats),
        complete: reading.complete,
        outstanding: reading.outstanding,
        evidence_lost: false,
        closing_pending: false,
    }
}

/// The Vulkan presenter's figures for the record.
pub(crate) fn presenter(
    totals: &FrameStats,
    scene: &SceneStats,
    window: Option<&MetricsReading>,
    unavailable: (Option<&str>, Option<&str>),
) -> super::PresenterFigures {
    super::PresenterFigures {
        totals: stats(totals),
        uploads: uploads(scene),
        timing_lost: 0,
        window: window.map(reading),
        gpu_unavailable: unavailable.0.map(str::to_owned),
        presentation_unavailable: unavailable.1.map(str::to_owned),
    }
}

/// The upload store's and ledger's counters.
pub(crate) fn uploads(stats: &SceneStats) -> UploadFigures {
    UploadFigures {
        uploads_submitted: stats.upload_batches_submitted,
        uploads_completed: stats.upload_batches_completed,
        textures_created: stats.textures_created,
        textures_ready: stats.textures_ready,
        first_ready_ns: stats.first_ready_ns,
        last_ready_ns: stats.last_ready_ns,
        upload_texture_bytes_peak: stats.texture_bytes_peak,
        upload_staging_bytes_peak: stats.staging_bytes_peak,
    }
}
