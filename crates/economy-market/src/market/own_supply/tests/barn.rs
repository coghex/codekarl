//! CK-810: what the owners' homes keep of the food in a building goes to no other building, and one division serves the noon.

use super::recipes::{held, maker, short_by};
use super::*;
use crate::fixtures::CLERGY;
use crate::fixtures::food_lots::{eel_rules, farm};
use ck_economy_consumption::fixtures::food_lots::{eaters, lacks};
use ck_economy_consumption::fixtures::settle_the_rest;

/// The third home pays with herbs, which the two owners of the farm want.
fn herbs_for_food(rules: &Rules, place: &mut PlaceState) {
    settle_the_rest(rules, place, &["eels", "herbs"]);
    for id in ["eels", "herbs"] {
        crate::fixtures::set_price(rules, place, id, 1);
    }
    for pop in [PEASANT, CLERGY] {
        ck_economy_consumption::fixtures::want(rules, place, pop, "herbs", 10);
    }
    ck_economy_consumption::fixtures::spare(rules, place, THIRD, "herbs", 100);
}

#[test]
fn an_owner_sends_a_shared_mill_only_what_its_home_spares_and_the_market_goes_on_with_the_rest() {
    let (mut rules, eels) = eel_rules();
    // The curer's store has 100 litres, less than a month of eels would fill.
    rules.goods[eels].volume_ml = 1;
    let mut place = eaters(&rules, eels, 3);
    // The first two own the farm 60 to 40 and count on five and on one. The second and the third own the curer.
    let farm = farm(
        &rules,
        &mut place,
        &[(PEASANT, 600), (CLERGY, 400)],
        eels,
        10,
    );
    let curer = maker(&rules, &mut place, "farm", "fish_curing", CLERGY);
    place.buildings[curer].opening_owner = None;
    shared(&mut place, curer, "peasant_labour", [CLERGY, THIRD]);
    herbs_for_food(&rules, &mut place);
    for (pop, kcal) in [(PEASANT, 500), (CLERGY, 100), (THIRD, 200)] {
        lacks(&rules, &mut place, pop, eels, kcal);
    }
    short_by(&rules, &mut place, curer, eels, 1);
    let in_curer = held(&place, curer, eels);

    // Prices are set by the first owner's one and the second's three.
    let orders = crate::daily_market_orders(&rules, &place).unwrap();
    assert_eq!(orders.sell_units[eels], 4);

    let parts = step(&rules, &mut place);
    assert_eq!(held(&place, farm, eels), 9);
    assert_eq!(held(&place, curer, eels), in_curer + 1);
    assert_eq!(
        parts.spare[farm]
            .iter()
            .map(|row| row[eels])
            .collect::<Vec<_>>(),
        [1, 2, 0]
    );
    // Nobody counts on what arrived for the work, or sells it.
    assert!(parts.spare[curer].iter().all(|row| row[eels] == 0));
    let wants = [PEASANT, CLERGY, THIRD].map(|pop| parts.food.home(pop).unwrap().targets[eels]);
    assert_eq!(wants, [0, 0, 2]);
}

#[test]
fn a_whole_noon_leaves_the_barn_what_its_owners_count_on() {
    let (mut rules, eels) = eel_rules();
    let mut place = eaters(&rules, eels, 3);
    crate::swap_tests::capacity(&mut rules, &mut place, THIRD, 10_000_000);
    herbs_for_food(&rules, &mut place);
    let farm = farm(
        &rules,
        &mut place,
        &[(PEASANT, 600), (CLERGY, 400)],
        eels,
        0,
    );
    // No building wants repairs, which its owners would pay for before herbs.
    for building in 0..place.buildings.len() {
        fill(&rules, &mut place, building);
    }
    place.buildings[farm].stock[eels] = 10;
    for (pop, kcal) in [(PEASANT, 500), (CLERGY, 100), (THIRD, 5_000)] {
        lacks(&rules, &mut place, pop, eels, kcal);
        place.pops[pop].stock[eels] = 0;
    }
    let prices = vec![place.prices_milli.clone()];
    let mut state = world(vec![place]);
    let none = BTreeMap::new();
    crate::market::run_noon_market_traced(&rules, &mut state, &prices, &none, 0, None).unwrap();
    assert_eq!(held(&state.places[0], farm, eels), 6);
    assert_eq!(state.places[0].pops[THIRD].stock[eels], 4);
}
