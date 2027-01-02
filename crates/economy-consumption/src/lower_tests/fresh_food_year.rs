//! Fresh food counts in the month it comes (CK-776 slice 4).

use crate::fixtures::fresh_food::{FISH_YEAR, FULL, LANDED, PEOPLE, made, people, sea_rules};
use crate::internal::fresh_food::household_wants;
use ck_economy::fixtures::good_at;
use ck_economy::{PlaceState, Rules};
use std::collections::BTreeMap;

#[test]
fn the_fish_that_keeps_is_ordered_for_the_other_months() {
    let rules = sea_rules();
    let place = people(&rules);
    let cured = good_at(&rules, "cured_fish");
    let order_with = |rules: &Rules, landed: u128| {
        let mut standing = FULL.to_vec();
        standing.push(("white_fish", landed));
        let standing = made(rules, &standing);
        let (orders, _) = household_wants(rules, &place, &standing, None).unwrap();
        let eaten = orders[cured] * u128::from(rules.goods[cured].kcal);
        (orders[cured], eaten)
    };
    let hold = |rules: &Rules| u128::from(rules.goods[cured].pop_limit_milli * PEOPLE / 1000);
    // As shipped the people may hold less than seven months of it.
    let (order, eaten) = order_with(&rules, 3 * LANDED);
    assert!(order <= hold(&rules));
    assert!(eaten <= FISH_YEAR * 212 / 365 + 1000);
    // Where they may hold enough, it is just those months.
    let mut roomy = rules.clone();
    roomy.goods[cured].pop_limit_milli = 1_000_000;
    let (_, eaten) = order_with(&roomy, 3 * LANDED);
    let rest = FISH_YEAR * 212 / 365;
    assert!((rest..rest + 2000).contains(&eaten), "{eaten} {rest}");
    // With no fresh fish it is the whole year.
    let (_, eaten) = order_with(&roomy, 0);
    assert!((FISH_YEAR..FISH_YEAR + 2000).contains(&eaten), "{eaten}");
}

#[test]
fn a_place_without_fresh_fish_orders_its_other_food_as_before() {
    let rules = ck_economy::fixtures::shipped();
    let place = people(&rules);
    let before = crate::internal::opening::projected_pop_orders(&rules, &place.pops[0]).unwrap();
    let standing = made(
        &rules,
        &[("oats", 100_000), ("cow_milk", 50_000), ("beef", 9000)],
    );
    let (orders, _) = household_wants(&rules, &place, &standing, None).unwrap();
    for (index, good) in rules.goods.iter().enumerate() {
        if good.category_supplied("fish", 1) == 0 {
            assert_eq!(orders[index], before[index], "{}", good.id);
        }
    }
    for food in ["oats", "cow_milk"] {
        assert!(orders[good_at(&rules, food)] > 0);
    }
}

/// The place's sky in the tests of what bodies are short of.
const IRELAND: Option<i32> = Some(530_000);

const VITAMIN_C: usize = 0;

const IODINE: usize = 3;

const BONE: usize = 4;

/// The people, all short of one nutrient.
fn short_of(rules: &Rules, store: usize) -> PlaceState {
    let mut place = ck_economy::fixtures::place(rules, 1);
    place.pops[0].consumption.nutrients.units[store] = ck_economy::food_energy::FULL_STORE / 2;
    place
}

fn year_orders(rules: &Rules, place: &PlaceState, latitude: Option<i32>) -> Vec<u128> {
    let nothing = made(rules, &[]);
    let (orders, _) = household_wants(rules, place, &nothing, latitude).unwrap();
    orders
}

#[test]
fn the_forecast_of_a_year_begins_with_what_bodies_are_short_of() {
    let mut rules = ck_economy::fixtures::shipped();
    let place = short_of(&rules, VITAMIN_C);
    let garden = good_at(&rules, "vegetables");
    // Their diet has no garden food of its own.
    let diet = rules.diet_profiles.get_mut(&place.pops[0].kind).unwrap();
    let share = diet.remove("vegetables").unwrap();
    *diet.get_mut("oats").unwrap() += share;
    let before = year_orders(&rules, &place, None);
    let with = year_orders(&rules, &place, IRELAND);
    assert_eq!(before[garden], 0);
    assert!(with[garden] > 0);
    // No calorie is asked for twice.
    let kcal = |orders: &[u128]| {
        let goods = rules.goods.iter().zip(orders);
        goods
            .map(|(good, units)| units * u128::from(good.kcal))
            .sum::<u128>()
    };
    let largest = rules.goods.iter().map(|good| good.kcal).max().unwrap();
    assert!(kcal(&with) <= kcal(&before) + u128::from(largest) * 10);
}

#[test]
fn a_full_larder_does_not_change_the_forecast_of_a_year() {
    let rules = ck_economy::fixtures::shipped();
    let bare = short_of(&rules, VITAMIN_C);
    let mut stocked = bare.clone();
    let garden = good_at(&rules, "vegetables");
    stocked.pops[0].stock[garden] = 1000;
    assert_eq!(
        year_orders(&rules, &stocked, IRELAND),
        year_orders(&rules, &bare, IRELAND)
    );
}

#[test]
fn bones_are_mended_with_garden_food_before_cheese() {
    let rules = ck_economy::fixtures::shipped();
    let place = short_of(&rules, BONE);
    let needs =
        crate::internal::pop_diets::YearNeeds::of(&rules, &place, IRELAND.unwrap()).unwrap();
    // The sun of a year in Ireland is worth more than all the garden food that they may hold. Here there is none.
    let mut needs = needs.unwrap();
    needs.set_sun(0);
    let year = 365 * 2400 * u128::from(place.pops[0].workers + place.pops[0].dependents);
    let mends = needs.mends(&rules, &place, 0, year).unwrap();
    let place_of = |good: &str| {
        let good = good_at(&rules, good);
        mends.iter().position(|mend| mend.good() == good).unwrap()
    };
    assert!(place_of("vegetables") < place_of("cow_cheese"));
}

#[test]
fn the_months_of_fresh_food_are_those_of_the_smaller_diet() {
    let rules = sea_rules();
    let place = short_of(&rules, VITAMIN_C);
    let fish = made(&rules, &[("white_fish", LANDED)]);
    let eaten = |latitude| {
        let nothing = made(&rules, &[]);
        let (_, mut fresh) = household_wants(&rules, &place, &nothing, latitude).unwrap();
        let landed = good_at(&rules, "white_fish");
        fresh.eat(landed, &fish[landed]).0
    };
    assert!(eaten(None).saturating_sub(&eaten(IRELAND)).positive());
}

#[test]
fn a_year_is_ordered_as_before_where_nothing_can_be_mended() {
    let rules = ck_economy::fixtures::shipped();
    let assert_as_before = |rules: &Rules, place: &PlaceState| {
        assert_eq!(
            year_orders(rules, place, IRELAND),
            year_orders(rules, place, None)
        );
    };
    // Every store is full.
    assert_as_before(&rules, &ck_economy::fixtures::place(&rules, 1));
    // There is no food but grain, which has too little iodine for its calories.
    let mut grain = rules.clone();
    for good in &mut grain.goods {
        if !["oats", "barley"].contains(&good.id.as_str()) {
            good.pop_limit_milli = 0;
        }
    }
    assert_as_before(&grain, &short_of(&grain, IODINE));
    // The diet names goods and no classes.
    let place = short_of(&rules, VITAMIN_C);
    let mut direct = rules.clone();
    let oats = BTreeMap::from([("oats".to_owned(), 1000)]);
    let kind = place.pops[0].kind.clone();
    direct.diet_profiles.insert(kind, oats);
    assert_as_before(&direct, &place);
}
