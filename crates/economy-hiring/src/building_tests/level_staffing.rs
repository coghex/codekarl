//! Workers whose jobs their building has no room for any more.

use super::*;

#[test]
fn transfer_fills_existing_job_and_leaves_ineligible_workers_unemployed() {
    let (rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    place.pops[0].kind = "labourer".into();
    place.pops[1].kind = "noble".into();
    let count = place.buildings.len();
    for pop in &mut place.pops {
        pop.employment.resize(count, Employment::default());
    }
    let building = &mut place.buildings[0];
    building.method_levels = vec![2, 0];
    building.method_levels.resize(def.methods.len(), 0);
    for entry in &mut building.employment {
        entry.jobs.clear();
        entry.workers = 0;
    }
    building.employment[0].jobs =
        BTreeMap::from([("field_hands".into(), 5), ("fishermen".into(), 5)]);
    building.employment[0].workers = 10;
    building.employment[1].jobs.insert("fishermen".into(), 1);
    building.employment[1].workers = 1;
    trim_jobs(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        building,
        def,
        0,
    )
    .unwrap();
    assert_eq!(building.employment[0].jobs.get("field_hands"), Some(&10));
    assert_eq!(building.employment[1].workers, 0);
    assert_eq!(place.pops[1].employment[0].workers, 0);
}

#[test]
fn released_workers_skip_a_job_below_their_minimum() {
    let (mut rules, mut place) = fixture(100, "oats");
    rules
        .pop_types
        .iter_mut()
        .find(|pop| pop.id == "labourer")
        .unwrap()
        .min_wage_pm = 1000;
    place.pops[0].kind = "labourer".into();
    place.pops[0].workers = 10;
    place.pops[0].consumption.necessities_pm = 1000;
    place.pops[0].consumption.food_part_pm = 1000;
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    assert!(
        wages::pop_minimum_wage(&rules, &place.prices_milli, &place.pops[0], "labourer").unwrap()
            > 0
    );
    let def = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    let building = &mut place.buildings[0];
    building.method_levels = vec![2, 0];
    building.method_levels.resize(def.methods.len(), 0);
    for entry in &mut building.employment {
        entry.jobs.clear();
        entry.workers = 0;
    }
    building.employment[0].jobs =
        BTreeMap::from([("field_hands".into(), 5), ("fishermen".into(), 5)]);
    building.employment[0].workers = 10;
    building.wage_offers.insert("field_hands".into(), 0);
    // Another household owns it: an owner's workers would take the job (CK-700).
    building.heir = Some(1);
    place.pops[1].dependents = 1;
    trim_jobs(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        building,
        def,
        0,
    )
    .unwrap();
    assert_eq!(building.employment[0].jobs.get("field_hands"), Some(&5));
    assert_eq!(building.employment[0].workers, 5);
}

#[test]
fn released_fishermen_fill_new_field_hand_places() {
    let (rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    place.pops[0].kind = "labourer".into();
    let count = place.buildings.len();
    for pop in &mut place.pops {
        pop.employment.resize(count, Employment::default());
    }
    let building = &mut place.buildings[0];
    building.method_levels = vec![1, 0];
    building.method_levels.resize(def.methods.len(), 0);
    building.employment[0].jobs.clear();
    building.employment[0].jobs.insert("fishermen".into(), 5);
    building.employment[0].workers = 5;
    trim_jobs(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        building,
        def,
        0,
    )
    .unwrap();
    assert_eq!(building.employment[0].jobs.get("field_hands"), Some(&5));
    assert_eq!(building.employment[0].workers, 5);
}

#[test]
fn a_switch_releases_excess_job_workers_in_pop_order() {
    let (rules, mut place) = fixture(100, "oats");
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "monastery")
        .unwrap();
    let count = place.buildings.len();
    let building = &mut place.buildings[0];
    building.method_levels = vec![1, 0];
    building.method_levels.resize(definition.methods.len(), 0);
    for index in 0..2 {
        building.employment[index]
            .jobs
            .insert("field_hands".into(), 4);
        building.employment[index].workers = 4;
        place.pops[index]
            .employment
            .resize(count, Employment::default());
    }
    trim_jobs(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings[0],
        definition,
        0,
    )
    .unwrap();
    assert_eq!(place.buildings[0].employment[0].jobs["field_hands"], 2);
    assert_eq!(place.buildings[0].employment[1].jobs["field_hands"], 3);
    assert_eq!(place.pops[1].employment[0].jobs["field_hands"], 3);
}
