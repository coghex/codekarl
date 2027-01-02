//! Hunger thresholds, funded clothing and fuel exchange.

use ck_economy::fixtures::good;
use ck_economy::{EconomyState, OpeningPeasantReservations, SupperState, TradeCounters, Waters};
use ck_economy_market::fixtures::fuel_market::fuel_fixture;
use ck_economy_market::internal::testing::update_daily_prices;
use ck_economy_world::fixtures::meals::daily_consumption::run_daily_consumption_at_prices;
use std::collections::BTreeMap;

#[test]
fn a_month_without_fuel_offers_preserves_the_nonfuel_day() {
    let (rules, mut place, _) = fuel_fixture(2);
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    for pop in &mut place.pops {
        pop.consumption.hearth_milli = 0;
    }
    let mut without_fuel_trade = rules.clone();
    let fuel_goods: Vec<_> = ["hardwood", "peat"]
        .into_iter()
        .map(|id| good(&rules, id))
        .collect();
    for &good in &fuel_goods {
        without_fuel_trade.goods[good]
            .tags
            .retain(|tag| tag != "fuel");
    }
    let mut actual = EconomyState {
        supper: SupperState::default(),
        contracts: ck_economy::contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![place],
        trade: TradeCounters::default(),
    };
    let mut reference = actual.clone();
    for day in 2..=31 {
        let date = ck_economy::fixtures::noon(768, 1, day);
        for state in [&mut actual, &mut reference] {
            update_daily_prices(&rules, state).unwrap();
        }
        // Both see exactly the same orders and consumption; the reference exchange
        // treats the absent fuel goods as ordinary goods with no target or stock.
        ck_economy_market::internal::testing::run_daily_swaps(&rules, &mut actual).unwrap();
        ck_economy_market::internal::testing::run_daily_swaps(&without_fuel_trade, &mut reference)
            .unwrap();
        for state in [&mut actual, &mut reference] {
            let prices: Vec<_> = state
                .places
                .iter()
                .map(|p| p.prices_milli.clone())
                .collect();
            run_daily_consumption_at_prices(
                &rules,
                state,
                date,
                &prices,
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                None,
            )
            .unwrap();
        }
        let (a, b) = (&actual.places[0], &reference.places[0]);
        assert_eq!(a.pops, b.pops, "day {day}");
        assert_eq!(a.buildings, b.buildings, "day {day}");
        for i in 0..rules.goods.len() {
            if fuel_goods.contains(&i) {
                assert_eq!(
                    a.pops.iter().map(|p| p.stock[i]).sum::<u64>(),
                    0,
                    "day {day}"
                );
            } else {
                assert_eq!(a.prices_milli[i], b.prices_milli[i], "day {day}, good {i}");
            }
        }
    }
}
