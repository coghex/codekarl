//! Three places at noon, whose homes eat from their stores and a storehouse, for the tests of the meal and of its replay.

use std::collections::BTreeMap;

use ck_sim::Date;

use crate::{
    DailyConsumptionLedger, EconomyState, PlaceState, Rules, fixtures, fixtures as swap_tests,
};

pub const DATE: Date = Date {
    year: 768,
    month: 10,
    day: 2,
    hour: 12,
};

pub fn world(rules: &Rules) -> EconomyState {
    let oats = fixtures::good(rules, "oats");
    let mut places = Vec::new();
    for (index, id) in ["zeta", "alpha", "middle"].into_iter().enumerate() {
        let mut place = fixtures::place(rules, if index == 0 { 2 } else { 1 });
        place.id = id.into();
        for (slot, pop) in place.pops.iter_mut().enumerate() {
            pop.id = ck_sim::pop_id((index * 2 + slot + 1) as u64);
            pop.kind = "peasant".into();
            if index > 0 {
                pop.stock[oats] = 5 + index as u64;
            }
        }
        if index == 0 {
            let house = swap_tests::storehouse(rules, &mut place);
            let building = &mut place.buildings[house];
            building.paused_owners = BTreeMap::from([(0, 500), (1, 500)]);
            building.stock[oats] = 12;
            building.storehouse_accounts.as_mut().unwrap().communal[oats] = 12;
        }
        places.push(place);
    }
    EconomyState {
        places,
        next_pop_serial: 7,
        ..EconomyState::default()
    }
}

pub fn prices(state: &EconomyState) -> Vec<Vec<u64>> {
    state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect()
}

pub fn give_one_herb(rules: &Rules, place: &mut PlaceState) {
    let herb = fixtures::good(rules, "herbs");
    place.pops[0].stock[herb] = 1;
    place.pops[0].consumption.ticking_carries[herb] = 999_999;
}

/// The ledger of a meal that nobody has eaten yet.
pub fn empty_ledger(rules: &Rules) -> DailyConsumptionLedger {
    DailyConsumptionLedger::place_totals(rules)
}

/// The contract stage of a noon in which nothing moved.
pub fn prefix(rules: &Rules) -> Vec<crate::daily_ledger::Segment> {
    let zero = vec![0; rules.goods.len()];
    vec![
        crate::daily_ledger::unchanged(crate::daily_ledger::Phase::Contracts, zero.clone(), zero)
            .unwrap(),
    ]
}
