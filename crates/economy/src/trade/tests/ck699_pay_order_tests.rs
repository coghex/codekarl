//! CK-699: a hired hand is paid in what its household needs first.

use super::wage_goods_with_locks;
use crate::contracts::PlaceEstateLocks;
use crate::expedition_tests::{at, hours, the_plan, tick, two_places};
use crate::fixtures::{
    CLERGY, PEASANT, THIRD, good, herd_rules, place, rules, set_price, settle_the_rest, want,
};
use crate::swap::{FOOD_DAYS_KEPT, short_of_food};
use crate::swap_tests::{account, storehouse};
use crate::{PlaceState, Rules};

/// The good that pays the monks a wage of one unit from a trader who holds these goods, ten of each.
fn paid_from(rules: &Rules, place: &PlaceState, held: &[&str]) -> Option<String> {
    let mut place = place.clone();
    place.pops[PEASANT].stock.fill(0);
    for id in held {
        place.pops[PEASANT].stock[good(rules, id)] = 10;
    }
    let locks = PlaceEstateLocks::default();
    wage_goods_with_locks(rules, &place, PEASANT, CLERGY, 1, &locks)
        .unwrap()
        .map(|(item, units)| {
            assert_eq!(units, 1);
            rules.goods[item].id.clone()
        })
}

/// Monks with nothing to eat who lack 20 bushels of a very filling oats and 300 units of herbs.
fn hungry_monks() -> (Rules, PlaceState) {
    let mut rules = rules();
    let herbs = good(&rules, "herbs");
    assert_eq!(rules.goods[herbs].kcal, 0);
    let mut place = place(&rules, 2);
    let oats = good(&rules, "oats");
    let target = crate::fixtures::target(&rules, &place, CLERGY, "oats");
    rules.goods[oats].kcal *= target.div_ceil(20);
    settle_the_rest(&rules, &mut place, &[]);
    for (index, item) in rules.goods.iter().enumerate() {
        if item.kcal > 0 {
            place.pops[CLERGY].stock[index] = 0;
        }
    }
    want(&rules, &mut place, CLERGY, "herbs", 300);
    let lack = crate::fixtures::target(&rules, &place, CLERGY, "oats");
    assert!((1..=20).contains(&lack), "{lack}");
    assert!(short_of_food(&rules, &place, &place, CLERGY).unwrap());
    (rules, place)
}

#[test]
fn ck699_a_household_short_of_food_is_paid_in_food() {
    let (rules, place) = hungry_monks();
    let paid = |held: &[&str]| paid_from(&rules, &place, held);
    assert_eq!(paid(&["oats", "herbs"]).unwrap(), "oats");
    // Nothing that could pay before is lost: the comfort alone, or a food that it does not lack.
    assert_eq!(paid(&["herbs"]).unwrap(), "herbs");
    assert_eq!(
        crate::fixtures::target(&rules, &place, CLERGY, "beef"),
        0,
        "beef is no part of the monks' food"
    );
    assert_eq!(paid(&["beef"]).unwrap(), "beef");
    assert_eq!(paid(&["herbs", "beef"]).unwrap(), "beef");
    // Salt is no wish of the hungry, so it pays them no more than it did (CK-696).
    assert_eq!(paid(&["sea_salt", "oats"]).unwrap(), "oats");
    assert_eq!(paid(&["sea_salt"]), None);
}

#[test]
fn ck699_needs_come_before_comforts_and_the_greater_worth_first() {
    let rules = rules();
    let mut place = place(&rules, 2);
    settle_the_rest(&rules, &mut place, &[]);
    for (id, price, units) in [("oats", 100, 20), ("barley", 10, 50), ("herbs", 50, 300)] {
        set_price(&rules, &mut place, id, price);
        want(&rules, &mut place, CLERGY, id, units);
    }
    assert!(!short_of_food(&rules, &place, &place, CLERGY).unwrap());
    let paid = |held: &[&str]| paid_from(&rules, &place, held).unwrap();
    assert_eq!(paid(&["oats", "barley", "herbs"]), "oats");
    assert_eq!(paid(&["barley", "herbs"]), "barley");
    assert_eq!(paid(&["herbs"]), "herbs");
}

#[test]
fn ck699_a_trip_with_two_hired_households_still_leaves() {
    let mut rules = herd_rules();
    let (oats, herbs) = (good(&rules, "oats"), good(&rules, "herbs"));
    // A few bushels feed a household for a year, so that the monks lack more herbs than oats.
    rules.goods[oats].kcal *= 1000;
    // A store takes one unit of herbs for each head.
    rules.goods[herbs].pop_limit_milli = 1000;
    let base = two_places(&mut rules);
    let mut plan = the_plan(&rules, 6, 5);
    plan.people = [PEASANT, CLERGY, THIRD]
        .map(|pop| (u32::try_from(pop).unwrap(), 1))
        .to_vec();
    // The goods the trader holds, and what the monks and the labourers are paid in.
    for (held, monks, labourers) in [(1, herbs, oats), (2, oats, oats)] {
        let mut state = base.clone();
        state
            .order_trade(&rules, 0, PEASANT, plan.clone(), hours(at(10, 5)))
            .unwrap();
        let home = &mut state.places[0];
        home.pops[PEASANT].stock.fill(0);
        home.pops[PEASANT].stock[oats] = held;
        home.pops[PEASANT].stock[herbs] = 1;
        home.pops[CLERGY].stock.fill(0);
        // The labourers' store takes no more herbs.
        let people = home.pops[THIRD].workers + home.pops[THIRD].dependents;
        let (limit, _) = crate::pop_store_limits(&rules, people, herbs).unwrap();
        home.pops[THIRD].stock[herbs] = limit;
        assert!(short_of_food(&rules, home, home, CLERGY).unwrap());
        let before = home.clone();
        tick(&rules, &mut state, at(10, 5));
        let home = &state.places[0];
        let trip = home.trade.expeditions.first().expect("the trip leaves");
        let paid = |group: usize| trip.groups[group].paid.clone();
        let one = |item: usize| vec![(u32::try_from(item).unwrap(), 1)];
        assert_eq!(
            (paid(0), paid(1), paid(2)),
            (vec![], one(monks), one(labourers))
        );
        // Each wage moved once, and nothing is left of a first try that failed.
        for item in [oats, herbs] {
            let stock = |place: &PlaceState, pop: usize| place.pops[pop].stock[item];
            let got = |pop| stock(home, pop) - stock(&before, pop);
            assert_eq!(got(CLERGY), u64::from(monks == item));
            assert_eq!(got(THIRD), u64::from(labourers == item));
            let gave = stock(&before, PEASANT) - stock(home, PEASANT);
            assert_eq!(gave, got(CLERGY) + got(THIRD));
        }
    }
}

#[test]
fn ck699_the_line_counts_stores_accounts_and_opened_food() {
    let rules = rules();
    let mut place = place(&rules, 2);
    let oats = good(&rules, "oats");
    let house = storehouse(&rules, &mut place);
    place.pops[CLERGY].stock.fill(0);
    place.pops[CLERGY].stock[oats] = 2;
    account(&mut place, house, CLERGY, oats, 3);
    let burn = crate::food_energy::household_burn(&rules, &place, CLERGY)
        .unwrap()
        .total;
    let line = u64::try_from(u128::from(burn) * FOOD_DAYS_KEPT).unwrap();
    let opened = line - 5 * rules.goods[oats].kcal;
    for (kcal, short) in [(opened, false), (opened - 1, true)] {
        place.pops[CLERGY].consumption.pantry_kcal[oats] = kcal;
        assert_eq!(
            short_of_food(&rules, &place, &place, CLERGY).unwrap(),
            short
        );
    }
}

/// The trader's only goods lie in the second of two storehouses (CK-831).
#[test]
fn a_trips_hands_are_paid_out_of_a_second_account() {
    let mut rules = herd_rules();
    let oats = good(&rules, "oats");
    let mut state = two_places(&mut rules);
    let mut plan = the_plan(&rules, 6, 5);
    plan.people = [PEASANT, CLERGY]
        .map(|pop| (u32::try_from(pop).unwrap(), 1))
        .to_vec();
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    let home = &mut state.places[0];
    let houses = [0, 1].map(|_| storehouse(&rules, home));
    home.pops[PEASANT].stock.fill(0);
    home.pops[CLERGY].stock.fill(0);
    account(home, houses[1], PEASANT, oats, 5);
    tick(&rules, &mut state, at(10, 5));
    let home = &state.places[0];
    let trip = home.trade.expeditions.first().expect("the trip leaves");
    let [(paid, units)] = trip.groups[1].paid[..] else {
        panic!("one wage");
    };
    assert_eq!(paid as usize, oats);
    let left = home.buildings[houses[1]].storehouse_accounts.as_ref();
    assert_eq!(left.unwrap().pops[PEASANT][oats], 5 - units);
    assert_eq!(home.buildings[houses[1]].stock[oats], 5 - units);
}
