// ---------------------------------------------------------------------------------------------
// The histogram (the Metal copy's)
// ---------------------------------------------------------------------------------------------

/// Buckets of 25 microseconds covering 0 to 8 ms.
const FINE: usize = 320;
/// Buckets of 250 microseconds covering 8 to 40 ms.
const MEDIUM: usize = 128;
/// Buckets of 2.5 ms covering 40 to 200 ms.
const COARSE: usize = 64;
/// The number of buckets.
pub const BUCKETS: usize = FINE + MEDIUM + COARSE;
const FINE_WIDTH: u64 = 25_000;
const MEDIUM_WIDTH: u64 = 250_000;
const COARSE_WIDTH: u64 = 2_500_000;
const FINE_END: u64 = FINE as u64 * FINE_WIDTH;
const MEDIUM_END: u64 = FINE_END + MEDIUM as u64 * MEDIUM_WIDTH;
/// The first value that is in no bucket (200 ms): it counts as overflow.
pub const RANGE_END_NS: u64 = MEDIUM_END + COARSE as u64 * COARSE_WIDTH;

/// The `[lower, upper)` bounds of bucket `index` in nanoseconds, and its width.
pub(super) fn bounds(index: usize) -> (u64, u64) {
    let index = index as u64;
    if index < FINE as u64 {
        (index * FINE_WIDTH, (index + 1) * FINE_WIDTH)
    } else if index < (FINE + MEDIUM) as u64 {
        let local = index - FINE as u64;
        (
            FINE_END + local * MEDIUM_WIDTH,
            FINE_END + (local + 1) * MEDIUM_WIDTH,
        )
    } else {
        let local = index - (FINE + MEDIUM) as u64;
        (
            MEDIUM_END + local * COARSE_WIDTH,
            MEDIUM_END + (local + 1) * COARSE_WIDTH,
        )
    }
}

/// The bucket a value belongs to, `None` for a value in the overflow.
pub(super) fn bucket_of(ns: u64) -> Option<usize> {
    if ns < FINE_END {
        Some(usize::try_from(ns / FINE_WIDTH).unwrap_or(usize::MAX))
    } else if ns < MEDIUM_END {
        Some(FINE + usize::try_from((ns - FINE_END) / MEDIUM_WIDTH).unwrap_or(usize::MAX))
    } else if ns < RANGE_END_NS {
        Some(
            FINE + MEDIUM + usize::try_from((ns - MEDIUM_END) / COARSE_WIDTH).unwrap_or(usize::MAX),
        )
    } else {
        None
    }
}

/// A percentile read from a [`Histogram`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Percentile {
    /// The window has no samples: there is no value (never zero).
    NoValue,
    /// The nearest-rank percentile on the bucket's upper bound: never below the true value, and above it by less than
    /// `error_ns` (the bucket's width).
    Value {
        /// The reported value, nanoseconds.
        upper_bound_ns: u64,
        /// The bucket's width: the most the report can exceed the true percentile by.
        error_ns: u64,
    },
    /// The rank falls in the overflow (200 ms or more): the true value is out of range, and at most the exact maximum.
    OutOfRange {
        /// The exact maximum of every sample recorded.
        at_most_ns: u64,
    },
}

/// A fixed histogram: 512 buckets (0-8 ms in 25 us, 8-40 ms in 250 us, 40-200 ms in 2.5 ms), an overflow counter and the exact
/// maximum. Recording is O(1) and allocates nothing; the counters saturate and flag it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Histogram {
    counts: [u64; BUCKETS],
    overflow: u64,
    max_ns: u64,
    saturated: bool,
}

impl Default for Histogram {
    fn default() -> Self {
        Self::new()
    }
}

impl Histogram {
    /// An empty histogram.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            counts: [0; BUCKETS],
            overflow: 0,
            max_ns: 0,
            saturated: false,
        }
    }

    /// Records one sample.
    pub fn record(&mut self, ns: u64) {
        let slot = match bucket_of(ns) {
            Some(index) => &mut self.counts[index],
            None => &mut self.overflow,
        };
        match slot.checked_add(1) {
            Some(next) => *slot = next,
            None => self.saturated = true,
        }
        self.max_ns = self.max_ns.max(ns);
    }

    /// The number of samples recorded (the overflow included), saturating.
    #[must_use]
    pub fn count(&self) -> u64 {
        self.counts
            .iter()
            .fold(self.overflow, |sum, count| sum.saturating_add(*count))
    }

    /// The samples in the overflow.
    #[must_use]
    pub fn overflow(&self) -> u64 {
        self.overflow
    }

    /// The exact maximum sample, `None` for an empty histogram.
    #[must_use]
    pub fn max_ns(&self) -> Option<u64> {
        (self.count() != 0).then_some(self.max_ns)
    }

    /// Whether any counter saturated: the figures are then lower bounds.
    #[must_use]
    pub fn saturated(&self) -> bool {
        self.saturated
            || self
                .counts
                .iter()
                .try_fold(self.overflow, |sum, count| sum.checked_add(*count))
                .is_none()
    }

    /// The nearest-rank percentile (`permille` of 1000: 500, 950, 990) on bucket upper bounds.
    #[must_use]
    pub fn percentile(&self, permille: u32) -> Percentile {
        let total = self.count();
        if total == 0 {
            return Percentile::NoValue;
        }
        let permille = u128::from(permille.clamp(1, 1000));
        // rank = ceil(total x permille / 1000), at least 1.
        let rank = u64::try_from((u128::from(total) * permille).div_ceil(1000))
            .unwrap_or(u64::MAX)
            .max(1);
        let mut seen = 0_u64;
        for (index, count) in self.counts.iter().enumerate() {
            seen = seen.saturating_add(*count);
            if seen >= rank {
                let (lower, upper) = bounds(index);
                return Percentile::Value {
                    upper_bound_ns: upper,
                    error_ns: upper - lower,
                };
            }
        }
        Percentile::OutOfRange {
            at_most_ns: self.max_ns,
        }
    }

    /// Empties the histogram.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Test support: a histogram whose bucket `index` already holds `count` samples (to reach saturation).
    #[cfg(test)]
    pub(super) fn preload(&mut self, ns: u64, count: u64) {
        match bucket_of(ns) {
            Some(index) => self.counts[index] = count,
            None => self.overflow = count,
        }
        self.max_ns = self.max_ns.max(ns);
    }
}
