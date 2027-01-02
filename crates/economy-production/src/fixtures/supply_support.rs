//! Places and rules that the tests of more than one crate share (from `support.rs`).

pub use ck_economy::fixtures::supply_support::*;

use crate::state_records::supply::StockPlan;
use crate::supply::planning::plan_stock;
use crate::supply::targets::annual_targets;
use ck_economy::Rules;

pub fn cold_plan(
    rules: &Rules,
    place: &ck_economy::PlaceState,
    index: usize,
    prices: &[u64],
) -> StockPlan {
    let building = &place.buildings[index];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .unwrap();
    let targets = annual_targets(rules, definition, building, place.supply_year, prices).unwrap();
    plan_stock(rules, building, prices, &targets).unwrap()
}
