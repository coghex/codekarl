//! Tests for population state.

use super::*;

#[test]
fn ck486_leave_fraction_survives_a_save_between_months() {
    let rules = fixtures::rules();
    let mut state = EconomyState {
        places: vec![fixtures::place(&rules, 1)],
        ..EconomyState::default()
    };
    let carry = &mut state.places[0].pops[0].leave_carry;
    assert_eq!(accrue_leave(10, 0, 50, carry).unwrap(), 0);
    let mut loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    let carry = &mut loaded.places[0].pops[0].leave_carry;
    assert_eq!(*carry, 500);
    assert_eq!(accrue_leave(10, 0, 50, carry).unwrap(), 1);
    assert_eq!(*carry, 0);
}

#[test]
fn ck456_aggregate_opening_operations_refuse_initialized_pops_even_when_empty() {
    let rules = fixtures::rules();
    let mut opening = EconomyState {
        places: vec![fixtures::place(&rules, 1)],
        ..EconomyState::default()
    };
    opening.begin_provisional_opening();
    opening.add_character_births("fixture", 0, 1).unwrap();
    assert!(
        opening.to_bytes().is_err(),
        "an unsplit opening cannot be saved"
    );
    assert!(opening.finish_provisional_opening().is_err());
    let pop = &mut opening.places[0].pops[0];
    pop.cells = population::Population::opening(pop.workers, pop.dependents, false);
    opening.finish_provisional_opening().unwrap();
    let reloaded = EconomyState::from_bytes(&opening.to_bytes().unwrap()).unwrap();
    assert!(!reloaded.provisional_opening);
    for empty in [false, true] {
        let mut place = fixtures::place(&rules, 1);
        if empty {
            place.pops[0].cells = population::Population::default();
            place.pops[0].workers = 0;
            place.pops[0].dependents = 0;
        }
        let mut state = EconomyState {
            places: vec![place],
            ..EconomyState::default()
        };
        let before = state.clone();
        let error = state.add_character_births("fixture", 0, 1).unwrap_err();
        assert_eq!(error.entry, "population.provisional_opening");
        let error = state
            .remove_character_head("fixture", 0, false)
            .unwrap_err();
        assert_eq!(error.entry, "population.provisional_opening");
        let error = state
            .move_character_head(("fixture", 0), ("fixture", 0), false)
            .unwrap_err();
        assert_eq!(error.entry, "population.provisional_opening");
        assert_eq!(state, before);
    }
}

#[test]
fn ck456_non_joint_daily_path_keeps_population_totals_equal_to_cells() {
    let rules = fixtures::rules();
    let mut state = EconomyState {
        places: vec![fixtures::home_place(&rules, "home", 40, 40)],
        ..EconomyState::default()
    };
    for month in 1..=12 {
        run_daily_economy(
            &rules,
            &mut state,
            Date {
                year: 768,
                month,
                day: 1,
                hour: 12,
            },
        )
        .unwrap();
        for place in &state.places {
            for pop in &place.pops {
                assert_eq!(
                    (pop.workers, pop.dependents),
                    (pop.cells.workers(), pop.cells.dependents()),
                    "month {month}, {}",
                    pop.kind
                );
            }
        }
    }
}

#[test]
fn pop_ids_follow_creation_order_and_survive_state_round_trip() {
    let rules = tiny_rules();
    let data = tiny_start_data();
    let locations = [StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts::default(),
    }];
    let (state, _) = starting_state(&rules, &data, &locations, 10).unwrap();
    let (again, _) = starting_state(&rules, &data, &locations, 10).unwrap();
    let ids: Vec<_> = state
        .places
        .iter()
        .flat_map(|place| place.pops.iter().map(|pop| pop.id))
        .collect();
    assert!(!ids.is_empty());
    assert_eq!(
        ids,
        (1..=ids.len() as u64)
            .map(ck_sim::pop_id)
            .collect::<Vec<_>>()
    );
    assert_eq!(state.next_pop_serial, ids.len() as u64 + 1);
    assert_eq!(state, again);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut input = Reader::new(&bytes);
    let mut loaded = EconomyState::decode(&mut input).unwrap();
    input.finish().unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded, state);
}

#[test]
fn saved_pop_retains_noninfectious_condition_memberships() {
    let rules = tiny_rules();
    let data = tiny_start_data();
    let locations = [StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts::default(),
    }];
    let (mut state, _) = starting_state(&rules, &data, &locations, 10).unwrap();
    let pop = &mut state.places[0].pops[0];
    let people = &pop.cells;
    let cells = std::array::from_fn(|i| {
        let sex = if i % 2 == 0 {
            population::Sex::Man
        } else {
            population::Sex::Woman
        };
        let life_stage = [
            population::Stage::Infant,
            population::Stage::Child,
            population::Stage::Adult,
            population::Stage::Disabled,
            population::Stage::Elder,
        ][i / 2];
        let count = people.cell_count(sex, life_stage);
        population::Memberships::new(count, vec![vec![count, 0]]).unwrap()
    });
    pop.condition_states =
        Some(conditions::ConditionStates::new(vec!["cancer".into()], cells).unwrap());
    let job = population::EmploymentJob {
        building: 0,
        job: "field".into(),
        count: 1,
    };
    assert_eq!(
        pop.employment_allocations[0].take(1, &[job]),
        Some(population::EmploymentChoice::Unemployed)
    );
    pop.cell_weights.grams = 10_124;
    pop.cell_weights.carry_kcal = -317;
    pop.cold_state.cover_pm = 400;
    pop.cold_state.cold_day = ck_sim::exact_ratio::ExactRatio::from_signed(7, 13);
    pop.clothing_state.condition_pm = 700;
    pop.clothing_state.balance_tenths = 123;
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut input = Reader::new(&bytes);
    let mut loaded = EconomyState::decode(&mut input).unwrap();
    input.finish().unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded, state);
}

#[test]
fn daily_consumption_updates_each_cell_weight_from_the_realised_meal() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.pops[0].employment.clear();
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    place.price_drift_carries = vec![0; rules.goods.len()];
    for pop in &mut place.pops {
        pop.consumption.pantry_kcal = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
        // The pop at 80% of the normal weight its genetics and height give.
        let normal = body::normal_g(&rules, &pop.genetics, &pop.cell_weights, 4).unwrap();
        pop.cell_weights.grams = normal * 4 / 5;
    }
    prepare_test_people(place);
    let feeding = food_energy::household_burn(&rules, place, 0).unwrap();
    let mut expected = place.pops[0].clone();
    run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 3,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let pop = &state.places[0].pops[0];
    food_energy::apply_weight(
        &rules,
        &mut expected,
        &feeding,
        pop.consumption.last_food_eaten,
    )
    .unwrap();
    assert_eq!(pop.cell_weights, expected.cell_weights);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    let tomorrow = Date {
        year: 768,
        month: 3,
        day: 3,
        hour: 12,
    };
    run_daily_economy(&rules, &mut state, tomorrow).unwrap();
    run_daily_economy(&rules, &mut loaded, tomorrow).unwrap();
    assert_eq!(loaded, state);
}

#[test]
fn newborns_enter_cells_and_conditions_while_stillbirths_only_count() {
    let rules = tiny_rules();
    let data = tiny_start_data();
    let locations = [StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts::default(),
    }];
    let (mut state, _) = starting_state(&rules, &data, &locations, 10).unwrap();
    let pop = &mut state.places[0].pops[0];
    let cells = std::array::from_fn(|index| {
        let sex = if index % 2 == 0 {
            population::Sex::Man
        } else {
            population::Sex::Woman
        };
        let life_stage = [
            population::Stage::Infant,
            population::Stage::Child,
            population::Stage::Adult,
            population::Stage::Disabled,
            population::Stage::Elder,
        ][index / 2];
        let count = pop.cells.cell_count(sex, life_stage);
        pop.disease_state.plague[index] = disease::PlagueCell::new(count, 0, 0, 0);
        population::Memberships::new(count, vec![vec![count, 0], vec![count, 0, 0, 0]]).unwrap()
    });
    let disease_cells = std::array::from_fn(|index| {
        disease::DiseaseCell::new(pop.disease_state.plague[index].susceptible, 0, 0)
    });
    pop.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    pop.condition_states = Some(
        conditions::ConditionStates::new(vec!["bleeder".into(), "pku_mark".into()], cells).unwrap(),
    );
    let before = pop.cells.men.infants;
    // The pop is at 80% of its normal weight; a birth changes neither the body nor the stores (CK-538 rule 11).
    let normal = body::normal_g(&rules, &pop.genetics, &pop.cell_weights, 4).unwrap();
    pop.cell_weights.grams = normal * 4 / 5;
    let body_before = pop.cell_weights.clone();
    let stores_before = pop.consumption.nutrients;
    let affected = std::collections::BTreeSet::from(["bleeder".into(), "phenylketonuria".into()]);
    assert!(births::commit_newborn(
        &mut state.places[0],
        0,
        population::Sex::Man,
        true,
        &affected
    ));
    let pop = &mut state.places[0].pops[0];
    assert_eq!(pop.cells.men.infants, before + 1);
    assert_eq!(pop.cell_weights, body_before);
    assert_eq!(pop.consumption.nutrients, stores_before);
    assert_eq!(pop.cells.men.marked_infants, 1);
    assert_eq!(pop.demography.current.births.men, 1);
    assert_eq!(
        pop.disease_state.diseases["smallpox"].cells[0].susceptible,
        before + 1
    );
    let rows = pop
        .condition_states
        .as_ref()
        .unwrap()
        .cell(0)
        .unwrap()
        .states()
        .collect::<Vec<_>>();
    assert_eq!(rows[0][1], 1);
    assert_eq!(rows[1][2], 1);
    let cells_before = pop.cells.clone();
    assert!(births::commit_stillbirth(pop, population::Sex::Woman));
    assert_eq!(pop.demography.current.stillbirths.women, 1);
    assert_eq!(pop.cells, cells_before);
    pop.dependents = u64::MAX;
    let before = state.places[0].clone();
    assert!(!births::commit_newborn(
        &mut state.places[0],
        0,
        population::Sex::Man,
        false,
        &affected
    ));
    assert_eq!(state.places[0], before);
}

#[test]
fn mixed_peasant_cultures_are_split_by_authored_per_mille_shares() {
    let mut rules = tiny_rules();
    rules.peoples.cultures.push(fixture_culture("mide_brega"));
    let mut data = tiny_start_data();
    let defaults = data
        .defaults
        .get_mut("ringfort")
        .unwrap()
        .get_mut("1")
        .unwrap();
    defaults.peasants = 20;
    defaults.clergy = 0;
    defaults.labourers = 0;
    data.places.get_mut("fort").unwrap().peasant_cultures_pm = Some(BTreeMap::from([
        ("connachta".to_owned(), 500),
        ("mide_brega".to_owned(), 500),
    ]));
    let (state, _) = starting_state(
        &rules,
        &data,
        &[StartLocation {
            id: "fort".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts::default(),
        }],
        10,
    )
    .unwrap();
    assert_eq!(
        state.places[0]
            .pops
            .iter()
            .map(|pop| {
                (
                    pop.kind.as_str(),
                    pop.culture.as_str(),
                    pop.workers,
                    pop.dependents,
                )
            })
            .collect::<Vec<_>>(),
        [
            ("peasant", "connachta", 6, 4),
            ("peasant", "mide_brega", 6, 4),
        ]
    );
}

#[test]
fn opening_pop_stores_life_stage_cells() {
    let rules = tiny_rules();
    let pop = make_pop(&rules, "peasant", "test", "test", 100).unwrap();
    assert_eq!(pop.cells.workers(), pop.workers);
    assert_eq!(pop.cells.dependents(), pop.dependents);
    assert!(pop.cells.valid());
}
