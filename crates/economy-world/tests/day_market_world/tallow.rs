//! Tests for tallow in a household: light and its class (CK-728), the comfort set-aside, the hearth's order and the start's forecast
//! (CK-724).

use ck_economy::fixtures::tallow_homes::household;
use ck_economy::fixtures::{flatten_pasture, good_at, shipped_rules};
use ck_economy::internal::consumption::TasteSnapshot;
use ck_economy::internal::opening::empty_storehouse_accounts;
use ck_economy::{EconomyState, Rules};
use ck_economy_market::internal::testing::{daily_market_orders, daily_market_orders_with_taste};
use ck_economy_world::fixtures::tallow_homes::noon;
use std::collections::BTreeMap;

/// One monk with a year's wood, his monastery holding this and his own account in a storehouse this. The lamps of the monastery have light
/// opened for more than a month, so its services take nothing (CK-801).
fn monk(rules: &Rules, monastery: &[(&str, u64)], account: &[(&str, u64)]) -> EconomyState {
    let mut state = household(rules, "clergy", 1, &[("hardwood", 100)]);
    let place = &mut state.places[0];
    let house = ck_economy::fixtures::add_building(rules, place, "monastery", 1);
    ck_economy::fixtures::own(place, house, 0, 1);
    place.buildings[house].stock.fill(0);
    place.buildings[house].recipe_state.church_light = 4000;
    for &(id, units) in monastery {
        place.buildings[house].stock[good_at(rules, id)] = units;
    }
    let store = ck_economy::fixtures::add_building(rules, place, "storehouse", 1);
    let mut accounts = empty_storehouse_accounts(rules, 1);
    place.buildings[store].stock.fill(0);
    for &(id, units) in account {
        accounts.pops[0][good_at(rules, id)] = units;
        place.buildings[store].stock[good_at(rules, id)] = units;
    }
    place.buildings[store].storehouse_accounts = Some(accounts);
    state
}

/// Tallow and wax at the monk's home, in his monastery, in his account and in the storehouse, what he orders of each, and what he
/// owes of light.
fn light(rules: &Rules, state: &EconomyState) -> ([[u64; 2]; 4], [u128; 2], u64) {
    let place = &state.places[0];
    let goods = ["tallow", "beeswax"].map(|id| good_at(rules, id));
    let store = &place.buildings[1];
    let account = &store.storehouse_accounts.as_ref().unwrap().pops[0];
    let stocks = [
        &place.pops[0].stock,
        &place.buildings[0].stock,
        account,
        &store.stock,
    ];
    let orders = daily_market_orders(rules, place).unwrap().buy_units;
    (
        stocks.map(|stock| goods.map(|good| stock[good])),
        goods.map(|good| orders[good]),
        place.pops[0].consumption.ticking_carries[goods[1]],
    )
}

#[test]
fn ck729_light_comes_home_from_the_account_first_and_then_from_the_buildings() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = monk(&rules, &[("tallow", 2)], &[("beeswax", 1)]);
    for owed in [8_000, 16_000] {
        noon(&rules, &mut state);
        let stocks = [[0, 1], [2, 0], [0, 0], [0, 0]];
        assert_eq!(light(&rules, &state), (stocks, [0, 0], owed));
    }
    // The day the pound is burned he holds none; the next both pounds of tallow come home.
    let wax = good_at(&rules, "beeswax");
    state.places[0].pops[0].consumption.ticking_carries[wax] = 4_992_000;
    noon(&rules, &mut state);
    let stocks = [[0, 0], [2, 0], [0, 0], [0, 0]];
    assert_eq!(light(&rules, &state).0, stocks);
    noon(&rules, &mut state);
    let stocks = [[2, 0], [0, 0], [0, 0], [0, 0]];
    assert_eq!(light(&rules, &state), (stocks, [0, 0], 8_000));
}

#[test]
fn ck729_a_monastery_fills_its_monks_store_and_a_peasant_fetches_no_light() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let held = [("tallow", 9), ("beeswax", 9)];
    let mut state = monk(&rules, &held, &[]);
    noon(&rules, &mut state);
    let (stocks, orders, _) = light(&rules, &state);
    assert_eq!((stocks[0], stocks[1], orders), ([2, 0], [7, 9], [0, 0]));
    let mut state = monk(&rules, &held, &[]);
    state.places[0].pops[0].kind = "peasant".into();
    noon(&rules, &mut state);
    assert_eq!(light(&rules, &state).0[0], [0, 0]);
}

/// The gaels' tastes, with only these light goods known.
fn knowing(
    rules: &Rules,
    known: &[&str],
) -> BTreeMap<String, Vec<ck_economy_consumption::culture_goods::CultureGood>> {
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let defaults = ck_economy_consumption::culture_goods::Defaults::default();
    let mut culture = ck_economy_consumption::culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &defaults,
    );
    for id in ["tallow", "beeswax"] {
        culture[good_at(rules, id)].known = known.contains(&id);
    }
    BTreeMap::from([("connachta".to_owned(), culture)])
}

#[test]
fn ck729_only_a_known_member_is_ordered_and_an_unknown_one_held_still_counts() {
    let rules = {
        let mut rules = shipped_rules();
        flatten_pasture(&mut rules);
        rules
    };
    let present = vec![true; rules.goods.len()];
    let goods = ["tallow", "beeswax"].map(|id| good_at(&rules, id));
    let orders = |known: &[&str], wax: u64| {
        let mut state = household(
            &rules,
            "clergy",
            1,
            &[("hardwood", 10_000), ("beeswax", wax)],
        );
        // Wax is the cheaper for its light, so knowledge alone keeps it from being ordered.
        state.places[0].prices_milli[goods[1]] = 100_000;
        let cultures = knowing(&rules, known);
        let taste = TasteSnapshot {
            cultures: &cultures,
            present: &present,
            latitude_e4: None,
        };
        let rows = daily_market_orders_with_taste(&rules, &state.places[0], Some(&taste)).unwrap();
        goods.map(|good| rows.buy_units[good])
    };
    assert_eq!(orders(&["tallow", "beeswax"], 0), [0, 1]);
    assert_eq!(orders(&["tallow"], 0), [2, 0]);
    assert_eq!(orders(&["tallow"], 1), [0, 0]);
    assert_eq!(orders(&[], 0), [0, 0]);
    // The culture's yearly want of a member does not rise by the class.
    let mut state = household(&rules, "clergy", 1000, &[("beeswax", 9)]);
    state.culture_goods = knowing(&rules, &["tallow"]);
    ck_economy_consumption::culture_goods::accrue_daily_wanted(&rules, &mut state, 0).unwrap();
    let entries = &state.culture_goods["connachta"];
    assert_eq!(goods.map(|good| entries[good].wanted_year), [0, 0]);
    assert!(entries[good_at(&rules, "ale")].wanted_year > 0);
    // What is held of an unknown member burns.
    state.culture_goods.clear();
    let ledger = noon(&rules, &mut state);
    assert_eq!(ledger.ticked[goods[1]], 1);
}
