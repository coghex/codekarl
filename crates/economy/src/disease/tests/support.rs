//! Shared exact-ratio fixture.

use super::*;

pub(super) fn q(n: i64, d: i64) -> ExactRatio {
    ExactRatio::from_signed(i128::from(n), i128::from(d))
}
