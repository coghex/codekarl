//! The caps of a building, as the replay keeps them and reckoned anew.

use ck_economy::internal::opening_replay::ReceiptCaps;
use ck_economy::{BuildingState, Rules};
use ck_economy_consumption::internal::opening::building_target_cap;
use ck_economy_opening_replay::internal::CapTable;
use ck_economy_production::daily_capacity::good_cap;

pub fn live(rules: &Rules, building: &BuildingState, good: usize) -> (u64, u64) {
    (
        building_target_cap(rules, building, good).unwrap(),
        good_cap(rules, building, good).unwrap(),
    )
}

pub fn held(
    table: &CapTable,
    rules: &Rules,
    index: usize,
    building: &BuildingState,
    good: usize,
) -> (u64, u64) {
    let source = table.at(index);
    (
        source.target(rules, building, good).unwrap(),
        source.own_make(rules, building, good).unwrap(),
    )
}
