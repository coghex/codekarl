//! Places and rules that the tests of more than one crate share (from `support.rs`).

use crate::Rules;
use crate::supply::{StockPlan, annual_targets, plan_stock};
use std::path::Path;

#[expect(
    clippy::unwrap_used,
    reason = "test-fixture helper shared via test-fixtures"
)]
pub fn rules() -> Rules {
    Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
        .unwrap()
}

pub fn cold_plan(
    rules: &Rules,
    place: &crate::PlaceState,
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
