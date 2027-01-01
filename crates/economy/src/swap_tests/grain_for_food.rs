//! A hungry home gives grain of its last resort for ready food, in the same deal and for nothing else (CK-895).

use super::*;
use crate::contracts::{EstateHold, PlaceEstateLocks};
use crate::food_plan::reader_tests::{Case, case, waits};
use crate::food_plan::{GrainPlace, kept_at, tests::OAT_MEAL};
use crate::market::{MarketFill, run_noon_market_traced};

/// What a deal brings and how much of it, and what is paid.
type Deal = (String, u64, Vec<(String, u64)>);

pub(crate) const HOME: usize = 0;
pub(crate) const SELLER: usize = 1;

/// A home with so many oats and nothing else, 21 days before the harvest month is over, so that a bushel a day is its last resort. The second
/// home has eaten for a year, has bags of meal to sell, and a job of it lacks `wanted` oats. A bag is a day's food. By what each side lacks and
/// has to spare, a bushel is worth 100 to the second home and a bag costs 26.
pub(crate) fn barter(pops: usize, oats: u64, bags: u64, wanted: u64) -> Case {
    let mut case = case(pops, 9, 10);
    for diet in case.rules.diet_profiles.values_mut() {
        *diet = BTreeMap::from([(OAT_MEAL.to_owned(), 1000)]);
    }
    capacity(&mut case.rules, &mut case.place, HOME, 1_000_000_000);
    // Budgets count by the base prices: 13 bushels and 50 bags are both worth 1,300.
    case.rules.goods[case.oats].base_price = 100;
    case.rules.goods[case.meal].base_price = 26;
    case.rules.goods[case.meal].pop_limit_milli = 1_000_000;
    case.rules.goods[case.meal].stacked_outside = true;
    case.rules = case.rules.clone();
    case.place.prices_milli[case.oats] = 66_667;
    case.place.prices_milli[case.meal] = 52_000;
    case.place.pops[HOME].stock[case.oats] = oats;
    case.place.pops[SELLER].stock[case.meal] = bags;
    // Money for all its orders, in a good that nobody wants.
    case.place.pops[SELLER].stock[good(&case.rules, "wool")] = 500;
    for pop in 1..pops {
        case.feed(pop, 400);
    }
    lacks(&mut case, SELLER, "oats", wanted);
    case
}

/// A job of this home lacks so many units.
fn lacks(case: &mut Case, pop: usize, id: &str, units: u64) {
    let at = good(&case.rules, id);
    waits(&case.rules, &mut case.place, at, units);
    case.place.trade.jobs.last_mut().unwrap().pop = u32::try_from(pop).unwrap();
}

/// What each deal of the noon brings and is paid with, by the ids of the goods.
fn deals(case: &mut Case, locks: Option<&[PlaceEstateLocks]>) -> Vec<Deal> {
    let mut state = fixtures::world(vec![case.place.clone()]);
    let prices = vec![case.place.prices_milli.clone()];
    let near = BTreeMap::new();
    let done = run_noon_market_traced(&case.rules, &mut state, &prices, &near, 0, locks).unwrap();
    case.place = state.places.remove(0);
    let id = |good: usize| case.rules.goods[good].id.clone();
    let deal = |fill: MarketFill| {
        let paid = fill
            .payment
            .into_iter()
            .map(|(good, units)| (id(good), units));
        (id(fill.good), fill.quantity, paid.collect())
    };
    done.trace.into_iter().map(deal).collect()
}

fn meal_for(bags: u64, paid: &[(&str, u64)]) -> Deal {
    let paid = paid.iter().map(|&(id, units)| (id.to_owned(), units));
    (OAT_MEAL.to_owned(), bags, paid.collect())
}

/// The oats and the bags that a home has in its own store.
fn has(case: &Case, pop: usize) -> [u64; 2] {
    [case.oats, case.meal].map(|good| case.place.pops[pop].stock[good])
}

/// The oats in its own store that a home may give for food, and all that it keeps there.
fn held(case: &Case, pop: usize) -> [u64; 2] {
    let locks = PlaceEstateLocks::default();
    let kept = kept_at(&case.rules, &case.place, pop, &locks).unwrap();
    let rows = kept
        .for_food()
        .iter()
        .filter(|row| row.0 == GrainPlace::Store);
    [rows.map(|row| row.2).sum(), kept.of(case.oats, true)]
}

#[test]
fn ck895_a_hungry_home_gives_held_grain_for_food_in_one_deal() {
    let mut case = barter(2, 13, 50, 20);
    assert_eq!(held(&case, HOME), [13, 13]);
    assert_eq!(deals(&mut case, None), [meal_for(50, &[("oats", 13)])]);
    assert_eq!([has(&case, HOME), has(&case, SELLER)], [[0, 50], [0, 0]]);
    assert_eq!(case.place.trade.jobs[0].stock[case.oats], 13);
}

#[test]
fn ck895_only_part_of_the_held_grain_goes_for_part_of_the_food() {
    for (bags, wanted, deal, left) in [
        // All the bags there are, for the whole bushels that they need.
        (20, 20, Some((20, 6)), 7),
        // No more bushels than the seller has use for.
        (50, 5, Some((19, 5)), 8),
        (1, 20, None, 13),
        (0, 20, None, 13),
        (50, 0, None, 13),
    ] {
        let mut case = barter(2, 13, bags, wanted);
        let found = deals(&mut case, None);
        let wanted: Vec<_> = deal
            .iter()
            .map(|&(bags, oats)| meal_for(bags, &[("oats", oats)]))
            .collect();
        assert_eq!(found, wanted, "{bags}");
        assert_eq!(has(&case, HOME), [left, deal.map_or(0, |deal| deal.0)]);
        // What it kept of them for its last resort is less by what it gave, and by what the food covers now.
        let [for_food, kept] = held(&case, HOME);
        assert_eq!(for_food, kept);
        assert!(kept <= left && (deal.is_some() || kept == 13));
    }
}

#[test]
fn ck895_free_goods_pay_before_the_last_resort() {
    // Of 25 bushels 21 are held. The second home buys the four free ones as it buys any. The bags of each deal stand in for bushels that were
    // held, so these are free in the next one, and only the rest of the food is paid for with held ones.
    let mut case = barter(2, 25, 50, 30);
    assert_eq!(held(&case, HOME), [21, 21]);
    let found = deals(&mut case, None);
    let sale = ("oats".to_owned(), 4, vec![(OAT_MEAL.to_owned(), 5)]);
    let rest = [(19, 5), (26, 7)].map(|(bags, oats)| meal_for(bags, &[("oats", oats)]));
    assert_eq!(found[0], sale);
    assert_eq!(found[1..], rest);
    assert_eq!(has(&case, HOME), [9, 50]);
    // A free good that does not pay for a bag by itself goes first in the deal.
    let mut case = barter(2, 13, 50, 20);
    let beeswax = good(&case.rules, "beeswax");
    case.place.prices_milli[beeswax] = 8_000;
    case.place.pops[HOME].stock[beeswax] = 1;
    lacks(&mut case, SELLER, "beeswax", 1);
    let found = deals(&mut case, None);
    assert_eq!(found, [meal_for(50, &[("beeswax", 1), ("oats", 13)])]);
}

#[test]
fn ck895_held_grain_pays_for_nothing_but_the_homes_own_food() {
    // Its store takes ten bags. A job of its own lacks forty, and it has money for them, but nobody takes its wool.
    let mut case = barter(2, 13, 50, 20);
    let wool = good(&case.rules, "wool");
    case.rules.goods[case.meal].pop_limit_milli = 10_000;
    case.rules = case.rules.clone();
    case.place.pops[HOME].stock[wool] = 500;
    lacks(&mut case, HOME, OAT_MEAL, 40);
    assert_eq!(deals(&mut case, None), [meal_for(10, &[("oats", 3)])]);
    assert_eq!(has(&case, HOME), [10, 10]);
    assert_eq!(case.place.trade.jobs[1].stock[case.meal], 0);

    // The second home takes oats, but has only turf to sell. The third has the bags and no use for oats. The home lacks both goods.
    let mut case = barter(3, 13, 0, 20);
    let peat = good(&case.rules, "peat");
    case.place.pops[SELLER].stock[peat] = 20_000;
    case.place.pops[THIRD].stock[case.meal] = 50;
    assert_eq!(deals(&mut case, None), []);
    assert_eq!(has(&case, HOME), [13, 0]);
    // Free oats would have bought the turf.
    case.feed(HOME, 400);
    assert_eq!(held(&case, HOME), [0, 0]);
    let found = deals(&mut case, None);
    let turf = |deal: &Deal| deal.0 == "oats" && deal.2[0].0 == "peat";
    assert!(found.iter().any(turf), "{found:?}");
}

#[test]
fn ck895_a_deal_that_cannot_be_made_whole_leaves_the_last_resort() {
    // The place's buildings carry nothing, or the store has no room for a bag.
    for carried in [true, false] {
        let mut case = barter(2, 13, 50, 20);
        if carried {
            case.rules.goods[case.meal].pop_limit_milli = 0;
        } else {
            let farm = case
                .rules
                .buildings
                .iter_mut()
                .find(|item| item.id == "farm");
            farm.unwrap().market_capacity_ml_per_unit = 0;
        }
        case.rules = case.rules.clone();
        let before = case.place.clone();
        assert_eq!(deals(&mut case, None), []);
        assert_eq!(goods_everywhere(&case.place), goods_everywhere(&before));
        assert_eq!(held(&case, HOME), [13, 13]);
    }
    // What an estate holds of it is not the home's to give.
    let mut case = barter(2, 13, 50, 20);
    let hold = EstateHold {
        pop: case.place.pops[HOME].id,
        place: case.place.id.clone(),
        personal: BTreeMap::from([(u32::try_from(case.oats).unwrap(), 9)]),
        ..Default::default()
    };
    let mut book = contracts::ContractBook::default();
    book.estates.insert(hold.pop, hold);
    let locks = [PlaceEstateLocks::before_parts(&case.place, &book).unwrap()];
    assert_eq!(
        deals(&mut case, Some(&locks)),
        [meal_for(15, &[("oats", 4)])]
    );
    assert_eq!(has(&case, HOME), [9, 15]);
}

#[test]
fn ck895_grain_in_an_account_or_a_barn_goes_for_food_too() {
    let mut case = barter(3, 0, 50, 20);
    let house = storehouse(&case.rules, &mut case.place);
    account(&mut case.place, house, HOME, case.oats, 13);
    assert_eq!(deals(&mut case, None), [meal_for(50, &[("oats", 13)])]);
    assert_eq!(case.place.buildings[house].stock[case.oats], 0);

    // A farm that the home has with the third one, with equal shares. Where the other has food, all of the home's half may go. Where both
    // need their 13, the home may give none, since the next division would take half of each bushel from the other. Of 25 the home gets the
    // odd one, so the other may give one of its own.
    for (third_fed, deal, left) in [(true, Some((50, 13)), 13), (false, Some((3, 1)), 25)] {
        let mut case = barter(3, 0, 50, 20);
        let farm = add_building(&case.rules, &mut case.place, "farm", 1);
        own(&mut case.place, farm, HOME, 1);
        own(&mut case.place, farm, THIRD, 1);
        case.place.buildings[farm].stock[case.oats] = 26;
        if !third_fed {
            case.feed(THIRD, 0);
        }
        let ready = has(&case, HOME)[1];
        let wanted: Vec<_> = deal
            .iter()
            .map(|&(bags, oats)| meal_for(bags, &[("oats", oats)]))
            .collect();
        assert_eq!(deals(&mut case, None), wanted);
        assert_eq!(case.place.buildings[farm].stock[case.oats], left);
        let bags = has(&case, HOME)[1] - ready;
        assert_eq!(bags, if third_fed { 50 } else { 0 });
    }
}

#[test]
fn ck895_a_seller_in_reach_takes_held_grain_too() {
    for (distance_m, left) in [(3_999, [0, 50]), (5_000, [13, 0])] {
        let mut case = barter(2, 13, 50, 20);
        let mut there = case.place.clone();
        there.id = "there".into();
        there.pops[HOME].stock[case.oats] = 0;
        case.place.id = "here".into();
        case.place.trade.jobs.clear();
        case.place.pops[SELLER].stock[case.meal] = 0;
        let prices = vec![case.place.prices_milli.clone(), there.prices_milli.clone()];
        let mut state = fixtures::world(vec![case.place.clone(), there]);
        let id = "there".to_owned();
        let near = BTreeMap::from([("here".to_owned(), vec![NearbyPlace { id, distance_m }])]);
        run_noon_market_traced(&case.rules, &mut state, &prices, &near, 0, None).unwrap();
        case.place = state.places.remove(0);
        assert_eq!(has(&case, HOME), left);
        assert_eq!(state.places[0].trade.jobs[0].stock[case.oats], 13 - left[0]);
    }
}
