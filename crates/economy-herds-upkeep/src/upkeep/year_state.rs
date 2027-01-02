//! Year-to-date upkeep schedules, shearing month accumulators, and exact unit helpers.

use super::ExactRatio;
pub use crate::state_records::upkeep::ShearMonth;
pub use crate::state_records::upkeep::ShearTools;
pub use crate::state_records::upkeep::YearToDate;

pub(super) fn is_zero(value: &ExactRatio) -> bool {
    value.is_zero()
}

pub(super) fn is_negative(value: &ExactRatio) -> bool {
    value.is_negative()
}

pub(super) fn zero_rational() -> ExactRatio {
    ExactRatio::ZERO
}

pub(super) fn one_rational() -> ExactRatio {
    ExactRatio::ONE
}

pub(super) fn rational_u128(n: u128, d: u128) -> ExactRatio {
    ExactRatio::from_unsigned(n, d)
}

/// If `value >= 0` is an exact multiple of `1 / 1_000_000` fitting in `u128`, return `value * 1_000_000`.
pub(super) fn exact_micro_u128(value: &ExactRatio) -> Option<u128> {
    let (n, d) = value.unsigned_parts()?;
    if 1_000_000 % d != 0 {
        return None;
    }
    n.checked_mul(1_000_000 / d)
}

/// If `value >= 0` and `floor(value * 1000)` fits in `u128`, return `floor(value * 1000)`.
pub(super) fn floor_milli_u128(value: &ExactRatio) -> Option<u128> {
    let (n, d) = value.unsigned_parts()?;
    if let Some(scaled) = n.checked_mul(1000) {
        return Some(scaled / d);
    }
    let whole = (n / d).checked_mul(1000)?;
    let rem = (n % d).checked_mul(1000)? / d;
    whole.checked_add(rem)
}
