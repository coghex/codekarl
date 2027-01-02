//! Places and rules that the tests of more than one crate share (from `payday_month.rs`).

use crate::contracts::PlaceEstateLocks;
use crate::payday_plan::month_of_inputs;
use crate::{BuildingState, Rules};

pub fn base_prices(rules: &Rules) -> Vec<u64> {
    rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect()
}

pub fn month(rules: &Rules, building: &BuildingState, year: u16) -> Vec<u64> {
    let locks = PlaceEstateLocks::default();
    month_of_inputs(rules, building, 0, &locks, year, &base_prices(rules), None).unwrap()
}
