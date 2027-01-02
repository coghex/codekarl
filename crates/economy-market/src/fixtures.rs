//! Readings of the market that tests of several crates share. Hidden from the documentation: it is for tests only.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures: a failure to read one is a failing test"
)]

pub mod fuel_market;
pub mod herd_swaps;
pub mod own_shops;

#[cfg(test)]
pub use ck_economy_test_support::*;

use crate::{EconomyState, PlaceState, Rules, swap::pop_position};
#[cfg(not(test))]
use ck_economy::fixtures::good;

/// Compare cultured opening orders and moved member prices with the pre-culture baseline at every place.
pub fn assert_ck462_shipped_opening_parity(rules: &Rules, state: &EconomyState, now: u64) {
    let mut markets: Vec<_> = state
        .places
        .iter()
        .map(|place| place.market.clone())
        .collect();
    crate::good_market::advance_markets(rules, state, &mut markets, now).unwrap();
    for (place, market) in state.places.iter().zip(markets) {
        for pop in &place.pops {
            assert!(
                state.culture_goods[&pop.culture]
                    .iter()
                    .all(|entry| entry.known),
                "{}: {} knows every shipped good",
                place.id,
                pop.culture
            );
        }
        let present = market.day_presence(rules.goods.len()).unwrap();
        let taste = crate::TasteSnapshot {
            cultures: &state.culture_goods,
            present: &present,
            latitude_e4: None,
        };
        let baseline = crate::market_orders::daily_market_orders(rules, place).unwrap();
        let actual =
            crate::market_orders::daily_market_orders_with_taste(rules, place, Some(&taste))
                .unwrap();
        let mut moved = market.clone();
        crate::good_market::step_prices(rules, &mut moved, &actual).unwrap();
        for (&key, entry) in &market.0 {
            let index = usize::try_from(key).unwrap();
            assert_eq!(
                (actual.buy_units[index], actual.sell_units[index]),
                (baseline.buy_units[index], baseline.sell_units[index]),
                "{} / {} orders",
                place.id,
                rules.goods[index].id
            );
            let good = &rules.goods[index];
            let buy = crate::value_at_price(baseline.buy_units[index], entry.price_milli).unwrap();
            let sell =
                crate::value_at_price(baseline.sell_units[index], entry.price_milli).unwrap();
            let target = if buy == 0 && sell == 0 {
                entry.price_milli
            } else {
                crate::target_price(good.base_price, buy, sell, rules.price_k_pm).unwrap()
            };
            let mut carry = entry.drift_carry;
            let expected = crate::drift_value(
                i64::try_from(entry.price_milli).unwrap(),
                i64::try_from(target).unwrap(),
                100,
                1000,
                &mut carry,
                1,
                i64::try_from(good.base_price * 5000).unwrap(),
            )
            .unwrap();
            assert_eq!(
                moved.0[&key].price_milli,
                u64::try_from(expected).unwrap(),
                "{} / {} price",
                place.id,
                good.id
            );
        }
    }
}

/// What a home can part with of a good, and what it wants of it.
pub fn position(rules: &Rules, place: &PlaceState, pop: usize, id: &str) -> (u128, u128) {
    let found = pop_position(rules, place, pop, good(rules, id)).unwrap();
    (found.spare, found.want)
}
