//! Homes that eat eels alone, and the farms that hold them (CK-810, CK-925).

use std::collections::BTreeMap;

use crate::{
    PlaceState, Rules,
    contracts::{ContractBook, EstateHold, PlaceEstateLocks, Resource},
    fixtures::{add_building, good, own},
    food_lots::PlaceFood,
    food_targets,
};

/// Rules where everybody eats eels alone, 100 kcal each and never bad.
pub fn eel_rules() -> (Rules, usize) {
    let mut rules = crate::fixtures::rules();
    let eels = good(&rules, "eels");
    rules.goods[eels].kcal = 100;
    rules.goods[eels].spoil_ppm = 0;
    let diet = BTreeMap::from([("eels".to_owned(), 1000)]);
    for profile in rules.diet_profiles.values_mut() {
        profile.clone_from(&diet);
    }
    (rules, eels)
}

/// A place whose homes have all they need of food in their opened stores.
pub fn eaters(rules: &Rules, food: usize, pops: usize) -> PlaceState {
    let mut place = crate::fixtures::place(rules, pops);
    for pop in 0..pops {
        place.pops[pop].kind = "peasant".into();
        lacks(rules, &mut place, pop, food, 0);
    }
    place
}

/// Opens so much food that a home still counts on exactly `kcal` more.
pub fn lacks(rules: &Rules, place: &mut PlaceState, pop: usize, food: usize, kcal: u64) {
    let (target, _) = food_targets::food_total(rules, place, pop).unwrap();
    place.pops[pop].consumption.pantry_kcal[food] = u64::try_from(target).unwrap() - kcal;
}

/// A farm with these owners by pop, holding `units` of a food.
pub fn farm(
    rules: &Rules,
    place: &mut PlaceState,
    owners: &[(usize, u64)],
    food: usize,
    units: u64,
) -> usize {
    let farm = add_building(rules, place, "farm", 100);
    for &(pop, people) in owners {
        own(place, farm, pop, people);
    }
    place.buildings[farm].stock[food] = units;
    farm
}

pub fn read(rules: &Rules, place: &PlaceState) -> PlaceFood {
    PlaceFood::now(rules, place, &place.prices_milli, None).unwrap()
}

/// An estate's hold on units in a building.
pub fn locked(place: &PlaceState, building: usize, food: usize, units: u64) -> PlaceEstateLocks {
    let hold = EstateHold {
        pop: place.pops[0].id,
        place: place.id.clone(),
        buildings: BTreeMap::from([(
            u32::try_from(building).unwrap(),
            BTreeMap::from([(Resource::Good(u32::try_from(food).unwrap()), units)]),
        )]),
        ..Default::default()
    };
    let mut book = ContractBook::default();
    book.estates.insert(7, hold);
    PlaceEstateLocks::snapshot(place, &book).unwrap()
}
