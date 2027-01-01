//! Tests for population state.

use super::*;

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
