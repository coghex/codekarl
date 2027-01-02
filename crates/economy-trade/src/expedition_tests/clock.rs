//! One hour of a game with trips. Tests of the crates above that wait for a trip take this file by path.

use std::collections::BTreeMap;

use ck_sim::Date;

use crate::fixtures::expeditions::hours;
use crate::{EconomyState, Rules, expedition, run_trade_hour, swap, trade};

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
        swap::run_noon_exchange(rules, state, &prices, &BTreeMap::new(), now).unwrap();
        for place in &mut state.places {
            trade::start_ready(rules, place, &mut state.trade, now, true).unwrap();
            trade::count_days_away(place);
        }
    }
    if date.hour == 18 {
        for place in &mut state.places {
            expedition::feed(rules, place, hours(date)).unwrap();
        }
    }
    run_trade_hour(rules, state, date).unwrap();
}
