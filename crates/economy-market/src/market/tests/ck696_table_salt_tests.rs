//! CK-696: households wish for a year of table salt after their needs. Where a value is called "as before", it was taken from the code
//! without that wish.

use super::*;
use crate::budget::Destination;
use crate::fixtures::{place, rules, set_price};
use crate::food_plan::short_of_food;
use crate::swap_tests::{capacity, small};
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::{settle_the_rest, target};
use ck_economy_consumption::fixtures::{spare, want};

const SALT: &str = "sea_salt";
/// The goods of these tests, each at a price of 10.
const TRADED: [&str; 5] = ["oats", "barley", "herbs", SALT, "iron_tools"];

/// Peasants and monks, forty of each, who have a year of everything but no salt, in a place with a market whose farm lacks nothing.
fn fed() -> (Rules, PlaceState) {
    let mut rules = rules();
    for id in TRADED {
        let item = good(&rules, id);
        rules.goods[item].base_price = 10;
    }
    let mut place = place(&rules, 2);
    small(&mut place, 40);
    for id in TRADED {
        set_price(&rules, &mut place, id, 10);
    }
    capacity(&mut rules, &mut place, PEASANT, 1_000_000_000);
    settle_the_rest(&rules, &mut place, &[]);
    for pop in &mut place.pops {
        pop.stock[good(&rules, SALT)] = 0;
    }
    let day = PlaceDay::new_with(&rules, &place, &place.prices_milli, Vec::new()).unwrap();
    for row in day.book.funded.unwrap().iter().flatten() {
        if let Destination::BuildingInput { building, good } = row.destination {
            place.buildings[building].stock[good] += u64::try_from(row.units).unwrap();
        }
    }
    (rules, place)
}

/// The monks want these units for a cart they build.
fn monks_build_with(rules: &Rules, place: &mut PlaceState, id: &str, units: u64) {
    let mut needs = vec![0; rules.goods.len()];
    needs[good(rules, id)] = units;
    place.trade.jobs.push(crate::Job {
        number: 1,
        pop: u32::try_from(CLERGY).unwrap(),
        kind: crate::JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: needs,
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        conditions: crate::herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    });
}

fn group<'a>(rules: &'a Rules, place: &PlaceState) -> GroupMarket<'a> {
    let day = PlaceDay::new_with(rules, place, &place.prices_milli, Vec::new()).unwrap();
    let places = vec![place.clone()];
    GroupMarket::new(rules, 0, &[0], places, vec![day], vec![vec![false]])
}

/// What the peasants' stock gains (or loses) in the group's noon market, by good.
fn peasants_get(rules: &Rules, before: &PlaceState) -> Vec<(String, i64)> {
    let mut group = group(rules, before);
    group.share_out_again().unwrap();
    group.run().unwrap();
    let stock =
        |place: &PlaceState, item: usize| i64::try_from(place.pops[PEASANT].stock[item]).unwrap();
    (0..rules.goods.len())
        .map(|item| (item, stock(&group.places[0], item) - stock(before, item)))
        .filter(|&(_, change)| change != 0)
        .map(|(item, change)| (rules.goods[item].id.clone(), change))
        .collect()
}

fn moved(list: &[(&str, i64)]) -> Vec<(String, i64)> {
    list.iter()
        .map(|&(id, change)| (id.to_owned(), change))
        .collect()
}

/// The steps, units and paid units of the peasants' wishes for a good.
fn wishes(rules: &Rules, group: &GroupMarket<'_>, id: &str) -> Vec<(usize, u128, u128)> {
    group.days[0].book.funded.as_ref().unwrap()[PEASANT]
        .iter()
        .filter(|row| {
            matches!(row.destination, Destination::Household(item) if item == good(rules, id))
        })
        .map(|row| (row.tier, row.units, row.funded))
        .collect()
}

#[test]
fn ck696_a_fed_household_wishes_for_a_year_of_salt() {
    let (rules, mut place) = fed();
    let salt = good(&rules, SALT);
    let ids: Vec<_> = rules.goods.iter().map(|item| item.id.clone()).collect();
    let culture = crate::culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &crate::culture_goods::Defaults::default(),
    );
    let present = vec![false; rules.goods.len()];
    let foods = crate::live_food_targets(&rules, &place, CLERGY).unwrap();
    assert_eq!(foods[salt], 0);
    let check = |place: &PlaceState, wish: u128, want: u128, spare: u128| {
        let short = short_of_food(&rules, place, place, CLERGY).unwrap();
        let day = PlaceDay::new_with(&rules, place, &place.prices_milli, Vec::new()).unwrap();
        let position = day.book.raw_position(CLERGY, salt);
        assert_eq!(
            (day.book.target[CLERGY][salt], position.want, position.spare),
            (wish, want, spare)
        );
        let pop = &place.pops[CLERGY];
        let tasted =
            crate::live_comfort_targets_cultured(&rules, pop, &culture, &present, short).unwrap();
        assert_eq!(tasted[salt], wish);
        assert_eq!(
            crate::live_food_targets(&rules, place, CLERGY).unwrap(),
            foods
        );
    };
    for (held, want, spare) in [(0, 365, 0), (365, 0, 0), (400, 0, 35)] {
        place.pops[CLERGY].stock[salt] = held;
        check(&place, 365, want, spare);
    }
    for (item, stock) in rules.goods.iter().zip(&mut place.pops[CLERGY].stock) {
        if item.kcal > 0 {
            *stock = 0;
        }
    }
    check(&place, 0, 0, 400);
    let year = |people| crate::food_energy::table_salt_for_a_year(&rules.goods[salt], people);
    assert_eq!((year(3), year(0)), (28, 0));
}

#[test]
fn ck696_a_household_without_salt_buys_some() {
    let (rules, mut place) = fed();
    place.pops[CLERGY].stock[good(&rules, SALT)] = 500;
    want(&rules, &mut place, CLERGY, "oats", 20);
    spare(&rules, &mut place, PEASANT, "oats", 100);
    // Before, nothing changed hands. The monks still hold 486 pounds, more than their year's 365.
    assert_eq!(
        peasants_get(&rules, &place),
        moved(&[("oats", -20), (SALT, 14)])
    );
}

#[test]
fn ck696_salt_takes_nothing_from_a_need() {
    let (rules, base) = fed();
    // Half the needs can be paid: food, fuel and clothing are paid and bought as before, and salt is paid nothing.
    let mut place = base.clone();
    place.pops[PEASANT].stock[good(&rules, "barley")] = 0;
    want(&rules, &mut place, PEASANT, "oats", 60);
    place.pops[PEASANT].clothing_state.balance_tenths /= 2;
    let fuel = (0..rules.goods.len())
        .max_by_key(|&item| rules.goods[item].category_supplied("fuel", 1))
        .unwrap();
    place.pops[PEASANT].stock[fuel] /= 2;
    place.pops[PEASANT].stock[good(&rules, "iron_tools")] = 200;
    for id in ["oats", "barley"] {
        spare(&rules, &mut place, CLERGY, id, 2000);
    }
    place.pops[CLERGY].stock[good(&rules, SALT)] = 1000;
    monks_build_with(&rules, &mut place, "iron_tools", 200);
    let day = group(&rules, &place);
    assert_eq!(wishes(&rules, &day, "oats"), [(1, 60, 25)]);
    assert_eq!(wishes(&rules, &day, "barley"), [(0, 5, 5), (1, 63, 27)]);
    assert_eq!(wishes(&rules, &day, SALT), [(4, 45, 0), (5, 320, 0)]);
    let rows = &day.days[0].book.funded.as_ref().unwrap()[PEASANT];
    let paid = |to: &Destination| rows.iter().find(|row| row.destination == *to);
    assert_eq!(paid(&Destination::Clothing).unwrap().funded, 31_467);
    assert_eq!(paid(&Destination::Fuel).unwrap().funded, 62_934);
    assert_eq!(
        peasants_get(&rules, &place),
        moved(&[("oats", 60), ("barley", 22), ("iron_tools", -200)])
    );
    // Short of food, with nothing but salt to give: it gives all of it for the same grain as before.
    let mut place = base;
    for (item, stock) in rules.goods.iter().zip(&mut place.pops[PEASANT].stock) {
        if item.kcal > 0 {
            *stock = 0;
        }
    }
    place.pops[PEASANT].stock[good(&rules, SALT)] = 100;
    for id in ["oats", "barley"] {
        spare(&rules, &mut place, CLERGY, id, 2000);
    }
    monks_build_with(&rules, &mut place, SALT, 100);
    assert!(short_of_food(&rules, &place, &place, PEASANT).unwrap());
    assert_eq!(wishes(&rules, &group(&rules, &place), SALT), []);
    assert_eq!(
        peasants_get(&rules, &place),
        moved(&[("oats", 43), (SALT, -100)])
    );
}

#[test]
fn ck696_comforts_share_with_salt_only_where_there_is_salt() {
    let (rules, base) = fed();
    for salt in [1000, 0] {
        let mut place = base.clone();
        want(&rules, &mut place, PEASANT, "oats", 20);
        place.pops[PEASANT].stock[good(&rules, "herbs")] = 0;
        place.pops[PEASANT].stock[good(&rules, "iron_tools")] = 250;
        for id in ["oats", "herbs"] {
            spare(&rules, &mut place, CLERGY, id, 2000);
        }
        place.pops[CLERGY].stock[good(&rules, SALT)] = salt;
        monks_build_with(&rules, &mut place, "iron_tools", 250);
        assert_eq!(target(&rules, &place, PEASANT, "herbs"), 480);
        let mut day = group(&rules, &place);
        // The need is paid in full as before. In the first list, which makes the prices, the comfort gets less than its 180 before.
        assert_eq!(wishes(&rules, &day, "oats"), [(1, 20, 20)]);
        assert_eq!(wishes(&rules, &day, "herbs"), [(4, 60, 60), (5, 420, 76)]);
        assert_eq!(wishes(&rules, &day, SALT), [(4, 45, 45), (5, 320, 58)]);
        if salt == 0 {
            // Nobody offers salt: the second list pays the comfort as before, and the same goods change hands.
            day.share_out_again().unwrap();
            assert_eq!(wishes(&rules, &day, "oats"), [(1, 20, 20)]);
            assert_eq!(wishes(&rules, &day, "herbs"), [(4, 60, 60), (5, 420, 180)]);
            assert_eq!(
                peasants_get(&rules, &place),
                moved(&[("oats", 20), ("herbs", 84), ("iron_tools", -250)])
            );
        }
    }
}
