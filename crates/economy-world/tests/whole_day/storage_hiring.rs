//! The month's hiring in the stores that the opening builds.

use super::*;
use ck_economy::internal::hiring::{fill_monthly_hiring, hiring_cap};
use ck_economy_opening::internal::opening_storage;

#[test]
fn monthly_storage_hiring_fills_all_keeper_places_without_intake_cap() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    rules.hire_pm = 1;
    assert!(hiring_cap(3, rules.hire_pm).unwrap() < 3);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    let pop = &mut place.pops[0];
    pop.workers = 3;
    pop.dependents = 0;
    pop.cells = population::Population::default();
    pop.cells.men.adults = 3;
    pop.employment = vec![Employment::default()];
    let row = StorageStart {
        kind: "barn".into(),
        levels: 3,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    place.buildings = vec![opening_storage(&rules, &place.pops, &row, "fixture", 0).unwrap()];
    let named = BTreeMap::from([("fixture".into(), vec![population::Population::default()])]);
    let empty = BTreeMap::new();
    place_hiring::fill_places(
        &rules,
        &mut state,
        &place_hiring::FillInputs {
            named: &named,
            nearby: &empty,
            degree_hours: &BTreeMap::new(),
            placement: None,
        },
    )
    .unwrap();
    assert_eq!(
        state.places[0].buildings[0].employment[0]
            .jobs
            .get("keepers"),
        Some(&3)
    );
    rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == "peasant")
        .unwrap()
        .min_wage_pm = 1_000;
    let place = &mut state.places[0];
    place.prices_milli.fill(10_000);
    place.pops[0].consumption.necessities_pm = 1_000;
    place.pops[0].consumption.food_part_pm = 1_000;
    assert!(
        ck_economy_world::wages::pop_minimum_wage(
            &rules,
            &place.prices_milli,
            &place.pops[0],
            "peasant"
        )
        .unwrap()
            > 0
    );
    place.buildings[0].wage_offers.insert("keepers".into(), 0);
    let mut rival = place.buildings[0].clone();
    rival.employment = vec![Employment::default()];
    place.buildings.push(rival);
    place.pops[0].employment.push(Employment::default());
    fill_monthly_hiring(&rules, place).unwrap();
    assert_eq!(
        place.buildings[0].employment[0].jobs.get("keepers"),
        Some(&3)
    );
    let eligible = [true];
    let leave = [3];
    let named = [population::Population::default()];
    let quitters = place_hiring::quitters(
        &rules,
        place,
        &place_hiring::QuitterInputs {
            named: &named,
            destination_building: 1,
            destination_job: "keepers",
            offer: 50_000,
            leave: &leave,
            eligible: &eligible,
            pass: 1,
            pop_types: &[],
            placed: None,
        },
    )
    .unwrap();
    assert!(
        quitters.is_empty(),
        "keepers do not leave for a better offer"
    );
}

#[test]
fn abandoned_storage_prefers_a_returning_original_owner() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(2);
    place.pops[1].kind = "noble".into();
    for pop in &mut place.pops {
        pop.workers = 1;
        pop.dependents = 0;
        pop.cells = population::Population::default();
        pop.cells.men.adults = 1;
        pop.employment = vec![Employment::default()];
    }
    let row = StorageStart {
        kind: "barn".into(),
        levels: 1,
        owner_type: "noble".into(),
        method: "timber_wattle".into(),
    };
    place.buildings = vec![opening_storage(&rules, &place.pops, &row, "fixture", 0).unwrap()];
    place.buildings[0].abandoned = true;
    let named = BTreeMap::from([("fixture".into(), vec![population::Population::default(); 2])]);
    place_hiring::fill_places(
        &rules,
        &mut state,
        &place_hiring::FillInputs {
            named: &named,
            nearby: &BTreeMap::new(),
            degree_hours: &BTreeMap::new(),
            placement: None,
        },
    )
    .unwrap();
    let place = &state.places[0];
    assert_eq!(place.buildings[0].employment[0].workers, 0);
    assert_eq!(place.buildings[0].employment[1].workers, 1);
    assert!(!place.buildings[0].abandoned);
    assert_eq!(place.buildings[0].heir, None);
}

#[test]
fn abandoned_storage_hires_an_heir_who_keeps_it_when_original_type_returns() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].employment = vec![Employment::default()];
    let row = StorageStart {
        kind: "barn".into(),
        levels: 1,
        owner_type: "noble".into(),
        method: "timber_wattle".into(),
    };
    place.buildings = vec![opening_storage(&rules, &place.pops, &row, "fixture", 0).unwrap()];
    place.buildings[0].abandoned = true;
    let named = BTreeMap::from([("fixture".into(), vec![population::Population::default()])]);
    place_hiring::fill_places(
        &rules,
        &mut state,
        &place_hiring::FillInputs {
            named: &named,
            nearby: &BTreeMap::new(),
            degree_hours: &BTreeMap::new(),
            placement: None,
        },
    )
    .unwrap();
    let mut state = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    let place = &mut state.places[0];
    assert!(!place.buildings[0].abandoned);
    assert_eq!(place.buildings[0].heir, Some(0));
    let mut noble = place.pops[0].clone();
    noble.kind = "noble".into();
    noble.employment = vec![Employment::default()];
    place.pops.push(noble);
    place.buildings[0].employment.push(Employment::default());
    assert_eq!(resolve_owner_shares(place, 0).unwrap(), [1000, 0]);
}
