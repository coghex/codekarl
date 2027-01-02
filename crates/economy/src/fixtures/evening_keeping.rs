//! Farms whose fresh food is worked after supper (CK-792).

use std::collections::BTreeMap;

use super::{
    add_building, enrich, flatten_pasture, good, own, place, prepare_test_people, sync_levels,
};
use crate::{PlaceState, Rules};

pub mod room;

/// Everyone eats oats and lacks nothing by it, so that no home takes fresh food before the keeping work, and the first method of a farm yields a year of `raw`.
pub fn rules(raw: &str, a_year: u64) -> Rules {
    let mut rules = super::rules();
    flatten_pasture(&mut rules);
    for profile in rules.diet_profiles.values_mut() {
        *profile = BTreeMap::from([("oats".into(), 1000)]);
    }
    enrich(&mut rules, "oats");
    let method = method(&rules, "mixed_farming");
    let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    let method = &mut farm.unwrap().methods[method];
    method.producer = Some("peasant_labour".into());
    method.annual_output = BTreeMap::from([(raw.into(), a_year)]);
    method.made_by.clear();
    method.byproducts.clear();
    method.weight_byproducts.clear();
    rules
}

pub fn method(rules: &Rules, id: &str) -> usize {
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = farm.unwrap().methods.iter();
    methods.position(|method| method.id == id).unwrap()
}

pub fn farm(
    rules: &Rules,
    levels: &[(&str, u32)],
    hands: u64,
    stock: &[(&str, u64)],
) -> PlaceState {
    let mut place = place(rules, 1);
    // Enough for three months, so that the home does not draw the farm's fresh food for its store.
    place.pops[0].stock[good(rules, "oats")] = 5000;
    let farm = add_building(rules, &mut place, "farm", 1);
    own(&mut place, farm, 0, hands);
    let building = &mut place.buildings[farm];
    building.method_levels.fill(0);
    for &(id, count) in levels {
        building.method_levels[method(rules, id)] = count;
    }
    sync_levels(rules, building);
    for &(id, units) in stock {
        building.stock[good(rules, id)] = units;
    }
    prepare_test_people(&mut place);
    place
}
