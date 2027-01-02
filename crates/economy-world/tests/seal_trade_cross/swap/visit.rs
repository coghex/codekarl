//! Visiting traders, funded books and market positions.

use std::collections::BTreeMap;

use ck_economy_market::internal::testing::{NoonFlow, NoonPlace, noon_visits, run_noon_exchange};

use crate::TradeOrders as _;
use crate::common::tick;
use crate::expedition_tests::{at, hours, the_plan};
use crate::swap_tests::{PEASANT, good, herd_rules};
use ck_economy_consumption::fixtures::expeditions::two_places;
use ck_economy_consumption::fixtures::spare;

#[test]
fn ck462_visitor_introduces_a_trial_comfort_good_to_the_price_step_and_exchange() {
    let mut rules = herd_rules();
    // The cultural-trial witness uses fish as a keeping payment good.
    let fish = good(&rules, "white_fish");
    rules.goods[fish].spoil_ppm = 0;
    rules.goods[fish].kcal = 1320;
    rules.goods[fish].base_price = 30;
    let mut state = two_places(&mut rules);
    let herbs = good(&rules, "herbs");
    let fish = good(&rules, "white_fish");
    state
        .order_trade(&rules, 0, PEASANT, the_plan(&rules, 6, 5), hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    state.places[1].buildings.clear();
    for pop in &mut state.places[1].pops {
        pop.employment.clear();
    }
    crate::swap_tests::capacity(&mut rules, &mut state.places[1], 1, 10_000_000);
    for pop in &mut state.places[1].pops {
        pop.stock[herbs] = 0;
        pop.consumption.pantry_kcal[herbs] = 0;
    }
    spare(&rules, &mut state.places[1], 1, "white_fish", 1000);
    let culture = state.places[1].pops[1].culture.clone();
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut entries = crate::culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &crate::culture_goods::Defaults::default(),
    );
    entries[herbs].known = false;
    state.culture_goods.insert(culture.clone(), entries);
    let trip = &mut state.places[0].trade.expeditions[0];
    trip.cargo[herbs] = 1000;
    trip.plan.wanted[fish] = 1000;
    let now = hours(at(10, 12));
    let mut markets: Vec<_> = state
        .places
        .iter()
        .map(|place| place.market.clone())
        .collect();
    ck_economy_market::internal::good_market::advance_markets(&rules, &state, &mut markets, now)
        .unwrap();
    for (place, market) in state.places.iter_mut().zip(markets) {
        place.market = market;
    }
    let base = rules.goods[herbs].base_price * 1000;
    assert_eq!(
        state.places[1].market.0[&u32::try_from(herbs).unwrap()].price_milli,
        base
    );
    let opening: Vec<_> = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect();
    crate::update_daily_prices_at(&rules, &mut state, now, &std::collections::BTreeMap::new())
        .unwrap();
    let orders = state.places[1].last_market_orders.as_ref().unwrap();
    assert!(orders.buy_units[herbs] > 0);
    assert_eq!(
        orders.sell_units[herbs], 0,
        "visitors do not sell in the price step"
    );
    assert!(state.places[1].prices_milli[herbs] > base);
    run_noon_exchange(&rules, &mut state, &opening, &BTreeMap::new(), now).unwrap();
    assert_eq!(
        state.places[0].trade.expeditions[0].phase,
        crate::Phase::Waiting
    );
    assert!(
        state.places[0].trade.expeditions[0].received[fish] > 0,
        "the visitor was paid"
    );
    assert!(state.places[1].pops.iter().any(|pop| pop.stock[herbs] > 0));
    crate::run_daily_consumption(&rules, &mut state, at(10, 12)).unwrap();
    assert!(state.culture_goods[&culture][herbs].used_year > 0);
}

#[test]
fn visitor_gives_unsold_food_to_a_resident_with_no_surplus() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let fish = good(&rules, "white_fish");
    state
        .order_trade(&rules, 0, PEASANT, the_plan(&rules, 6, 5), hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let mut visits = noon_visits(&rules, &mut state, hours(at(10, 12))).unwrap();
    let place = &mut state.places[1];
    place.buildings.clear();
    for pop in &mut place.pops {
        pop.stock.fill(0);
    }
    assert_eq!(visits[1].len(), 1);
    visits[1][0].cargo_mut().fill(0);
    visits[1][0].cargo_mut()[fish] = 1_000_000;
    let opening = place.prices_milli.clone();
    let mut day = NoonPlace::new(&rules, place, &opening, std::mem::take(&mut visits[1])).unwrap();
    assert_eq!(day.want(0, fish), 0, "no surplus means no buy order");
    assert!(day.raw_want(0, fish) > 0);
    let mut flow = NoonFlow::new(rules.goods.len());
    let returned = day.finish_visitors(&rules, place, &mut flow, 12).unwrap();
    assert!(returned[0].trip().cargo[fish] < 1_000_000);
    assert!(place.pops[0].stock[fish] > 0, "unsold food was given free");
}
