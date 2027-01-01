//! The living team of a cart that waits for a trip or is away on one (CK-882).

use super::transfers_and_cargo::give_the_job_its_sheep;
use super::*;
use crate::grazing::{GrazingAccess, allot, feed};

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
    assert!(hungry.points < herd_condition::FULL && hungry.fed_pm == 0);
    give_the_job_its_sheep(&rules, &mut state, 1);
    // It leaves, stays at the market of the other place over a noon, and comes back.
    let mut markets = 0;
    for hour in 5..24 {
        if hour == 12 && !state.places[0].trade.expeditions.is_empty() {
            assert_eq!(trip_expedition(&state).phase, Phase::Waiting);
            markets += 1;
        }
        tick(&rules, &mut state, at(10, hour));
        assert_eq!(trade::in_harness(&state.places[0], CATTLE)[PEASANT], 1);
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
fn ck882_a_cart_taken_from_a_waiting_trip_leaves_its_cargo_and_a_game_that_loads() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let made = hours(at(10, 5));
    let mut plan = the_plan(&rules, 6, 5);
    plan.cargo[good(&rules, "sheep")] = 1;
    state.order_trade(&rules, 0, PEASANT, plan, made).unwrap();
    let barley = good(&rules, "barley");
    assert_eq!(state.places[0].trade.jobs[0].stock[barley], 10);
    // The trader's store is full, so the cargo has to stay with the job for a while.
    let home = &state.places[0].pops[PEASANT];
    let (cap, _) = pop_store_limits(&rules, home.workers + home.dependents, barley).unwrap();
    state.places[0].pops[PEASANT].stock[barley] = cap;
    let now = made + 7;
    let place = &mut state.places[0];
    let (parts, team) =
        trade_data::take_apart(&rules, place, 0, trade_data::Need::Fire, now).unwrap();
    assert_eq!(parts[good(&rules, "hardwood")], 3);
    trade_data::let_go(&rules, place, PEASANT, team, now).unwrap();
    trade_data::number_held(&mut state.places, &mut state.trade).unwrap();
    let trade = &state.places[0].trade;
    assert!(trade.vehicles.is_empty());
    assert_eq!(trade.jobs.len(), 2, "the cargo and the ox");
    assert_eq!(trade.jobs[0].given_up, Some(now));
    assert_eq!(trade.jobs[0].stock[barley], 10);
    assert_eq!(trade.offered(PEASANT, CATTLE), 1);
    fixtures::save_fixture_prices(&mut state);
    let bytes = state.to_bytes().unwrap();
    let loaded = EconomyState::from_bytes(&bytes).unwrap();
    validate_trade_state_at(&rules, &loaded, now + 1).unwrap();
    // With room again the cargo goes home.
    state.places[0].pops[PEASANT].stock[barley] = 0;
    run_trade_hour(&rules, &mut state, date_of(now + 1)).unwrap();
    assert_eq!(state.places[0].pops[PEASANT].stock[barley], 10);
}
