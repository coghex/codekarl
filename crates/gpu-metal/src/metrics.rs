//! Bounded frame-timing instrumentation (milestone 5, issue 10b-1; design `docs/scene-design.md` §11.3).
//!
//! Everything here is plain data and plain Rust, so it is tested without a device: a fixed [`Histogram`] of 512 buckets (no
//! allocation, O(1) recording), nearest-rank percentiles on bucket upper bounds, and the measurement windows an owner keeps
//! ([`Windows`]): one **common** window, defined once by the requester as `[start, end)` on one clock (`CLOCK_UPTIME_RAW`
//! nanoseconds), into which each owner admits a sample only by **its own timestamp**, whatever order the owners adopt the window in.
//!
//! The clock. Every figure is in nanoseconds of `CLOCK_UPTIME_RAW` ([`now_ns`]). `CFTimeInterval` host times (a drawable's
//! `presentedTime`, a command buffer's `GPUStartTime`) are seconds of `mach_absolute_time` scaled by the host time base, which is
//! exactly what `clock_gettime_nsec_np(CLOCK_UPTIME_RAW)` returns, so [`seconds_to_ns`] is a plain scaling (a test checks that a time
//! taken with [`now_ns`] and one taken as seconds from `mach_absolute_time` agree).

use std::ffi::c_int;

mod histogram;
mod recorder;
#[cfg(test)]
mod tests;
mod windows;

pub use histogram::{BUCKETS, Histogram, Percentile, RANGE_END_NS};
#[cfg(test)]
use histogram::{bounds, bucket_of};
pub(crate) use recorder::Recorder;
pub use windows::{EndError, MetricsWindow, RequestError, Tracked, Windows};

/// How many timestamps of a range [`Windows::admit_range`] put in each window the owner keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeAdmission {
    /// In the current window.
    pub current: u64,
    /// In the last ended window.
    pub last_ended: u64,
}

unsafe extern "C" {
    fn clock_gettime_nsec_np(clock_id: c_int) -> u64;
}

/// `CLOCK_UPTIME_RAW` on macOS.
const CLOCK_UPTIME_RAW: c_int = 8;

/// The current time on the instrumentation's one clock: `CLOCK_UPTIME_RAW` nanoseconds.
#[must_use]
pub fn now_ns() -> u64 {
    // SAFETY: `clock_gettime_nsec_np` has no preconditions; it reads the system clock.
    unsafe { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) }
}

/// A `CFTimeInterval` (seconds of `mach_absolute_time`, scaled by the host time base) as `CLOCK_UPTIME_RAW` nanoseconds. A
/// non-finite, negative or zero value is `0` ("no time"), which every consumer treats as not recorded.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a finite, positive number of seconds times 1e9 is a nanosecond count far below u64::MAX for any real uptime; the cast saturates"
)]
pub fn seconds_to_ns(seconds: f64) -> u64 {
    if seconds.is_finite() && seconds > 0.0 {
        (seconds * 1.0e9).round() as u64
    } else {
        0
    }
}

// ---------------------------------------------------------------------------------------------
// The presenter's statistics for one window
// ---------------------------------------------------------------------------------------------

/// What the presenter's render thread gathers for one window (frame intervals, GPU time, presentation, counts).
#[derive(Debug, Clone, Default)]
pub struct FrameStats {
    /// **The CPU total** of each qualifying frame, one sample per frame: `(t3 - t0) + (t5 - t4)`, everything from the slot take to
    /// `commit`'s return except waiting for the drawable. CK-130's CPU gate is this histogram's p95, never a sum of the components'.
    pub cpu_total: Histogram,
    /// `t1 - t0`: the texture driver's pass and any boundary adoption.
    pub ledger: Histogram,
    /// `t2 - t1`: placement, resolution and the instance writes.
    pub build: Histogram,
    /// `(t3 - t2) + (t5 - t4)`: setup before the acquisition and everything after it up to `commit`'s return.
    pub encode: Histogram,
    /// `t4 - t3`: waiting for the drawable.
    pub acquire: Histogram,
    /// `GPUEndTime - GPUStartTime` of a frame's command buffer.
    pub gpu: Histogram,
    /// The difference between consecutive presented times.
    pub presentation_interval: Histogram,
    /// Frames committed with a drawable and valid marks.
    pub frames: u64,
    /// Frames that committed nothing (no drawable, an acquisition timeout, a skipped frame).
    pub skipped: u64,
    /// Frames with a missing or decreasing mark.
    pub invalid_marks: u64,
    /// GPU times that were inverted or had a zero start.
    pub invalid_gpu: u64,
    /// Drawables that were presented / not presented (a zero `presentedTime`).
    pub presented: u64,
    /// Drawables with a zero `presentedTime`.
    pub not_presented: u64,
    /// Presentation intervals excluded because one of the two presented times lay outside the window.
    pub excluded_intervals: u64,
    /// Instances drawn: the sum over frames and the largest frame.
    pub instances_sum: u64,
    /// The most instances one frame drew.
    pub instances_max: u64,
    /// Scene draw calls: the sum over frames and the most in one frame.
    pub draw_calls_sum: u64,
    /// The most scene draw calls in one frame.
    pub draw_calls_max: u64,
    /// Texture binds (the table counts as one per frame in the bindless path), summed.
    pub texture_binds: u64,
    /// Checker instances, summed.
    pub checker_instances: u64,
    /// Frames committed in the window whose GPU time or presentation was not yet consumed when the snapshot was taken.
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

    /// Counts `n` frames that committed nothing.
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
                self.excluded_intervals,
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
// One frame's marks
// ---------------------------------------------------------------------------------------------

/// The six marks of one frame step, all `CLOCK_UPTIME_RAW` nanoseconds, in this order: the latest frame taken from the slot (`t0`),
/// the texture driver's pass and any boundary adoption returned (`t1`), the frame built and the native step entered (`t2`), the
/// native step calling `nextDrawable` (`t3`), `nextDrawable` returned (`t4`), and the command buffer's `commit` returned (`t5`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameMarks {
    /// The latest frame taken from the slot.
    pub t0: u64,
    /// The driver's pass and any adoption returned.
    pub t1: u64,
    /// The frame built; the native step entered.
    pub t2: u64,
    /// The native step calls `nextDrawable`.
    pub t3: u64,
    /// `nextDrawable` returned.
    pub t4: u64,
    /// `commit` returned.
    pub t5: u64,
}

/// The contiguous intervals of a frame, from valid marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameIntervals {
    /// `t1 - t0`.
    pub ledger: u64,
    /// `t2 - t1`.
    pub build: u64,
    /// `t4 - t3`.
    pub acquire: u64,
    /// `(t3 - t2) + (t5 - t4)`.
    pub encode: u64,
    /// `ledger + build + encode` = `(t3 - t0) + (t5 - t4)`: **everything except waiting for the drawable**.
    pub cpu_total: u64,
}

impl FrameMarks {
    /// The intervals of this frame, `None` when a mark is missing (zero) or the marks decrease (the frame is then counted invalid).
    #[must_use]
    pub fn intervals(&self) -> Option<FrameIntervals> {
        let marks = [self.t0, self.t1, self.t2, self.t3, self.t4, self.t5];
        if marks.contains(&0) || marks.windows(2).any(|pair| pair[0] > pair[1]) {
            return None;
        }
        let ledger = self.t1 - self.t0;
        let build = self.t2 - self.t1;
        let acquire = self.t4 - self.t3;
        let encode = (self.t3 - self.t2) + (self.t5 - self.t4);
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

    /// Records a command buffer's GPU time from its two timestamps; an end before the start, or a zero start, is invalid and not
    /// sampled.
    pub fn record_gpu(&mut self, start_ns: u64, end_ns: u64) {
        if start_ns == 0 || end_ns < start_ns {
            Self::add(&mut self.invalid_gpu, 1);
        } else {
            self.gpu.record(end_ns - start_ns);
        }
    }
}
