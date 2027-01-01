//! Bounded frame-timing instrumentation on Vulkan (milestone 5.5, issue 6, part B; design `docs/scene-design.md` §11.3).
//!
//! **A deliberate copy** of the platform-free parts of `ck-gpu-metal`'s `metrics.rs` (CK-129 r3), as `ck-window` already keeps a copy
//! of the window book: GPU crates may not depend on each other or on a window crate (§3), and moving the Metal types into a shared
//! crate would change files that select the five Metal window groups. The follow-up that removes the duplication is named in
//! CK-162's Constraints. The histogram, `Percentile`, the window book ([`Windows`]) and their tests are the Metal copy's, unchanged;
//! the application's agreement test compares the readings of all three copies. What differs is stated where it differs:
//!
//! - **The clock** is the caller's: the presenter takes it as a function (the application's, so one window is one interval on one
//!   clock) and this module reads no clock, so `ck-gpu-vulkan` stays free of platform code. Every figure is in nanoseconds.
//! - **The CPU marks follow the Vulkan frame's real order** (CK-157's frame step acquires the swap-chain image before it builds the
//!   instances; production is not reordered for the instrumentation): `t0` the latest frame taken from the slot, `t1` the driver's
//!   pass and any adoption returned, `t2` `vkAcquireNextImageKHR` called, `t3` it returned, `t4` the frame built (recording about to
//!   begin), `t5` `vkQueuePresentKHR` returned. **This is a stated difference from Metal**, whose built mark comes before its
//!   acquisition; the marks and their interval algebra ([`FrameMarks`]) are Vulkan's own.
//! - **GPU time** is two timestamp queries per frame, read after the frame's recorded proof ([`gpu_ns`]); where the queue family has
//!   no valid timestamp bits the reading says so and holds no zero sample.
//! - **Presentation intervals** come from `VK_GOOGLE_display_timing`, optional, through a bounded pending protocol ([`Recorder`]),
//!   admitted by the `t5` of the later frame of two consecutive resolved presents (an interval is a difference, so no conversion
//!   between the WSI's time base and the caller's clock is needed).

mod histogram;
mod recorder;
#[cfg(test)]
mod tests;
mod windows;

pub use histogram::{BUCKETS, Histogram, Percentile, RANGE_END_NS};
#[cfg(test)]
use histogram::{bounds, bucket_of};
pub use recorder::MetricsClock;
pub(crate) use recorder::{MetricsShared, Recorder};
pub use windows::{EndError, MetricsWindow, RequestError, Tracked, Windows};

/// How many timestamps of a range [`Windows::admit_range`] put in each window the owner keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeAdmission {
    /// In the current window.
    pub current: u64,
    /// In the last ended window.
    pub last_ended: u64,
}

/// The pending presentation records the recorder keeps: the ring of 16.
pub(crate) const PENDING_PRESENTATIONS: usize = 16;

/// A clock for a presenter started without one: nanoseconds since the first read in the process, plus one (never zero).
pub(crate) fn default_clock() -> MetricsClock {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    std::sync::Arc::new(|| {
        let started = *START.get_or_init(std::time::Instant::now);
        u64::try_from(started.elapsed().as_nanos())
            .unwrap_or(u64::MAX)
            .saturating_add(1)
    })
}

// ---------------------------------------------------------------------------------------------
// The presenter's statistics for one window
// ---------------------------------------------------------------------------------------------

/// What the presenter's render thread gathers for one window (frame intervals, GPU time, presentation, counts).
#[derive(Debug, Clone, Default)]
pub struct FrameStats {
    /// **The CPU total** of each qualifying frame, one sample per frame: `(t2 - t0) + (t5 - t3)`, everything from the slot take to the
    /// hand-off to the presentation engine except the acquisition. CK-130's CPU figure is this histogram's p95, never a sum of the
    /// components'.
    pub cpu_total: Histogram,
    /// `t1 - t0`: the texture driver's pass and any boundary adoption.
    pub ledger: Histogram,
    /// `t4 - t3`: the frame built (resolution and instance writes), after the acquisition.
    pub build: Histogram,
    /// `(t2 - t1) + (t5 - t4)`: setup before the acquisition and everything after the build up to `vkQueuePresentKHR`'s return
    /// (recording, submission and the present call).
    pub encode: Histogram,
    /// `t3 - t2`: `vkAcquireNextImageKHR`.
    pub acquire: Histogram,
    /// The two timestamp queries of a frame's command buffer, in nanoseconds.
    pub gpu: Histogram,
    /// The difference between the actual present times of two consecutive presents.
    pub presentation_interval: Histogram,
    /// Frames handed to the presentation engine with valid marks.
    pub frames: u64,
    /// Frames that presented nothing (no image, an acquisition timeout, a skipped or abandoned frame).
    pub skipped: u64,
    /// Frames with a missing or decreasing mark.
    pub invalid_marks: u64,
    /// GPU times that were zero, wrapped or inverted.
    pub invalid_gpu: u64,
    /// Presents whose timing resolved with an actual present time.
    pub presented: u64,
    /// Presents whose timing resolved with no present time (never shown).
    pub not_presented: u64,
    /// Presents whose timing never resolved within the protocol's bounds (final: no interval needing them is sampled).
    pub presentation_expired: u64,
    /// Instances drawn: the sum over frames.
    pub instances_sum: u64,
    /// The most instances one frame drew.
    pub instances_max: u64,
    /// Scene draw calls: the sum over frames (one per bindless frame).
    pub draw_calls_sum: u64,
    /// The most scene draw calls in one frame.
    pub draw_calls_max: u64,
    /// Table binds (one per bindless frame), summed.
    pub texture_binds: u64,
    /// Checker instances, summed.
    pub checker_instances: u64,
    /// Frames submitted in the window whose GPU result had not yet been read when the snapshot was taken.
    pub outstanding: u64,
}

impl FrameStats {
    /// Adds `delta` to a counter, flagging nothing (a `u64` frame counter does not wrap in a run; the histograms flag theirs).
    fn add(counter: &mut u64, delta: u64) {
        *counter = counter.saturating_add(delta);
    }

    /// Records a frame's draw counts.
    pub fn count_frame(&mut self, instances: u64, draw_calls: u64, binds: u64, checker: u64) {
        Self::add(&mut self.frames, 1);
        Self::add(&mut self.instances_sum, instances);
        self.instances_max = self.instances_max.max(instances);
        Self::add(&mut self.draw_calls_sum, draw_calls);
        self.draw_calls_max = self.draw_calls_max.max(draw_calls);
        Self::add(&mut self.texture_binds, binds);
        Self::add(&mut self.checker_instances, checker);
    }

    /// Counts a frame that presented nothing.
    pub fn count_skipped(&mut self) {
        Self::add(&mut self.skipped, 1);
    }

    /// Counts a frame with an invalid mark.
    pub fn count_invalid_marks(&mut self) {
        Self::add(&mut self.invalid_marks, 1);
    }

    /// Whether any counter or histogram of this window saturated.
    #[must_use]
    pub fn saturated(&self) -> bool {
        [
            &self.cpu_total,
            &self.ledger,
            &self.build,
            &self.encode,
            &self.acquire,
            &self.gpu,
            &self.presentation_interval,
        ]
        .iter()
        .any(|histogram| histogram.saturated())
            || [
                self.frames,
                self.skipped,
                self.invalid_marks,
                self.invalid_gpu,
                self.presented,
                self.not_presented,
                self.presentation_expired,
                self.outstanding,
                self.instances_sum,
                self.draw_calls_sum,
                self.texture_binds,
                self.checker_instances,
            ]
            .contains(&u64::MAX)
    }
}

// ---------------------------------------------------------------------------------------------
// One frame's marks (Vulkan's own algebra)
// ---------------------------------------------------------------------------------------------

/// The six marks of one frame step, in the caller's clock nanoseconds, in the Vulkan frame's real order: the latest frame taken from
/// the slot (`t0`), the texture driver's pass and any boundary adoption returned (`t1`), `vkAcquireNextImageKHR` called (`t2`), it
/// returned (`t3`), the frame built and recording about to begin (`t4`), and `vkQueuePresentKHR` returned (`t5`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameMarks {
    /// The latest frame taken from the slot.
    pub t0: u64,
    /// The driver's pass and any adoption returned.
    pub t1: u64,
    /// `vkAcquireNextImageKHR` called.
    pub t2: u64,
    /// `vkAcquireNextImageKHR` returned.
    pub t3: u64,
    /// The frame built (resolution and instance writes); recording about to begin.
    pub t4: u64,
    /// `vkQueuePresentKHR` returned: the frame has been handed off.
    pub t5: u64,
}

/// The contiguous intervals of a frame, from valid marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameIntervals {
    /// `t1 - t0`.
    pub ledger: u64,
    /// `t4 - t3`.
    pub build: u64,
    /// `t3 - t2`.
    pub acquire: u64,
    /// `(t2 - t1) + (t5 - t4)`.
    pub encode: u64,
    /// `ledger + build + encode` = `(t2 - t0) + (t5 - t3)`: **everything except the acquisition**.
    pub cpu_total: u64,
}

impl FrameMarks {
    /// The intervals of this frame, `None` when a mark is missing (zero) or the marks decrease (the frame is then counted invalid). A
    /// sequence in Metal's order, with the frame built before the acquisition, decreases at the build mark and is invalid.
    #[must_use]
    pub fn intervals(&self) -> Option<FrameIntervals> {
        let marks = [self.t0, self.t1, self.t2, self.t3, self.t4, self.t5];
        if marks.contains(&0) || marks.windows(2).any(|pair| pair[0] > pair[1]) {
            return None;
        }
        let ledger = self.t1 - self.t0;
        let acquire = self.t3 - self.t2;
        let build = self.t4 - self.t3;
        let encode = (self.t2 - self.t1) + (self.t5 - self.t4);
        Some(FrameIntervals {
            ledger,
            build,
            acquire,
            encode,
            cpu_total: ledger + build + encode,
        })
    }
}

impl FrameStats {
    /// Records one qualifying frame's intervals (the marks were valid): the components and the total, which is that frame's own sum.
    pub fn record_intervals(&mut self, intervals: FrameIntervals) {
        self.ledger.record(intervals.ledger);
        self.build.record(intervals.build);
        self.encode.record(intervals.encode);
        self.acquire.record(intervals.acquire);
        self.cpu_total.record(intervals.cpu_total);
    }

    /// Records a frame's GPU time: a sample, or an invalid pair counted and not sampled.
    pub fn record_gpu(&mut self, nanoseconds: Option<u64>) {
        match nanoseconds {
            Some(nanoseconds) => self.gpu.record(nanoseconds),
            None => Self::add(&mut self.invalid_gpu, 1),
        }
    }
}

/// A frame's GPU time from its two timestamp queries (`start`, `end` in ticks), `valid_bits` the queue family's
/// `timestampValidBits` (1 to 64) and `period` the device's `timestampPeriod` (nanoseconds per tick): **ticks first, then
/// nanoseconds.** The delta in ticks is `(end - start) mod 2^b` (plain subtraction when `b = 64`); the bits above `b` are undefined
/// and masked. A delta of zero, a delta of `2^(b-1)` or more (an end before its start, including the inverted pair), or `b = 64`
/// with `end < start` is **invalid** (`None`: counted, not sampled). Otherwise `round(delta × period)` nanoseconds, computed in
/// `f64` and saturated to `u64`, so a non-unit period is exact to rounding. `valid_bits = 0` has no timestamps at all: the caller
/// reports "unavailable" and never calls this.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "ticks times a period far below 2^53 nanoseconds in any real frame; the saturating cast is the stated rule"
)]
pub fn gpu_ns(start: u64, end: u64, valid_bits: u32, period: f32) -> Option<u64> {
    if valid_bits == 0 || !period.is_finite() || period <= 0.0 {
        return None;
    }
    let delta = if valid_bits >= 64 {
        end.checked_sub(start)?
    } else {
        let mask = (1_u64 << valid_bits) - 1;
        (end & mask).wrapping_sub(start & mask) & mask
    };
    let half = 1_u64 << (valid_bits.min(64) - 1);
    if delta == 0 || delta >= half {
        return None;
    }
    let nanoseconds = (delta as f64 * f64::from(period)).round();
    Some(if nanoseconds >= u64::MAX as f64 {
        u64::MAX
    } else {
        nanoseconds as u64
    })
}
