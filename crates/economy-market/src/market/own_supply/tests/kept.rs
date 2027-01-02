//! CK-712: what a household's workshops still need of one another is not on offer.

use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::settle_the_rest;
use std::collections::BTreeMap;

use super::*;
use crate::budget::Destination;
use crate::fixtures::own_shops::{Shops, shops};

fn parts(rules: &Rules, place: &PlaceState) -> BuildingParts {
    BuildingParts::new_with(rules, place, &place.prices_milli, 0).unwrap()
}

/// Each household's part of a good in all buildings.
fn offered(parts: &BuildingParts, good: usize) -> Vec<u128> {
    let pops = parts.spare[0].len();
    let part = |pop: usize| parts.spare.iter().map(|building| building[pop][good]).sum();
    (0..pops).map(part).collect()
}

fn funded(rules: &Rules, place: &PlaceState) -> crate::budget::OrdersWithParts {
    let prices = &place.prices_milli;
    crate::budget::orders_with_views_and_parts(rules, place, place, prices, None, None, None, None)
        .unwrap()
}

/// What a workshop orders, by good.
fn orders(rules: &Rules, place: &PlaceState, shop: usize) -> BTreeMap<usize, u128> {
    let rows = funded(rules, place).funded.into_iter().flatten();
    rows.filter_map(|row| match row.destination {
        Destination::BuildingInput { building, good } if building == shop => {
            Some((good, row.units))
        }
        _ => None,
    })
    .collect()
}

#[test]
fn sacks_the_other_workshops_want_are_neither_offered_nor_ordered() {
    let shops = shops(1);
    let (rules, coal) = (&shops.rules, shops.coal);
    let wants = [shops.bloomery, shops.smithy].map(|shop| want(rules, &shops.place, shop, coal));
    assert!(wants.iter().sum::<u64>() > 784);
    assert_eq!(offered(&parts(rules, &shops.place), coal), [0]);
    let market = crate::daily_market_orders(rules, &shops.place).unwrap();
    assert_eq!((market.buy_units[coal], market.sell_units[coal]), (0, 0));
    let current = 10_500;
    let target = crate::market_prices::daily_price_target(rules, &rules.goods[coal], current, 0, 0);
    assert_eq!(target.unwrap(), current);

    // A household with no other workshop offers all of them, and its budget counts them.
    let mut alone = crate::fixtures::place(rules, 1);
    settle_the_rest(rules, &mut alone, &[]);
    let pile = full_shop(rules, &mut alone, "charcoal_pile", Some(PEASANT));
    let gain = |place: &PlaceState, pile: usize| {
        let budget = |sacks| {
            let mut place = place.clone();
            place.buildings[pile].stock[coal] = sacks;
            funded(rules, &place).budgets[PEASANT]
        };
        budget(784) - budget(0)
    };
    let worth = 784 * u128::from(rules.goods[coal].base_price) * 1000;
    assert_eq!(gain(&alone, pile), worth);
    assert_eq!(gain(&shops.place, shops.pile), 0);
    alone.buildings[pile].stock[coal] = 784;
    assert_eq!(offered(&parts(rules, &alone), coal), [784]);
}

#[test]
fn a_workshop_orders_only_what_its_owners_do_not_keep_for_it() {
    let Shops {
        rules,
        mut place,
        coal,
        pile,
        bloomery,
        ..
    } = shops(1);
    let ore = good(&rules, "bog_ore");
    place.buildings[bloomery].stock[ore] = 0;
    leave_room(&rules, &mut place, bloomery, coal, 6);
    let with_sacks = orders(&rules, &place, bloomery);
    place.buildings[pile].stock[coal] = 0;
    let mut without = orders(&rules, &place, bloomery);
    assert_eq!(without.remove(&coal), Some(6));
    assert!(without.values().any(|&units| units > 0));
    assert_eq!(with_sacks, without);
}

#[test]
fn ck716_a_look_counts_no_kept_sacks_on_offer() {
    let shops = shops(1);
    let (rules, coal) = (&shops.rules, shops.coal);
    let seen = |place: &PlaceState| {
        let snapshot =
            crate::swap::PlaceMarketSnapshot::new(rules, place, None, &PlaceEstateLocks::default())
                .unwrap();
        snapshot.households()[PEASANT].surplus[coal]
    };
    assert_eq!(seen(&shops.place), 0);
    let mut alone = crate::fixtures::place(rules, 1);
    settle_the_rest(rules, &mut alone, &[]);
    let pile = full_shop(rules, &mut alone, "charcoal_pile", Some(PEASANT));
    alone.buildings[pile].stock[coal] = 784;
    assert_eq!(seen(&alone), 784);
}
