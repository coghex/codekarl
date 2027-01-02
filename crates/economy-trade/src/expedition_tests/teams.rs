//! The living team of a cart that waits for a trip or is away on one (CK-882).

use super::*;

const CATTLE: usize = 0;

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
