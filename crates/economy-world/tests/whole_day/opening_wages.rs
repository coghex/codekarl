//! Whole days: opening wages.

use super::*;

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
