//! Internal tests for daily pooled recipes, closing clips, slaughter, and dairy accrual.

use super::*;
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

fn rational(value: &Fraction) -> ExactRatio {
    ExactRatio::new(
        num_bigint::BigInt::from_bytes_le(num_bigint::Sign::Plus, &value.numerator.to_le_bytes()),
        num_bigint::BigInt::from_bytes_le(num_bigint::Sign::Plus, &value.denominator.to_le_bytes()),
    )
}

mod cloth_and_leather;
mod prepaid_and_closing;
mod rates_and_rounding;
mod slaughter_and_dairy;
mod tallow_and_fleece;
