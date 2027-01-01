//! Tests for storage keeper pay.

use super::*;
use ck_sim::Canonical;

#[test]
fn keeper_claims_prorate_each_pop_then_split_and_omit_self_payment() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let state = shipped_production_fixture(&rules);
    let pops = &state.places[0].pops[..2];
    let row = StorageStart {
        kind: "barn".into(),
        levels: 2,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    let mut barn = opening_storage(&rules, pops, &row, "fixture", 0).unwrap();
    assert!(barn.employment[0].add_sex_job("keepers", population::Sex::Man, 1));
    assert!(barn.employment[1].add_sex_job("keepers", population::Sex::Man, 1));
    barn.wage_offers.insert("keepers".into(), 40_000);
    assert_eq!(
        storage_keeper_claims(&rules, &barn, &[750, 250], &[0, 0], 30).unwrap(),
        [vec![0, 30_000], vec![10_000, 0]]
    );
    assert_eq!(
        storage_keeper_claims(&rules, &barn, &[750, 250], &[0, 15], 30).unwrap(),
        [vec![0, 15_000], vec![10_000, 0]]
    );
    let worked = BTreeMap::from([
        ((9, 0, "keepers".to_owned()), 30_000_000),
        ((9, 1, "keepers".to_owned()), 15_000_000),
    ]);
    assert_eq!(
        storage_keeper_claims_with_days(&rules, &barn, &[750, 250], &[], 30, Some((9, &worked)))
            .unwrap(),
        [vec![0, 15_000], vec![10_000, 0]]
    );
    assert!(storage_keeper_claims(&rules, &barn, &[750, 251], &[], 30).is_err());
}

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
        wages::pop_minimum_wage(&rules, &place.prices_milli, &place.pops[0], "peasant").unwrap()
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
fn storage_keeper_offer_uses_highest_eligible_household_minimum() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(2);
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1_000)
        .collect();
    for (pop, food_part) in place.pops.iter_mut().zip([1_000, 500]) {
        pop.kind = "peasant".into();
        pop.consumption.food_part_pm = food_part;
    }
    let minima = place
        .pops
        .iter()
        .map(|pop| wages::pop_minimum_wage(&rules, &place.prices_milli, pop, &pop.kind).unwrap())
        .collect::<Vec<_>>();
    assert!(minima[0] > minima[1]);
    let expected = minima[0];
    let row = StorageStart {
        kind: "barn".into(),
        levels: 1,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    place.buildings = vec![opening_storage(&rules, &place.pops, &row, "test", 0).unwrap()];
    commit_wage_offers(
        &rules,
        place,
        None,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    assert_eq!(
        place.buildings[0].wage_offers.get("keepers"),
        Some(&expected)
    );
    place.buildings[0].abandoned = true;
    for pop in &mut place.pops {
        pop.workers = 0;
        pop.dependents = 0;
    }
    commit_wage_offers(
        &rules,
        place,
        None,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    assert_eq!(place.buildings[0].wage_offers.get("keepers"), Some(&0));
    let mut restored = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    validate_wage_state(&rules, &restored).unwrap();
    restored.places[0].buildings[0].wage_offers.clear();
    assert!(validate_wage_state(&rules, &restored).is_err());
}
