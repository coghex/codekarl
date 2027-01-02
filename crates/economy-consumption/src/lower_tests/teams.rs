//! The living teams of vehicles: what they count for, how a lost animal is replaced, and what a home in need does with them (CK-882).

use crate::fixtures::teams::{CATTLE, cold, food, hungry, saved, with_carts};
use crate::internal::testing::butcher_emergency;
use ck_economy::DailyConsumptionLedger;
use ck_economy::fixtures::expeditions::{at, hours, wood};
use ck_economy::fixtures::{CLERGY, THIRD, good, head, herd_rules, own};
use ck_economy::herd_condition::{Condition, FULL};
use ck_sim::GameTime;

#[test]
fn ck882_a_cold_home_burns_the_wood_of_one_cart_and_its_ox_feeds_it_in_the_evening() {
    let rules = herd_rules();
    let (mut state, farm) = with_carts(&rules, 2, 10);
    own(&mut state.places[0], farm, THIRD, 0);
    own(&mut state.places[0], farm, CLERGY, 1);
    let place = &mut state.places[0];
    place.now = GameTime::from_hours(hours(at(2, 12)));
    let warm = state.clone();
    let mut state = warm.clone();
    assert_eq!(
        cold(&rules, &mut state, 0).taken_apart,
        vec![0; rules.goods.len()]
    );
    assert_eq!(
        state.places[0].trade.vehicles.len(),
        2,
        "nothing is lacking"
    );
    let mut state = warm;
    let ledger = cold(&rules, &mut state, 1);
    assert_eq!(ledger.taken_apart[wood(&rules)], 3);
    assert_eq!(ledger.opened[wood(&rules)], 1, "one load is enough");
    let home = &state.places[0].pops[THIRD];
    assert_eq!(home.stock[wood(&rules)], 2);
    let burned = home.consumption.fuel_burned_month;
    assert_eq!(burned, home.consumption.fuel_need_month);
    assert_eq!(state.places[0].trade.offered(THIRD, CATTLE), 1, "alive");
    assert_eq!(state.places[0].trade.vehicles.len(), 1);
    // In the evening the loose ox goes before the other cart, once.
    let mut state = saved(&rules, &state);
    state.places[0].now = GameTime::from_hours(hours(at(2, 18)));
    hungry(&rules, &mut state, 1);
    let place = &state.places[0];
    assert_eq!(place.trade.offered(THIRD, CATTLE), 0);
    assert!(place.trade.jobs.is_empty() && place.trade.vehicles.len() == 1);
    hungry(&rules, &mut state, 0);
    assert_eq!(state.places[0].trade.vehicles.len(), 1);
}

#[test]
fn ck882_an_ox_set_free_joins_its_owners_herd_when_that_has_room() {
    let rules = herd_rules();
    let (mut state, farm) = with_carts(&rules, 1, 4);
    let thin = Condition {
        points: 500_000,
        ..Condition::default()
    };
    state.places[0].trade.vehicles[0]
        .conditions
        .set(CATTLE, thin);
    cold(&rules, &mut state, 1);
    let place = &state.places[0];
    assert!(place.trade.jobs.is_empty() && place.trade.vehicles.is_empty());
    assert_eq!(head(place, farm), 5);
    let conditions = &place.buildings[farm].recipe_state.conditions;
    assert_eq!(conditions.points(CATTLE), (4 * FULL + 500_000) / 5);
}

#[test]
fn ck882_an_away_cart_is_neither_taken_apart_nor_ordered_for_and_still_counts() {
    let rules = herd_rules();
    let (mut state, farm) = with_carts(&rules, 1, 0);
    own(&mut state.places[0], farm, THIRD, 0);
    // No trip at the place has it, as while a market holds the trip.
    state.places[0].trade.vehicles[0].free = false;
    assert_eq!(state.places[0].trade.at_home(), [false]);
    let same = state.places[0].trade.clone();
    cold(&rules, &mut state, 1);
    hungry(&rules, &mut state, 1);
    assert_eq!(state.places[0].trade, same);
    assert_eq!(
        ck_economy::internal::trade::trade_data::in_harness(&state.places[0], CATTLE)[THIRD],
        1
    );
}

#[test]
fn ck882_one_kcal_below_the_half_of_an_odd_burn_costs_an_ox_only_where_no_grain_is_marked() {
    for marked in [false, true] {
        let mut rules = herd_rules();
        if marked {
            let oats = good(&rules, "oats");
            rules.goods[oats].unmilled_kcal = std::mem::take(&mut rules.goods[oats].kcal);
        }
        let (mut state, farm) = with_carts(&rules, 1, 0);
        own(&mut state.places[0], farm, THIRD, 0);
        state.places[0].now = GameTime::from_hours(hours(at(2, 18)));
        let burn = 2 * u64::try_from(food(&rules, &state, THIRD)).unwrap() + 1;
        let need = u128::from(
            crate::internal::trade_tests::food_energy::last_resort::emergency_half(&rules, burn),
        );
        assert_eq!(need, u128::from(burn / 2) + u128::from(!marked));
        let mut ledger = DailyConsumptionLedger::place_totals(&rules);
        butcher_emergency(&rules, &mut state.places[0], THIRD, need, &mut ledger).unwrap();
        let carts = state.places[0].trade.vehicles.len();
        assert_eq!(carts, usize::from(marked));
    }
}
