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
fn opening_pop_stores_life_stage_cells() {
    let rules = tiny_rules();
    let pop = make_pop(&rules, "peasant", "test", "test", 100).unwrap();
    assert_eq!(pop.cells.workers(), pop.workers);
    assert_eq!(pop.cells.dependents(), pop.dependents);
    assert!(pop.cells.valid());
}
