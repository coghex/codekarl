//! Homes that burn manure, wood or tallow.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures: a failure to build one is a failing test"
)]

pub use crate::manure::MANURE;
use crate::{
    DailyConsumptionLedger, PlaceState, Rules,
    contracts::PlaceEstateLocks,
    fixtures::{good as at, place as fixture_place, shipped},
    fuel,
};

pub const FUELS: [&str; 3] = ["hardwood", MANURE, "tallow"];

pub fn stock_of(rules: &Rules, stock: &[u64]) -> [u64; 3] {
    FUELS.map(|id| stock[at(rules, id)])
}

/// Peasants of one person each, with nothing, where the dearer a fuel burns the cheaper it is.
pub fn homes(rules: &Rules, count: usize) -> PlaceState {
    let mut place = fixture_place(rules, count);
    place.dh_months = vec![0; 12];
    for pop in &mut place.pops {
        pop.kind = "peasant".into();
        pop.workers = 1;
        pop.dependents = 0;
        pop.cells = crate::population::Population::default();
        pop.stock.fill(0);
        pop.consumption.hearth_milli = 0;
        pop.consumption.comfort_milli = 0;
    }
    for (id, price) in [("tallow", 1), (MANURE, 1000), ("hardwood", 100_000)] {
        place.prices_milli[at(rules, id)] = price;
    }
    place
}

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
    fuel::draw_and_burn_with_locks(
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

/// The shipped rules where the only fuels are these.
pub fn only_fuels(ids: &[&str]) -> Rules {
    let mut rules = shipped();
    for good in &mut rules.goods {
        if good.category_supplied("fuel", 1) > 0 && !ids.contains(&good.id.as_str()) {
            good.supplies.insert("fuel".into(), 0);
        }
    }
    rules
}

/// A cold year of 24,000 degree-hours, for which one person needs 8,240 of heat and wants 470 for extra fires.
pub fn cold_homes(rules: &Rules, count: usize) -> PlaceState {
    let mut place = homes(rules, count);
    place.dh_months = vec![2000; 12];
    let pop = &place.pops[0];
    assert_eq!(fuel::fuel_year_target(rules, &place, pop).unwrap(), 8240);
    assert_eq!(fuel::comfort_target(rules, &place, pop).unwrap(), 470);
    place.prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    place
}
