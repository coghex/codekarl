//! Farms and camps with chosen levels, for the tests of the planner and of those who lose or take a job there.

use super::{
    add_building, good, own, place, prepare_test_people, rules_without_farm_upkeep, shipped,
    sync_levels, two_producers,
};
use crate::{BuildingState, BuildingType, PlaceState, Rules, staffed_production::definition};

/// An offer of nothing for each job of the building that has none.
pub fn test_offers(def: &BuildingType, building: &mut BuildingState) {
    for method in &def.methods {
        for job in &method.jobs {
            building.wage_offers.entry(job.id.clone()).or_insert(0);
        }
    }
}

/// A farm of `units` with one level of oats, staffed by fifty peasants.
pub fn staffed_farm(units: u32) -> (Rules, PlaceState) {
    let (rules, mut place) = two_producers(300, "oats");
    place.buildings.truncate(1);
    place.pops[0].workers = 50;
    place.pops[0].dependents = 10;
    place.buildings[0].units = units;
    let def = definition(&rules, &place.buildings[0]).unwrap().clone();
    test_offers(&def, &mut place.buildings[0]);
    (rules, place)
}

/// A farm with a level of each of `methods`, bone for years and `wood` loads, whose owners are warm.
pub fn boiler_farm(methods: &[&str], wood: u64) -> (Rules, PlaceState) {
    let rules = rules_without_farm_upkeep();
    let mut place = place(&rules, 1);
    let farm = add_building(&rules, &mut place, "farm", 1);
    own(&mut place, farm, 0, 1);
    let kind = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let building = &mut place.buildings[farm];
    building.method_levels.fill(0);
    // Room for a level of mixed farming and one beside it.
    building.units = 6;
    for id in methods {
        let method = kind.methods.iter().position(|method| method.id == *id);
        building.method_levels[method.unwrap()] = 1;
    }
    sync_levels(&rules, building);
    building.stock.fill(0);
    building.herds = vec![0; rules.herd_species.len()];
    building.herd_birth_carries = vec![0; rules.herd_species.len()];
    building.herd_death_carries = vec![0; rules.herd_species.len()];
    building.herd_grazing_sums = vec![0; rules.herd_species.len()];
    building.stock[good(&rules, "bone")] = 1_000_000;
    building.stock[good(&rules, "hardwood")] = wood;
    // Without tools a level is reckoned at half its work.
    building.stock[good(&rules, "iron_tools")] = 1000;
    prepare_test_people(&mut place);
    place.pops[0].consumption.comfort_milli = 0;
    place.pops[0].consumption.hearth_milli = 1_000_000_000;
    (rules, place)
}

/// A farm with these levels and room for one unit more, its owners and a household of labourers, and some grain.
pub fn mill_farm(rules: &Rules, levels: &[&str]) -> PlaceState {
    let mut place = place(rules, 2);
    for pop in &mut place.pops {
        pop.disease_state = crate::disease::DiseaseStates::default();
    }
    place.pops[1].kind = "labourer".into();
    let at = add_building(rules, &mut place, "farm", 1);
    assert_eq!(at, 0);
    let def = rules.building_def("farm").unwrap();
    let building = &mut place.buildings[at];
    building.method_levels = vec![0; def.methods.len()];
    for id in levels {
        let method = def.methods.iter().position(|item| item.id == *id);
        building.method_levels[method.unwrap()] += 1;
    }
    // One unit is free, so that the looks try new levels beside swaps.
    let sizes = def.methods.iter().zip(&building.method_levels);
    building.units = 1 + sizes.map(|(it, count)| it.size_units * count).sum::<u32>();
    building.herds = vec![0; rules.herd_species.len()];
    building.herd_birth_carries = vec![0; rules.herd_species.len()];
    building.herd_death_carries = vec![0; rules.herd_species.len()];
    for id in ["barley", "oats"] {
        building.stock[good(rules, id)] = 20;
    }
    for method in &def.methods {
        let offers = method.jobs.iter().map(|job| (job.id.clone(), 1000));
        building.wage_offers.extend(offers);
    }
    sync_levels(rules, building);
    own(&mut place, at, 0, 12);
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    prepare_test_people(&mut place);
    place
}

/// Give a pop so many workers more in a job of the place's first building.
pub fn hire_at_farm(place: &mut PlaceState, pop: usize, job: &str, count: u64) {
    let mut entry = place.buildings[0].employment[pop].clone();
    entry.sex_jobs.clear();
    *entry.jobs.entry(job.into()).or_default() += count;
    entry.workers += count;
    place.buildings[0].employment[pop] = entry.clone();
    place.pops[pop].employment[0] = entry;
    prepare_test_people(place);
}

/// The spec's 15-unit farm: one 5-unit mixed-farming level (record 0), `bees` 1-unit beekeeping levels (records 1..) and
/// room left unused. The last beekeeping record is paused when `paused` is set.
pub fn beekeepers_farm(bees: u32, paused: bool, units: u32) -> (Rules, PlaceState, usize) {
    let rules = shipped();
    let mut place = place(&rules, 2);
    for pop in &mut place.pops {
        pop.disease_state = crate::disease::DiseaseStates::default();
    }
    let farm = add_building(&rules, &mut place, "farm", 1);
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = |id: &str| def.methods.iter().position(|item| item.id == id).unwrap();
    place.buildings[farm].method_levels = vec![0; def.methods.len()];
    place.buildings[farm].method_levels[method("mixed_farming")] = 1;
    place.buildings[farm].method_levels[method("beekeeping")] = bees;
    place.buildings[farm].units = units;
    place.buildings[farm].condition.value = 90_000;
    place.buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 1000);
    sync_levels(&rules, &mut place.buildings[farm]);
    if paused {
        place.buildings[farm]
            .level_records
            .last_mut()
            .unwrap()
            .paused = true;
    }
    own(&mut place, farm, 0, 1);
    own(&mut place, farm, 1, 1);
    (rules, place, farm)
}
