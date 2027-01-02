//! Dispatch splitting, roster reload, map markers, noon turnarounds, and mid-trip saves.

use crate::expedition_leave::clock::tick;
use crate::first_noon_plan;
use ck_economy::DailyConsumptionLedger;
use ck_economy::fixtures::expeditions::{at, hours};
use ck_economy::fixtures::{PEASANT, herd_rules};
use ck_economy_consumption::fixtures::expeditions::two_places;
use ck_economy_trade::TradeOrders;

#[test]
fn everyone_away_has_no_household_burn_but_keeps_a_return_reserve() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let pop = &mut state.places[0].pops[PEASANT];
    pop.workers = 2;
    pop.dependents = 0;
    pop.cells = ck_economy::population::Population::default();
    pop.cells.men.adults = 2;
    pop.disease_state = ck_economy::disease::DiseaseStates::default();
    ck_economy::fixtures::seed_planning_cells(&mut state);
    let made = hours(at(10, 5));
    state
        .order_trade(&rules, 0, PEASANT, first_noon_plan(&rules, 6, 5), made)
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    let place = &mut state.places[0];
    let all_home =
        ck_economy_consumption::food_energy::all_home_burn(&rules, place, PEASANT).unwrap();
    assert!(all_home > 0);
    let reserve = ck_economy_consumption::food_energy::household_target(
        &rules.food_energy,
        0,
        all_home,
        &ck_economy_consumption::food_energy::FoodAhead::year(0),
    )
    .unwrap();
    assert_eq!(reserve, u128::from(all_home) * 60);
    let mut ledger = DailyConsumptionLedger::default();
    let mut allowances = vec![vec![0; rules.goods.len()]];
    let meal = ck_economy_consumption::food_energy::feed_noon(
        &rules,
        place,
        PEASANT,
        &[],
        &mut allowances,
        &ck_economy_consumption::food_energy::FoodAhead::year(0),
        530_000,
        1,
        &mut ledger,
    )
    .unwrap();
    assert_eq!((meal.sustainability, meal.realised), (None, 0));
    assert_eq!(place.pops[PEASANT].consumption.food_part_pm, 1_000);
    assert_eq!(
        ck_economy::births::held_factor(None),
        ck_sim::exact_ratio::ExactRatio::from(1_000)
    );
    for hour in 6..=16 {
        tick(&rules, &mut state, at(10, hour));
    }
    assert!(state.places[0].trade.expeditions.is_empty());
    let home =
        ck_economy_consumption::food_energy::household_burn(&rules, &state.places[0], PEASANT)
            .unwrap();
    assert!(home.cells.iter().any(|cell| cell.burn > 0));
}
