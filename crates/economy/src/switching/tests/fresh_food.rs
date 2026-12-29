//! Fresh food counts in the month it comes (CK-776 slice 4).

use super::chain_support::{FarmOf, place_of};
use super::*;
use crate::opening_level_selection::YEAR_KCAL;
use crate::tests::good_at;

const PEOPLE: u64 = 2000;

/// The year's fish of the people in kcal: 30 parts in 1,000 of what they eat.
const FISH_YEAR: u128 = PEOPLE as u128 * YEAR_KCAL * 30 / 1000;

/// What one level of sea fishing lands of white fish in a year, and the food in a pound of it.
const LANDED: u128 = 37_458;
const WHITE_FISH_KCAL: u128 = 370;

/// The shipped rules, but white fish comes in five months only: a fifth in each month from May to September.
fn sea_rules() -> Rules {
    let mut rules = crate::fixtures::shipped();
    let season = vec![0, 0, 0, 0, 200, 200, 200, 200, 200, 0, 0, 0];
    rules.seasons.insert("white_fish".into(), season);
    rules
}

pub(super) fn people(rules: &Rules) -> PlaceState {
    let mut place = place_of(rules, &[]);
    place.pops[0].workers = PEOPLE;
    place
}

pub(super) fn made(rules: &Rules, goods: &[(&str, u128)]) -> Vec<Fraction> {
    let mut made = vec![Fraction::integer(0); rules.goods.len()];
    for (good, units) in goods {
        made[good_at(rules, good)] = Fraction::integer(*units);
    }
    made
}

/// What the households of a place that makes `standing` a year still want.
fn wants(rules: &Rules, standing: &[(&str, u128)]) -> Wanted {
    let standing = made(rules, standing);
    let (orders, fresh) = household_wants(rules, &people(rules), &standing, None).unwrap();
    let orders = orders
        .into_iter()
        .map(Fraction::integer)
        .collect::<Vec<_>>();
    Wanted {
        goods: orders.clone(),
        jobs: vec![Fraction::integer(0); rules.goods.len()],
        heat: Fraction::integer(0),
        heat_over: Fraction::integer(0),
        classes: BTreeMap::new(),
        fresh,
    }
    .less(rules, &standing)
}

/// How much of one more level's white fish counts.
fn counted(rules: &Rules, want: &Wanted) -> Fraction {
    let prices = vec![1; rules.goods.len()];
    value(
        rules,
        &made(rules, &[("white_fish", LANDED)]),
        want,
        &prices,
    )
}

/// More of the food that keeps than anyone may hold, so that nobody goes hungry.
const FULL: [(&str, u128); 4] = [
    ("oats", 1_000_000_000),
    ("barley", 1_000_000_000),
    ("peas_beans", 1_000_000_000),
    ("butter", 1_000_000_000),
];

#[test]
fn one_more_fishing_level_counts_only_in_the_months_of_its_fish() {
    let rules = sea_rules();
    // The five months have 153 days.
    let room = FISH_YEAR * 153 / 365;
    let mut standing = FULL.to_vec();
    standing.push(("white_fish", LANDED));
    let want = wants(&rules, &standing);
    assert_eq!(
        want.goods[good_at(&rules, "white_fish")],
        Fraction::integer(0)
    );
    assert_eq!(
        counted(&rules, &want),
        Fraction::ratio(room - LANDED * WHITE_FISH_KCAL, WHITE_FISH_KCAL)
    );
    // Once two levels land more than those months eat, a third counts for nothing.
    standing[4].1 = 2 * LANDED;
    assert_eq!(
        counted(&rules, &wants(&rules, &standing)),
        Fraction::integer(0)
    );
}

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
    let rules = crate::fixtures::shipped();
    let place = people(&rules);
    let before = crate::projected_pop_orders(&rules, &place.pops[0]).unwrap();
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

#[test]
fn a_look_counts_the_fish_of_the_places_own_levels_by_the_month() {
    let rules = sea_rules();
    let fishers = FarmOf {
        levels: &[("sea_fishing", 1)],
        units: 2,
        stock: &[("iron_tools", 100)],
    };
    let mut place = place_of(&rules, &[fishers]);
    place.pops[0].workers = PEOPLE;
    let quality = crate::FarmlandQuality::uniform(1000);
    let prices = vec![1; rules.goods.len()];
    let jobs = BTreeMap::new();
    let base = wanted_base(&rules, &place, &jobs, 1, &quality, 769, &prices, None).unwrap();
    let fish = good_at(&rules, "white_fish");
    assert!(base.produced[fish].positive());
    assert_eq!(base.goods[fish], Fraction::integer(0));
    // Judged without the level's own fish the five months are open again, and one level does not fill them.
    let own = &base.levels_by_building[0];
    let open = wanted_without(&rules, &base, 0, own);
    assert_eq!(counted(&rules, &open), Fraction::integer(LANDED));
}

/// The place's sky in the tests of what bodies are short of.
const IRELAND: Option<i32> = Some(530_000);

const VITAMIN_C: usize = 0;
const IODINE: usize = 3;
const BONE: usize = 4;

/// The people, all short of one nutrient.
fn short_of(rules: &Rules, store: usize) -> PlaceState {
    let mut place = crate::fixtures::place(rules, 1);
    place.pops[0].consumption.nutrients.units[store] = crate::food_energy::FULL_STORE / 2;
    place
}

fn year_orders(rules: &Rules, place: &PlaceState, latitude: Option<i32>) -> Vec<u128> {
    let nothing = made(rules, &[]);
    let (orders, _) = household_wants(rules, place, &nothing, latitude).unwrap();
    orders
}

#[test]
fn the_forecast_of_a_year_begins_with_what_bodies_are_short_of() {
    let mut rules = crate::fixtures::shipped();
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
    let rules = crate::fixtures::shipped();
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
    let rules = crate::fixtures::shipped();
    let place = short_of(&rules, BONE);
    let needs = crate::pop_diets::YearNeeds::of(&rules, &place, IRELAND.unwrap()).unwrap();
    // The sun of a year in Ireland is worth more than all the garden food that they may hold. Here there is none.
    let mut needs = needs.unwrap();
    needs.sun = 0;
    let year = 365 * 2400 * u128::from(place.pops[0].workers + place.pops[0].dependents);
    let mends = needs.mends(&rules, &place, 0, year).unwrap();
    let place_of = |good: &str| {
        let good = good_at(&rules, good);
        mends.iter().position(|mend| mend.good == good).unwrap()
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
    let rules = crate::fixtures::shipped();
    let assert_as_before = |rules: &Rules, place: &PlaceState| {
        assert_eq!(
            year_orders(rules, place, IRELAND),
            year_orders(rules, place, None)
        );
    };
    // Every store is full.
    assert_as_before(&rules, &crate::fixtures::place(&rules, 1));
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
