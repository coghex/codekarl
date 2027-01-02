//! Places and rules that the tests of more than one crate share (from `bone_boiling.rs`).

use crate::contracts::ContractBook;
use crate::fixtures::{prepare_test_people, sync_levels};
use crate::fuel::after_homes;
use crate::{PlaceState, Rules, contracts, fixtures, fixtures as swap_tests, fuel};

pub fn method(rules: &Rules, id: &str) -> usize {
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = farm.unwrap().methods.iter();
    methods.position(|method| method.id == id).unwrap()
}

pub fn good(rules: &Rules, id: &str) -> usize {
    fixtures::good(rules, id)
}

/// A farm of one home with `levels` and `stock`, and the home warm for the year.
pub fn farm(rules: &Rules, levels: &[&str], stock: &[(&str, u64)]) -> PlaceState {
    let mut place = fixtures::place(rules, 1);
    let farm = swap_tests::add_building(rules, &mut place, "farm", 1);
    swap_tests::own(&mut place, farm, 0, 1);
    let building = &mut place.buildings[farm];
    building.method_levels.fill(0);
    for id in levels {
        building.method_levels[method(rules, id)] = 1;
    }
    sync_levels(rules, building);
    building.stock.fill(0);
    for &(id, units) in stock {
        building.stock[good(rules, id)] = units;
    }
    prepare_test_people(&mut place);
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.comfort_milli = 0;
    let line = month_of_heat(rules, &place, 0);
    place.pops[0].consumption.hearth_milli = line;
    place
}

/// The line of rule 2 for a home, in thousandths of heat.
pub fn month_of_heat(rules: &Rules, place: &PlaceState, pop: usize) -> u64 {
    let year = fuel::fuel_year_target(rules, place, &place.pops[pop]).unwrap();
    u64::try_from(year * u128::from(rules.fuel_near_pm) / 1000).unwrap()
}

pub const BOILER: [&str; 1] = ["bone_boiling"];

/// The morning's answer for the farm's work and look, with what the open estates of `book` lock.
pub fn asked_in_the_morning(rules: &Rules, place: &mut PlaceState, book: &ContractBook) {
    let locks = contracts::PlaceEstateLocks::snapshot(place, book).unwrap();
    let prices = place.prices_milli.clone();
    let asked = after_homes::to_ask(rules, place, &vec![true; place.buildings.len()]);
    after_homes::ask_in_the_morning(rules, place, &asked, &locks, 768, &prices).unwrap();
}

/// What the farm's look of the evening may burn, in thousandths by good.
pub fn for_the_look(rules: &Rules, place: &mut PlaceState, book: &ContractBook) -> Vec<u64> {
    let locks = contracts::PlaceEstateLocks::snapshot(place, book).unwrap();
    let prices = place.prices_milli.clone();
    after_homes::keep_for_the_looks(rules, place, &locks, 768, &prices).unwrap();
    let spare = after_homes::weighed(rules, place, 0, 768, &prices).unwrap();
    let left = spare
        .into_iter()
        .flat_map(|s| s.fuels)
        .map(|(_, held)| held.left);
    left.filter(|&left| left > 0).collect()
}
