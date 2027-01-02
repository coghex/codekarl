//! CK-895: grain that must be milled first goes to an owner's workshops once, and is then nobody's to sell.

use super::recipes::{held, maker};
use super::*;
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::food_homes::case;

const SECOND: usize = 1 - PEASANT;

#[test]
fn ck895_grain_that_went_to_a_brewer_is_not_sold_again() {
    // Six days are left, and the second home needs six bushels. Sixteen lie in a farm with equal shares, so each owner has two to spare. Fish
    // that goes to a curer on the same noon has the homes' food read again, before or after the barley has moved.
    for (brewer_first, fish) in [(true, 0), (true, 20), (false, 20)] {
        let mut case = case(2, 9, 25);
        let [barley, eels] = ["barley", "eels"].map(|id| good(&case.rules, id));
        let item = &mut case.rules.goods[barley];
        (item.unmilled_kcal, item.spoil_ppm, item.volume_ml) = (case.burn / 2, 0, 1);
        let rules = case.rules.clone();
        case.feed(PEASANT, 400);
        let place = &mut case.place;
        place.supply_year = 769;
        let barn = add_building(&rules, place, "farm", 1);
        for pop in [PEASANT, SECOND] {
            crate::swap_tests::own(place, barn, pop, 1);
        }
        let mut works = ["brewing", "fish_curing"];
        if !brewer_first {
            works.reverse();
        }
        let works = works.map(|method| (method, maker(&rules, place, "farm", method, PEASANT)));
        let at = |method: &str| works.iter().find(|work| work.0 == method).unwrap().1;
        place.buildings[barn].stock[barley] = 16;
        place.pops[PEASANT].stock[eels] = fish;
        let parts = step(&rules, place);
        assert_eq!(held(place, at("brewing"), barley), 2);
        assert_eq!(held(place, at("fish_curing"), eels) > 0, fish > 0);
        assert_eq!(held(place, barn, barley), 14);
        // The first owner has none left to sell and the second still its two, after which twelve are there to divide.
        let spare = [PEASANT, SECOND].map(|pop| parts.spare[barn][pop][barley]);
        assert_eq!(spare, [0, 2], "{brewer_first} {fish}");
    }
}

/// Barley that is no meal and of which two bushels are a day's food, and eels of a day's food each. Nothing spoils or takes room.
fn barley_and_eels(case: &mut ck_economy_consumption::fixtures::food_homes::Case) -> [usize; 2] {
    let found = ["barley", "eels"].map(|id| good(&case.rules, id));
    for (at, [raw, ready]) in found.into_iter().zip([[case.burn / 2, 0], [0, case.burn]]) {
        let item = &mut case.rules.goods[at];
        (item.unmilled_kcal, item.kcal) = (raw, ready);
        (item.spoil_ppm, item.volume_ml) = (0, 1);
    }
    case.rules = case.rules.clone();
    case.place.supply_year = 769;
    found
}

#[test]
fn ck895_fish_that_leaves_first_raises_what_the_next_delivery_leaves() {
    // Twenty-six days are left and the home has a day's food for each, so at first it keeps none of its ten bushels. A curer then takes the
    // food above twenty days, and the home needs six bushels for the other six.
    for in_store in [true, false] {
        let mut case = case(1, 9, 5);
        let [barley, eels] = barley_and_eels(&mut case);
        let (rules, place) = (&case.rules, &mut case.place);
        let [first, second] = [(); 2].map(|()| add_building(rules, place, "farm", 1));
        for farm in [first, second] {
            crate::swap_tests::own(place, farm, PEASANT, 1);
        }
        let curer = maker(rules, place, "farm", "fish_curing", PEASANT);
        let brewer = maker(rules, place, "farm", "brewing", PEASANT);
        place.buildings[first].stock[eels] = 26;
        let kept = |parts: &BuildingParts| parts.food.home(PEASANT).unwrap().grain.clone();
        let barn = if in_store {
            place.pops[PEASANT].stock[barley] = 10;
            PEASANT
        } else {
            place.buildings[second].stock[barley] = 10;
            second
        };
        let parts = step(rules, place);
        assert_eq!(
            [held(place, first, eels), held(place, curer, eels)],
            [20, 6]
        );
        assert_eq!(held(place, brewer, barley), 4, "{in_store}");
        let left = if in_store {
            place.pops[PEASANT].stock[barley]
        } else {
            held(place, barn, barley)
        };
        assert_eq!(left, 6, "{in_store}");
        assert_eq!(kept(&parts).of(barley, in_store), 6);
        assert_eq!(parts.spare[second][PEASANT][barley], 0);
    }
}

#[test]
fn ck895_grain_that_is_free_in_an_account_sends_none_out_of_the_store() {
    // The home keeps the six bushels of its store. Ten more in its account are free, but workshops are supplied out of the store alone.
    for (store, sent) in [(6, 0), (8, 2)] {
        let mut case = case(1, 9, 25);
        let [barley, _] = barley_and_eels(&mut case);
        let (rules, place) = (&case.rules, &mut case.place);
        let house = crate::swap_tests::storehouse(rules, place);
        crate::swap_tests::account(place, house, PEASANT, barley, 10);
        let brewer = maker(rules, place, "farm", "brewing", PEASANT);
        place.pops[PEASANT].stock[barley] = store;
        let parts = step(rules, place);
        assert_eq!(held(place, brewer, barley), sent);
        assert_eq!(place.pops[PEASANT].stock[barley], store - sent);
        assert_eq!(held(place, house, barley), 10);
        let kept = &parts.food.home(PEASANT).unwrap().grain;
        assert_eq!(kept.at(GrainPlace::Store, barley), 6);
    }
}

#[test]
fn ck895_what_a_workshop_is_promised_stays_when_the_home_keeps_less_again() {
    // Bars stand in for a grain that one workshop makes and another takes. The smithy lacks four of the ten.
    let mut case = case(1, 9, 20);
    let bars = good(&case.rules, "wrought_iron");
    case.rules.goods[bars].unmilled_kcal = case.burn / 2;
    case.rules = case.rules.clone();
    let [bloomery, smithy] = ["bloomery", "smithy"]
        .map(|kind| full_shop(&case.rules, &mut case.place, kind, Some(PEASANT)));
    case.place.buildings[smithy].stock[bars] -= 4;
    assert_eq!(want(&case.rules, &case.place, smithy, bars), 4);
    case.place.buildings[bloomery].stock[bars] = 10;
    // Eleven days are left.
    case.feed(PEASANT, 9);
    let prices = case.place.prices_milli.clone();
    let mut parts = BuildingParts::new_with(&case.rules, &case.place, &prices, 0).unwrap();
    let mut found = vec![parts.spare[bloomery][PEASANT][bars]];
    for days in [3, 9, 11] {
        case.feed(PEASANT, days);
        let locks = PlaceEstateLocks::default();
        let again = parts.food_moved(&case.rules, &case.place, &locks, &[PEASANT], &[]);
        assert_eq!(again.unwrap().homes, [PEASANT]);
        found.push(parts.spare[bloomery][PEASANT][bars]);
    }
    assert_eq!(found, [4, 0, 4, 6]);
}

#[test]
fn ck895_a_repair_is_paid_from_what_the_payer_has_left_of_its_share() {
    use crate::market::repair_orders::Floors;
    // Each of two owners has twenty-two days of food in a barn and keeps twenty. Then the first gives one of its two to spare.
    let mut case = case(2, 9, 1);
    let [_, eels] = barley_and_eels(&mut case);
    let (rules, place) = (&case.rules, &mut case.place);
    let barn = add_building(rules, place, "farm", 1);
    for pop in [PEASANT, SECOND] {
        crate::swap_tests::own(place, barn, pop, 1);
    }
    place.buildings[barn].stock[eels] = 44;
    let mut parts = step(rules, place);
    let floors = Floors::new(rules, place, PEASANT).unwrap();
    let most = |place: &PlaceState, lots: Option<&FoodLots>| {
        let gives = |&units: &u64| {
            let basket = [(eels, units)];
            floors.allow(rules, place, PEASANT, &basket, lots).unwrap()
        };
        (0..5).take_while(gives).last().unwrap()
    };
    assert_eq!(most(place, Some(parts.food.left())), 2);
    place.buildings[barn].stock[eels] -= 1;
    let locks = PlaceEstateLocks::default();
    let out = [(barn, PEASANT, eels, 1)];
    parts
        .food_moved(rules, place, &locks, &[PEASANT], &out)
        .unwrap();
    assert_eq!(most(place, Some(parts.food.left())), 1);
    // A new division would give it a part of the other owner's.
    assert_eq!(most(place, None), 2);
    // With two more gone it has nineteen days. The day's offers and budgets ask for that too, and the home is then short of food.
    place.buildings[barn].stock[eels] -= 2;
    let out = [(barn, PEASANT, eels, 2)];
    parts
        .food_moved(rules, place, &locks, &[PEASANT], &out)
        .unwrap();
    let short = |lots: Option<&FoodLots>| {
        crate::food_plan::short_of_food_with(rules, place, place, PEASANT, lots).unwrap()
    };
    assert_eq!([short(Some(parts.food.left())), short(None)], [true, false]);
    // A home that is short of food keeps no year of table salt.
    let salt = good(rules, "sea_salt");
    place.pops[PEASANT].stock[salt] = 1;
    let offer = |food: &PlaceFood| {
        let found =
            crate::market_orders::household_offers(rules, place, place, PEASANT, None, food);
        found.unwrap().0[salt]
    };
    let fresh = PlaceFood::now(rules, place, &place.prices_milli, None).unwrap();
    assert_eq!([offer(&parts.food), offer(&fresh)], [1, 0]);
}
