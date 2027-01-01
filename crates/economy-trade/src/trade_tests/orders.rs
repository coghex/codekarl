//! Games with carts ordered. The whole-day tests of `ck-economy-world` take this file by path.

use super::*;
use crate::fixtures::prepare_test_people;

/// A farm whose only worker builds the first of two hand-carts, on the 14th.
pub(crate) fn saved_trade_state() -> (Rules, EconomyState) {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    only_workers(&mut place, PEASANT, 1);
    let farm = farm_workers(&rules, &mut place, PEASANT, 1);
    activate_farm(&rules, &mut place, farm);
    farm_workers(&rules, &mut place, PEASANT, 0);
    place.pops[PEASANT].stock[wood(&rules)] = 4;
    prepare_test_people(&mut place);
    let mut state = state_of(place);
    for _ in 0..2 {
        state
            .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(14, 8)))
            .unwrap();
    }
    run_trade_hour(&rules, &mut state, at(14, 8)).unwrap();
    state.places[0]
        .trade
        .vehicles
        .push(Vehicle::given(&rules, (1, 0, 0), |_| true).unwrap());
    state.trade.vehicles = 1;
    trade::count_days_away(&mut state.places[0]);
    validate_trade_state(&rules, &state).unwrap();
    (rules, state)
}

/// How many of each household work in a job.
pub(crate) fn workers(place: &PlaceState, building: usize, job: &str) -> Vec<u64> {
    place.buildings[building]
        .employment
        .iter()
        .map(|entry| entry.jobs.get(job).copied().unwrap_or(0))
        .collect()
}
