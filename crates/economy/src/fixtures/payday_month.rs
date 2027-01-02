//! Places and rules that the tests of more than one crate share (from `payday_month.rs`).

use crate::Rules;

pub fn base_prices(rules: &Rules) -> Vec<u64> {
    rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect()
}
