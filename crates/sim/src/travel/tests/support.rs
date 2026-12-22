//! Shared exact fraction fixture.

use super::ExactRatio;

pub(super) fn fraction(numerator: i64, denominator: i64) -> ExactRatio {
    ExactRatio::from_signed(i128::from(numerator), i128::from(denominator))
}
