//! Animals of carts that are fed at home, and those of a cart that is being built.

use crate::expedition_leave::clock::tick;
use ck_economy::internal::trade::trade_data::in_harness;
use ck_economy::{EconomyState, Phase, Rules, Vehicle};
use ck_economy_consumption::fixtures::expeditions::two_places;
use ck_economy_herds_upkeep::grazing::GrazingAccess;
use ck_economy_herds_upkeep::herd_condition::{Condition, FULL, Fed};
use ck_economy_herds_upkeep::internal::trade_tests::grazing::{allot, feed};
use ck_economy_trade::{
    TradeOrders, run_trade_hour, validate_trade_state, validate_trade_state_at,
};
use ck_economy_world::fixtures::expeditions::{
    at, give_the_job_its_sheep, hours, state_of, the_plan, trip_expedition, wood,
};
use ck_economy_world::fixtures::{PEASANT, good, herd_rules, place};
use ck_sim::Date;

const CATTLE: usize = 0;

fn team(state: &EconomyState) -> &Vehicle {
    &state.places[0].trade.vehicles[0]
}

/// The noon's feeding at home on no ground at all.
fn feed_home(rules: &Rules, state: &mut EconomyState, date: Date) {
    let place = &mut state.places[0];
    let grass = allot(rules, place, date, GrazingAccess::all_open()).unwrap();
    feed(rules, place, &grass, date).unwrap();
}

#[test]
fn ck882_a_waiting_cart_is_fed_at_home_and_one_away_only_counts_until_it_is_back() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let made = hours(at(9, 11));
    let mut plan = the_plan(&rules, 6, 5);
    plan.cargo[good(&rules, "sheep")] = 1;
    state.order_trade(&rules, 0, PEASANT, plan, made).unwrap();
    assert!(!team(&state).free);
    assert_eq!(state.places[0].trade.at_home(), [true], "it waits");
    feed_home(&rules, &mut state, at(9, 12));
    let hungry = team(&state).conditions.of(CATTLE);
    assert!(hungry.points < FULL && hungry.fed_pm == 0);
    give_the_job_its_sheep(&rules, &mut state, 1);
    // It leaves, stays at the market of the other place over a noon, and comes back.
    let mut markets = 0;
    for hour in 5..24 {
        if hour == 12 && !state.places[0].trade.expeditions.is_empty() {
            assert_eq!(trip_expedition(&state).phase, Phase::Waiting);
            markets += 1;
        }
        tick(&rules, &mut state, at(10, hour));
        assert_eq!(in_harness(&state.places[0], CATTLE)[PEASANT], 1);
        if hour == 12 {
            feed_home(&rules, &mut state, at(10, 12));
            assert_eq!(state.places[0].trade.at_home(), [false]);
            assert_eq!(team(&state).conditions.of(CATTLE), hungry, "not at home");
            validate_trade_state(&rules, &state).unwrap();
        }
    }
    assert_eq!(markets, 1);
    assert!(state.places[0].trade.expeditions.is_empty() && team(&state).free);
    let back = team(&state).conditions.of(CATTLE);
    assert!(back.new_here && back.points == hungry.points);
    validate_trade_state_at(&rules, &state, hours(at(11, 0))).unwrap();
    feed_home(&rules, &mut state, at(11, 12));
    assert!(team(&state).conditions.points(CATTLE) < hungry.points);
}

#[test]
fn ck886_a_build_whose_animal_starves_stops_and_waits_for_another() {
    let rules = herd_rules();
    let mut state = state_of(place(&rules, 3));
    state.places[0].pops[PEASANT].stock[wood(&rules)] = 2;
    let now = hours(at(10, 5));
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", now)
        .unwrap();
    // The cart is to be drawn by one ox, which has all but starved.
    let job = &mut state.places[0].trade.jobs[0];
    (job.need_animals[0], job.animals[0]) = (1, 1);
    job.conditions.set(
        0,
        Condition {
            points: 10_000,
            ..Default::default()
        },
    );
    run_trade_hour(&rules, &mut state, at(10, 5)).unwrap();
    assert!(state.places[0].trade.jobs[0].hands.is_some());
    assert_eq!(state.places[0].trade.held(PEASANT), 1);
    let noon = at(10, 12);
    let access = GrazingAccess::all_open();
    let grass = allot(&rules, &state.places[0], noon, access).unwrap();
    let hunger = feed(&rules, &mut state.places[0], &grass, noon).unwrap();
    // It is counted apart from those of the herds.
    assert_eq!((hunger.held[0], hunger.starved[0]), (1, 0));
    run_trade_hour(&rules, &mut state, noon).unwrap();
    let place = &state.places[0];
    assert!(place.trade.vehicles.is_empty());
    assert!(place.trade.jobs[0].hands.is_none());
    assert_eq!(place.trade.jobs[0].animal_lack(0), 1);
    assert_eq!(place.trade.held(PEASANT), 0);
    assert!(
        place.trade.jobs[0]
            .conditions
            .valid(&place.trade.jobs[0].animals, Fed::Home(7_680_310))
    );
}
