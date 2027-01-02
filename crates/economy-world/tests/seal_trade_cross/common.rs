//! One hour of a game with trips, over the trade of `ck-economy-trade`.

use std::collections::BTreeMap;

use ck_economy::internal::trade_tests::food_expedition;
use ck_economy_market::internal::testing::run_noon_exchange;
use ck_economy_trade::{internal::trade, run_trade_hour};
use ck_economy_world::fixtures::expeditions::hours;
use ck_economy_world::{EconomyState, Rules};
use ck_sim::Date;

/// One game hour as the scheduler runs it: at noon the economy's daily step first (the jobs' take, the exchange with the expeditions
/// that arrived by 11:00, the starts, the days away and the expeditions' eating), then the trade hour (11c.1).
pub(crate) fn tick(rules: &Rules, state: &mut EconomyState, date: Date) {
    if date.hour == 12 {
        let now = hours(date);
        let prices: Vec<Vec<u64>> = state
            .places
            .iter()
            .map(|p| p.prices_milli.clone())
            .collect();
        for (place, opening) in state.places.iter_mut().zip(&prices) {
            trade::take_waiting(rules, place, opening).unwrap();
        }
        run_noon_exchange(rules, state, &prices, &BTreeMap::new(), now).unwrap();
        for place in &mut state.places {
            trade::start_ready(rules, place, &mut state.trade, now, true).unwrap();
            trade::count_days_away(place);
        }
    }
    if date.hour == 18 {
        for place in &mut state.places {
            food_expedition::feed(rules, place, hours(date)).unwrap();
        }
    }
    run_trade_hour(rules, state, date).unwrap();
}
