//! Turf and wood stacked at their maker (CK-686).

#![expect(
    clippy::unwrap_used,
    reason = "test fixtures: a failure to build one is a failing test"
)]

use crate::{
    BuildingState, PlaceProductionLedger, PlaceState, Rules,
    fixtures::{self, good, sync_levels},
    pop_store_accepts, route_daily_raw,
};

/// The shipped rules, with a limit for turf of 50 loads for each level that cuts it.
pub fn stack_rules() -> Rules {
    let mut rules = fixtures::shipped();
    let peat = good(&rules, "peat");
    rules.goods[peat].pop_limit_milli = 37_500;
    rules
}

pub fn set_turf_levels(rules: &Rules, building: &mut BuildingState, levels: u32) {
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let turf = farm.methods.iter().position(|m| m.id == "turf_cutting");
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[turf.unwrap()] = levels;
    building.levels = levels;
    sync_levels(rules, building);
}

/// One household whose home is full of every fuel, and its farm with `levels` that cut turf.
pub fn turf_farm(rules: &Rules, levels: u32) -> (PlaceState, usize) {
    let mut place = fixtures::place(rules, 1);
    for id in ["peat", "hardwood", "brushwood"] {
        let good = good(rules, id);
        let pop = &mut place.pops[0];
        pop.stock[good] = pop_store_accepts(
            rules,
            pop.workers + pop.dependents,
            &pop.stock,
            good,
            u64::MAX,
        )
        .unwrap();
    }
    let farm = fixtures::add_building(rules, &mut place, "farm", levels);
    fixtures::own(&mut place, farm, 0, 1);
    set_turf_levels(rules, &mut place.buildings[farm], levels);
    (place, farm)
}

pub fn ledger(rules: &Rules, place: &PlaceState) -> PlaceProductionLedger {
    PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len())
}

/// Route a day's own output of `units` and return what was lost.
pub fn make(rules: &Rules, place: &mut PlaceState, farm: usize, good: usize, units: u64) -> u64 {
    let mut ledger = ledger(rules, place);
    let mut output = vec![0; rules.goods.len()];
    output[good] = units;
    route_daily_raw(
        rules,
        place,
        farm,
        &output,
        fixtures::noon(768, 8, 1),
        &mut ledger,
    )
    .unwrap();
    assert_eq!(place.counters.current.losses, ledger.lost[good]);
    ledger.lost[good]
}

pub fn made(place: &PlaceState, farm: usize, good: usize) -> u64 {
    let key = u32::try_from(good).unwrap();
    let make = &place.buildings[farm].monthly_make;
    make.get(&key).copied().unwrap_or(0)
}
