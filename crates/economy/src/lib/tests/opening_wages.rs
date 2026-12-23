//! Tests for opening wages.

use super::*;

#[test]
fn opening_wage_is_per_weighted_share() {
    let mut rules = tiny_rules();
    rules.goods[0].base_price = 12;
    rules.buildings[0].methods[0].grows = true;
    rules.buildings[0].methods[0]
        .annual_output
        .insert("food".into(), 1200);
    rules.buildings[0].methods[0].jobs = vec![
        ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "manager".into(),
            places: 1,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1500,
            manager: true,
        },
        ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "worker".into(),
            places: 1,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1000,
            manager: false,
        },
    ];
    let data = tiny_start_data();
    let location = StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    let (state, _) = starting_state(&rules, &data, &[location], 11).unwrap();
    let farm = &state.places[0].buildings[0];
    assert_eq!(farm.employment[0].jobs.get("manager"), Some(&1));
    assert_eq!(farm.employment[0].jobs.get("worker"), Some(&1));
    let manager = farm.wage_offers["manager"];
    let worker = farm.wage_offers["worker"];
    assert!(worker > 0);
    assert!((i128::from(manager) * 2 - i128::from(worker) * 3).abs() <= 2);
}

#[test]
fn opening_offers_do_not_depend_on_starting_stock() {
    let mut rules = tiny_rules();
    rules.buildings[0].methods[0].grows = true;
    rules.buildings[0].methods[0]
        .annual_output
        .insert("food".into(), 1200);
    let data = tiny_start_data();
    let location = StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    let (without, _) = starting_state(&rules, &data, std::slice::from_ref(&location), 10).unwrap();
    let mut with = without.clone();
    with.places[0].buildings[0].stock[0] = 11;
    opening_operations::finish_wages(&rules, &mut with.places[0], &location, 1, 10).unwrap();
    assert_eq!(
        without.places[0].buildings[0].wage_offers,
        with.places[0].buildings[0].wage_offers
    );
    assert!(with.places[0].buildings[0].wage_offers["peasant_labour"] > 0);
}

#[test]
fn a_wrong_length_wage_history_is_a_named_refusal_and_rolls_back() {
    let mut rules = tiny_rules();
    rules.seasons.insert(
        "herd_births".to_owned(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    let location = StartLocation {
        id: "fort".to_owned(),
        kind: "ringfort".to_owned(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".to_owned(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".to_owned(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    let (mut state, _) = starting_state(&rules, &tiny_start_data(), &[location], 10).unwrap();
    state.places[0]
        .buildings
        .iter_mut()
        .find(|building| building.kind == "farm")
        .unwrap()
        .wage_history
        .pop();
    let before = state.clone();
    let error = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap_err();
    assert_eq!(error.entry, "places.fort.buildings.farm.wage_history");
    assert!(error.problem.contains("exactly 12"));
    assert_eq!(state, before, "a refused payday commits no state");
}

#[test]
fn paid_head_history_arrays_must_match_the_calendar_ring_length() {
    let rules = tiny_rules();
    let location = StartLocation {
        id: "fort".to_owned(),
        kind: "ringfort".to_owned(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".to_owned(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".to_owned(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    let (starting, _) = starting_state(&rules, &tiny_start_data(), &[location], 10).unwrap();
    for short_paid_years in [false, true] {
        let mut state = starting.clone();
        let farm = state.places[0]
            .buildings
            .iter_mut()
            .find(|building| building.kind == "farm")
            .unwrap();
        if short_paid_years {
            farm.paid_years.pop();
        } else {
            farm.paid_history.pop();
        }
        let before = state.clone();
        let error = run_closing_payday(
            &rules,
            &mut state,
            Date {
                year: 768,
                month: 1,
                day: 1,
                hour: 12,
            },
        )
        .unwrap_err();
        assert_eq!(error.entry, "places.fort.buildings.farm.wage_history");
        assert_eq!(state, before, "a refused payday commits no state");
    }
}

#[test]
fn an_offer_that_exceeds_u64_is_a_named_refusal_and_rolls_back() {
    let mut rules = tiny_rules();
    add_fixture_maintenance_goods(&mut rules);
    rules.buildings[0].methods[0]
        .annual_output
        .insert("food".to_owned(), 48);

    rules.seasons.insert(
        "food".to_owned(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    rules.seasons.insert(
        "herd_births".to_owned(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    let location = StartLocation {
        id: "fort".to_owned(),
        kind: "ringfort".to_owned(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".to_owned(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".to_owned(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    let (mut state, _) = starting_state(&rules, &tiny_start_data(), &[location], 10).unwrap();
    let place = &mut state.places[0];
    let farm = place
        .buildings
        .iter_mut()
        .find(|building| building.kind == "farm")
        .unwrap();
    farm.employment[0].workers = 1;
    farm.employment[0].jobs.insert("peasant_labour".into(), 1);
    farm.recipe_state
        .pantry_milli
        .insert("fixture_iron_tool".into(), 1000);
    place.prices_milli[0] = u64::MAX;
    let before = state.clone();
    let error = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap_err();
    assert_eq!(error.entry, "wages.offer");
    assert!(error.problem.contains("exceeds u64"));
    assert_eq!(state, before, "a refused payday commits no state");
}

#[test]
fn payday_uses_the_old_offer_before_committing_the_new_one() {
    let (mut rules, mut state) = daily_accounting_fixture();
    stock_daily_fixture_upkeep(&mut rules, &mut state);
    rules.goods[0].pop_limit_milli = 2_000_000;
    let mut def = rules.buildings[0].clone();
    def.id = "monastery".into();
    def.herds.clear();
    def.methods[0].grows = true;
    def.methods[0].annual_output = BTreeMap::from([("food".into(), 1200)]);
    rules.buildings.push(def);
    rules
        .housing_milli_per_unit
        .insert("monastery".into(), rules.housing_milli_per_unit["farm"]);
    rules
        .housing_class
        .insert("monastery".into(), rules.housing_class["farm"].clone());
    rules
        .footprint_m2_per_unit
        .insert("monastery".into(), rules.footprint_m2_per_unit["farm"]);
    rules
        .seasons
        .insert("food".into(), vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0]);
    rules.seasons.insert(
        "herd_births".into(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    let place = &mut state.places[0];
    for building in &mut place.buildings {
        building.fee_pending = vec![0; rules.goods.len()];
    }
    place.pops[0].workers = 100;
    place.pops[0].stock.fill(0);
    place.pops[1].kind = "clergy".into();
    let building = &mut place.buildings[1];
    building.kind = "monastery".into();
    building.herds.clear();
    building.herd_birth_carries.clear();
    building.herd_death_carries.clear();
    building.herd_grazing_sums.clear();
    building.stock.fill(0);
    building.stock[0] = 8; // Daily production has already funded this payday.
    let tools = good_at(&rules, "beeswax");
    building.stock[tools] = 100;
    building.wage_offers.insert("peasant_labour".into(), 8_000);
    building.employment = vec![
        Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
            workers: 1,
            labour: BTreeMap::new(),
        },
        Employment::default(),
    ];
    place.pops[0].employment[1] = building.employment[0].clone();
    place.pops[1].employment[1] = Employment::default();
    seed_test_worked_days(place, 31);
    run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 9,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let place = &state.places[0];
    assert_eq!(place.pops[0].stock[0], 8);
    assert_eq!(place.buildings[1].wage_offers["peasant_labour"], 4_000);
    assert!(place.buildings[1].wage_arrears.is_empty());
}
