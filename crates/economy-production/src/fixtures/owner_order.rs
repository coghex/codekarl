//! Homes and buildings whose stores have room for a number of units (CK-661).

pub use ck_economy::fixtures::owner_order::*;

use ck_economy::fixtures::good;
use ck_economy::{PlaceState, Rules};

/// Settle one lot from a building and return the units counted as lost.
pub fn settle(
    rules: &Rules,
    place: &mut PlaceState,
    source: usize,
    account_pop: Option<usize>,
    lot: crate::food_credit::CreditLot,
    record_food: bool,
) -> u64 {
    let oats = good(rules, "oats");
    let mut ledger = ck_economy::PlaceProductionLedger::new("fixture", rules.goods.len(), 0);
    ck_economy::internal::consumption::settle_overflow_credited(
        rules,
        &ck_economy::food_plan::AlmsDay::default(),
        &crate::LiveCaps,
        &mut place.pops,
        &mut place.buildings,
        source,
        oats,
        &[(account_pop, lot)],
        &mut place.counters,
        &mut ledger,
        record_food,
    )
    .unwrap();
    assert_eq!(place.counters.current.losses, ledger.lost[oats]);
    ledger.lost[oats]
}
