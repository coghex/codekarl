//! Homes and buildings whose stores have room for a number of units (CK-661).

use super::{add_building, good, home_fuel::flat_rules, place, shipped_rules, small, storehouse};
use crate::{
    PlaceState, Rules, StorageIdentity, pop_store_limits, population, receipt_capacity_ml,
};

/// The shipped rules with one millilitre to a unit of grain, so room is a number of units. Peas fill stores and feed nobody.
pub fn unit_rules() -> Rules {
    let mut rules = shipped_rules();
    make_units(&mut rules, &["oats", "barley"]);
    rules
}

/// Give these goods one millilitre to a unit, and peas to fill stores with, which feed nobody.
fn make_units(rules: &mut Rules, goods: &[&str]) {
    for id in goods.iter().chain(&["peas_beans"]) {
        let index = good(rules, id);
        rules.goods[index].volume_ml = 1;
        rules.goods[index].stacked_outside = false;
        rules.goods[index].pop_limit_milli = 1_000_000_000;
    }
    let filler = good(rules, "peas_beans");
    rules.goods[filler].kcal = 0;
}

/// Fuel rules without heating, in which a load of hardwood takes one millilitre.
pub fn wood_rules() -> Rules {
    let mut rules = flat_rules();
    make_units(&mut rules, &["hardwood"]);
    rules
}

/// Single-person pops of these kinds with full personal stores.
pub fn full_pops(rules: &Rules, kinds: &[&str]) -> PlaceState {
    let mut place = place(rules, kinds.len());
    small(&mut place, 1);
    for (index, kind) in kinds.iter().enumerate() {
        place.pops[index].kind = (*kind).into();
        pop_room(rules, &mut place, index, 0);
    }
    place
}

/// Leave a pop's personal store room for `room` more units.
pub fn pop_room(rules: &Rules, place: &mut PlaceState, pop: usize, room: u64) {
    let filler = good(rules, "peas_beans");
    let pop = &mut place.pops[pop];
    let (_, capacity) = pop_store_limits(rules, pop.workers + pop.dependents, filler).unwrap();
    pop.stock[filler] = 0;
    let held = pop.stock.iter().sum::<u64>();
    pop.stock[filler] = u64::try_from(capacity).unwrap() - held - room;
}

/// A building of one working level that `owner` holds alone, with room for `room` units.
pub fn owned(rules: &Rules, place: &mut PlaceState, kind: &str, owner: u32, room: u64) -> usize {
    let index = add_building(rules, place, kind, 1);
    let building = &mut place.buildings[index];
    building.heir = Some(owner);
    if matches!(kind, "barn" | "granary") {
        building.storage = Some(StorageIdentity {
            owner_type: "peasant".into(),
        });
        assert!(building.employment[0].add_sex_job("keepers", population::Sex::Man, 1));
    } else {
        building.method_levels[0] = 1;
    }
    building_room(rules, place, index, room);
    index
}

pub fn building_room(rules: &Rules, place: &mut PlaceState, index: usize, room: u64) {
    let filler = good(rules, "peas_beans");
    let building = &mut place.buildings[index];
    building.stock[filler] = u64::try_from(receipt_capacity_ml(rules, building).unwrap()).unwrap()
        - building.stock.iter().sum::<u64>()
        + building.stock[filler]
        - room;
}

/// A storehouse that `owner` holds alone, with room for `room` units of grain.
pub fn owned_house(rules: &Rules, place: &mut PlaceState, owner: u32, room: u64) -> usize {
    let filler = good(rules, "peas_beans");
    let house = storehouse(rules, place);
    let building = &mut place.buildings[house];
    building.heir = Some(owner);
    building.stock[filler] = 36_000_000 - room;
    building.storehouse_accounts.as_mut().unwrap().communal[filler] = 36_000_000 - room;
    house
}

pub fn account_units(place: &PlaceState, house: usize, pop: usize, good: usize) -> u64 {
    let accounts = place.buildings[house].storehouse_accounts.as_ref();
    accounts.unwrap().pops[pop][good]
}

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
    let mut ledger = crate::PlaceProductionLedger::new("fixture", rules.goods.len(), 0);
    crate::settle_overflow_credited(
        rules,
        &crate::food_plan::AlmsDay::default(),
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

/// A lot of food without credit.
pub fn plain(units: u64) -> crate::food_credit::CreditLot {
    crate::food_credit::CreditLot::new(units, 0).unwrap()
}
