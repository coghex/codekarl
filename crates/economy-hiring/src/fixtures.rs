//! Places in which people are hired, come back to work or die, for the tests of several crates. Hidden from the documentation: it is for tests only.

#![expect(
    missing_docs,
    clippy::must_use_candidate,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures: a failure to build one is a failing test"
)]

use std::collections::BTreeMap;

use ck_sim::Date;

#[cfg(test)]
pub use ck_economy_test_support::*;

use crate::{
    EconomyState, NearbyPlace, PlaceProductionLedger, PlaceState, ProductionLedger, Rules,
    daily_ledger, place_hiring, place_hiring::monthly::monthly_phase_traced, population,
    structural_losses,
};

pub mod death_hours;
pub mod turf_levels;

/// The monthly step of 1 March, which people of `old` may leave for `new`.
pub fn month(rules: &Rules, state: &mut EconomyState) -> Vec<daily_ledger::Segment> {
    let (goods, species) = (rules.goods.len(), rules.herd_species.len());
    let mut production = ProductionLedger::new(goods, species);
    let mut named = BTreeMap::new();
    for place in &state.places {
        let ledger = PlaceProductionLedger::new(&place.id, goods, species);
        production.places.push(ledger);
        production.intake_pm.push(vec![1000; place.pops.len()]);
        let nobody = vec![population::Population::default(); place.pops.len()];
        named.insert(place.id.clone(), nobody);
    }
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect();
    let old = NearbyPlace {
        id: "old".into(),
        distance_m: 1,
    };
    let input = place_hiring::MonthlyInputs {
        date: Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 12,
        },
        named: &named,
        shelter: &BTreeMap::new(),
        nearby: &BTreeMap::from([("new".into(), vec![old])]),
        prices: &prices,
        quality: &BTreeMap::new(),
        degree_hours: &BTreeMap::new(),
    };
    monthly_phase_traced(rules, state, &mut production, &input).unwrap()
}

/// An abandoned camp's place before and after a peasant whose place there was released comes back to an offer `below` their minimum.
pub fn return_to_an_abandoned_camp(below: u64) -> (Rules, PlaceState, PlaceState) {
    use ck_economy::fixtures::{
        PEASANT, add_abandoned_camp, hire_kinds, place, released_man, shipped,
    };
    let mut rules = shipped();
    hire_kinds(&mut rules, "lumber_camp", &["peasant", "labourer"]);
    let mut place = place(&rules, 3);
    let camp = add_abandoned_camp(&rules, &mut place, below);
    let before = place.clone();
    let rows = [released_man(camp, "fellers")];
    crate::worker_settlement::offer_flagged_returns(
        &rules,
        &mut place,
        PEASANT,
        &rows,
        1,
        &crate::FarmlandQuality::uniform(1000),
        0,
    )
    .unwrap();
    (rules, before, place)
}

/// On 1 April the building loses the units that are due, the levels of `order` first.
pub fn lose_units(rules: &Rules, place: &mut PlaceState, farm: usize, order: &[u32]) {
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let mut book = crate::contracts::ContractBook::default();
    structural_losses::settle_lost_units(
        rules,
        place,
        farm,
        Date {
            year: 768,
            month: 4,
            day: 1,
            hour: 12,
        },
        &prices,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut ledger,
        42,
        &mut book,
        Some(order),
    )
    .unwrap();
}
