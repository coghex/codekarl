//! CK-792: in the year before the start, too, a keeping recipe works in the evening on what the homes have left.

use super::calendar_production::{method_mut, only_output};
use super::recipes::{Case, stock, synthetic};
use super::salt::{turf_rules, two_homes};
use super::*;
use crate::{RecipeIngredient, RecipeInput};

mod fresh_food;
mod room;
mod salted_orders;

const DAY: (u16, u8, u8) = (770, 8, 1);

fn day() -> Date {
    date(DAY.0, DAY.1, DAY.2, 0)
}

fn method(rules: &Rules, id: &str) -> usize {
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = farm.unwrap().methods.iter();
    methods.position(|method| method.id == id).unwrap()
}

/// What is spoken for as the case stands, and with `evening` the fresh food of the homes set free.
fn reckon(rules: &Rules, case: &mut Case, evening: bool) {
    let homes = Households::new(rules, &case.place).unwrap();
    case.protection = protection_now(rules, &mut case.place, day(), 0, &homes, &case.make).unwrap();
    if evening {
        case.protection.open_fresh_food(rules).unwrap();
    }
}

#[test]
fn a_years_catch_is_cured_on_the_day_it_is_landed() {
    let mut rules = shipped();
    rules.seasons.remove("white_fish");
    for profile in rules.diet_profiles.values_mut() {
        *profile = BTreeMap::from([("oats".into(), 1000)]);
    }
    crate::fixtures::enrich(&mut rules, "oats");
    // The home's oats stand outside, so that it has room for all that is cured.
    let oats = good(&rules, "oats");
    rules.goods[oats].stacked_outside = true;
    let fishing = method_mut(&mut rules, "sea_fishing");
    only_output(fishing, "white_fish", 3650);
    fishing.resource = "none".into();
    let levels = [("sea_fishing", 1), ("fish_curing", 1)];
    let mut place = empty_fixture(&rules, farm(&rules, &levels, "pasture"));
    (place.pops[0].workers, place.pops[0].dependents) = (100, 0);
    place.pops[0].stock[good(&rules, "oats")] = 5000;
    stock(
        &rules,
        &mut place,
        0,
        &[("sea_salt", 1000), ("hardwood", 2000)],
    );
    let ledger =
        replay_place(&rules, &mut place, &land(1000), 530_000, date(770, 1, 1, 0)).unwrap();
    let [fish, cured] = ["white_fish", "cured_fish"].map(|id| good(&rules, id));
    let landed = ledger.gross_raw[fish];
    assert!(landed > 3000, "{landed}");
    // Ten fish give 3.7 lb, and not one is spoiled in the store.
    let made = ledger.gross_recipe[cured];
    assert!(
        (landed * 37 / 100 - 1..=landed * 37 / 100).contains(&made),
        "{made}"
    );
    assert_eq!(ledger.physical_loss[fish], 0);
}

#[test]
fn a_curer_works_in_the_evening_and_takes_no_reserve_but_fresh_food() {
    let rules = shipped();
    let curing = method(&rules, "fish_curing");
    let [fish, oats, cured] = ["white_fish", "oats", "cured_fish"].map(|id| good(&rules, id));
    let mut place = empty_fixture(&rules, farm(&rules, &[("fish_curing", 1)], "pasture"));
    (place.pops[0].workers, place.pops[0].dependents) = (100, 0);
    stock(
        &rules,
        &mut place,
        0,
        &[("sea_salt", 50), ("hardwood", 500)],
    );
    place.buildings[0].units = 100;
    // The food is less than the homes' thirty days.
    let food = [("white_fish", 100), ("oats", 20)];
    stock(&rules, &mut place, 0, &food);
    let mut case = Case::new(&rules, place);
    let store = Holding::Building(0);

    case.production.work[0][curing] = Ratio::from(1);
    for (hour, evening, made) in [
        (Hour::Noon, true, 0),
        (Hour::Evening, false, 0),
        (Hour::Evening, true, 33),
    ] {
        reckon(&rules, &mut case, evening);
        let kept = &case.protection.reserved_household[&store];
        assert_eq!(
            (kept[fish], kept[oats]),
            (if evening { 0 } else { 100 }, 20)
        );
        assert_eq!(case.protection.free[&store][oats], 0);
        case.day(&rules).run(day(), hour).unwrap();
        assert_eq!(case.ledger.gross_recipe[cured], made, "{hour:?} {evening}");
    }
    // By the morning the store and the home that owns it have it, and it is in the month's make.
    case.commit(&rules);
    let place = &case.place;
    assert_eq!(
        place.buildings[0].stock[cured] + place.pops[0].stock[cured],
        33
    );
    assert_eq!(case.make.made[0][cured], 33);
    assert_eq!(case.make.kept[0][cured], place.buildings[0].stock[cured]);
    assert_eq!(case.place.buildings[0].stock[oats], 20);
    case.finish(&rules);
}

/// CK-786 writes a home's first food record by the days on which its buildings made food, the evening's among them.
#[test]
fn what_the_keeper_makes_counts_as_the_days_food() {
    let rules = shipped();
    let mut place = empty_fixture(&rules, farm(&rules, &[("fish_curing", 1)], "pasture"));
    (place.pops[0].workers, place.pops[0].dependents) = (100, 0);
    let held = [("sea_salt", 50), ("hardwood", 500), ("white_fish", 100)];
    stock(&rules, &mut place, 0, &held);
    let mut case = Case::new(&rules, place);
    case.production.work[0][method(&rules, "fish_curing")] = Ratio::from(1);
    let homes = Households::new(&rules, &case.place).unwrap();
    let receipts = Receipts::new(&rules, &case.place);
    let mut food_made = FoodMade::new(&rules, &case.place, date(770, 12, 31, 0)).unwrap();
    keep_in_the_evening(
        &rules,
        &mut case.place,
        (day(), 0),
        &homes,
        &mut case.production,
        &mut case.pantries,
        receipts,
        &mut case.credit,
        &mut case.make,
        &mut case.ledger,
        &mut food_made,
        0,
    )
    .unwrap();
    assert!(case.ledger.gross_recipe[good(&rules, "cured_fish")] > 0);
    // The first of August is the only day with food.
    assert_eq!(food_made.spread(0, 1000).unwrap().first[7], 1000);
}

#[test]
fn a_mornings_recipe_leaves_the_salt_that_is_kept_for_the_curer() {
    let mut rules = shipped();
    let (dairy, curing) = (
        method(&rules, "butter_making"),
        method(&rules, "fish_curing"),
    );
    // Another method takes a pound of salt with each load of clay.
    let mut other = synthetic(RecipeInput::Good("clay".into()), 1);
    other.extra_inputs = vec![RecipeIngredient {
        input: RecipeInput::Good("sea_salt".into()),
        quantity: crate::ProductionRatio {
            numerator: 1,
            denominator: 1,
        },
    }];
    other.outputs_milli = BTreeMap::from([("mead".into(), 1000)]);
    method_mut(&mut rules, "butter_making").recipes = vec![other];
    let [salt, mead, cured] = ["sea_salt", "mead", "cured_fish"].map(|id| good(&rules, id));
    let levels = [("butter_making", 1), ("fish_curing", 1)];
    let mut place = empty_fixture(&rules, farm(&rules, &levels, "pasture"));
    // The home has its own wood and wants none of the farm's.
    place.pops[0].stock[good(&rules, "hardwood")] = 10_000;
    let mut case = Case::new(&rules, place);
    let held = [
        ("sea_salt", 200),
        ("clay", 1000),
        ("white_fish", 3000),
        ("hardwood", 500),
    ];
    stock(&rules, &mut case.place, 0, &held);
    case.ledger = PlaceLedger::new(&rules, &case.place).unwrap();
    reckon(&rules, &mut case, false);
    let of = |case: &Case, method: usize| case.protection.reserved_recipe[&(0, method)][salt];
    let (for_other, for_curer) = (of(&case, dairy), of(&case, curing));
    let free = case.protection.free[&Holding::Building(0)][salt];
    assert!(for_other > 0 && for_curer > 0);

    case.production.work[0][dairy] = Ratio::from(1000);
    case.production.work[0][curing] = Ratio::from(1000);
    case.day(&rules).run(day(), Hour::Noon).unwrap();
    assert_eq!(case.ledger.gross_recipe[mead], for_other + free);
    assert_eq!(case.ledger.gross_recipe[cured], 0);
    assert_eq!(of(&case, curing), for_curer);
    case.commit(&rules);
    reckon(&rules, &mut case, true);
    // Four pounds of cured fish to the pound of salt.
    let salted = of(&case, curing) * 4;
    case.day(&rules).run(day(), Hour::Evening).unwrap();
    assert!(salted > 0);
    assert_eq!(case.ledger.gross_recipe[cured], salted);
}

#[test]
fn a_curer_burns_only_what_lies_above_the_evenings_floor() {
    let rules = turf_rules();
    let curing = method(&rules, "fish_curing");
    let [wood, cured] = ["hardwood", "cured_fish"].map(|id| good(&rules, id));
    // The home that owns the farm lacks sixty loads for its thirty days; a load cures 200 lb.
    for (held, above) in [(40, 0), (60, 0), (61, 1), (62, 2)] {
        let mut place = two_homes(&rules, &[&[("fish_curing", 1)]]);
        let store = [
            ("hardwood", held),
            ("clay", 10),
            ("sea_salt", 500),
            ("white_fish", 2000),
        ];
        stock(&rules, &mut place, 0, &store);
        // Its neighbour has wood of its own, enough for the whole place.
        place.pops[1].stock[wood] = 120;
        let mut case = Case::new(&rules, place);
        reckon(&rules, &mut case, false);
        let claimed = case.protection.reserved_recipe.get(&(0, curing));
        assert_eq!(claimed.unwrap()[wood], 0);
        case.production.work[0][curing] = Ratio::from(100);
        case.day(&rules).run(day(), Hour::Noon).unwrap();
        assert_eq!(case.ledger.recipe_opened[wood], 0);
        reckon(&rules, &mut case, true);
        case.day(&rules).run(day(), Hour::Evening).unwrap();
        assert_eq!(case.ledger.recipe_opened[wood], above, "{held} loads");
        assert_eq!(case.ledger.gross_recipe[cured], 200 * above);
    }
}
