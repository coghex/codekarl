//! Places and rules that the tests of more than one crate share (from `payday_month.rs`).

pub use ck_economy::fixtures::payday_month::*;

use crate::payday_plan::month_of_inputs;
use ck_economy::contracts::PlaceEstateLocks;
use ck_economy::{BuildingState, Rules};

pub fn month(rules: &Rules, building: &BuildingState, year: u16) -> Vec<u64> {
    let locks = PlaceEstateLocks::default();
    month_of_inputs(rules, building, 0, &locks, year, &base_prices(rules), None).unwrap()
}
