//! Homes that burn manure, wood or tallow.

use crate::{DailyConsumptionLedger, PlaceState, Rules};
use ck_economy::contracts::PlaceEstateLocks;
use ck_economy::fixtures::hearths::{homes, stock_of};

/// One household's draw and fire; gives the units opened.
pub fn fire(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    degree_hours: u64,
    locks: &mut PlaceEstateLocks,
) -> [u64; 3] {
    let prices = place.prices_milli.clone();
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    let (owners, mut allowances) = crate::daily_ownership(place, rules.goods.len()).unwrap();
    crate::fuel::draw_and_burn_with_locks(
        rules,
        place,
        pop,
        &prices,
        &mut ledger,
        &owners,
        &mut allowances,
        degree_hours,
        locks,
        &mut crate::OwnerTurn::outside(),
    )
    .unwrap();
    stock_of(rules, &ledger.opened)
}

/// A cold year of 24,000 degree-hours, for which one person needs 8,240 of heat and wants 470 for extra fires.
pub fn cold_homes(rules: &Rules, count: usize) -> PlaceState {
    let mut place = homes(rules, count);
    place.dh_months = vec![2000; 12];
    let pop = &place.pops[0];
    assert_eq!(
        ck_economy::fuel::fuel_year_target(rules, &place, pop).unwrap(),
        8240
    );
    assert_eq!(
        crate::fuel::comfort_target(rules, &place, pop).unwrap(),
        470
    );
    place.prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    place
}
