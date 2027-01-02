//! Keeping work after supper (CK-792): what noon leaves to it, what it works on, and that it stands or falls with the meal.

use super::*;
use crate::{EconomyState, contracts::ContractBook, fixtures, swap_tests, tests};
use std::collections::BTreeMap;

#[path = "evening_keeping_tests/room.rs"]
pub(crate) mod room;
#[path = "evening_keeping_tests/salted_orders.rs"]
mod salted_orders;

fn at(day: u8, hour: u8) -> Date {
    Date {
        year: 768,
        month: 6,
        day,
        hour,
    }
}

/// Everyone eats oats and lacks nothing by it, so that no home takes fresh food before the keeping work, and the first method of a farm yields a year of `raw`.
pub(crate) fn rules(raw: &str, a_year: u64) -> Rules {
    let mut rules = fixtures::rules();
    tests::flatten_pasture(&mut rules);
    for profile in rules.diet_profiles.values_mut() {
        *profile = BTreeMap::from([("oats".into(), 1000)]);
    }
    fixtures::enrich(&mut rules, "oats");
    let method = method(&rules, "mixed_farming");
    let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    let method = &mut farm.unwrap().methods[method];
    method.producer = Some("peasant_labour".into());
    method.annual_output = BTreeMap::from([(raw.into(), a_year)]);
    method.made_by.clear();
    method.byproducts.clear();
    method.weight_byproducts.clear();
    rules
}

fn method(rules: &Rules, id: &str) -> usize {
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = farm.unwrap().methods.iter();
    methods.position(|method| method.id == id).unwrap()
}

pub(crate) fn farm(
    rules: &Rules,
    levels: &[(&str, u32)],
    hands: u64,
    stock: &[(&str, u64)],
) -> PlaceState {
    let mut place = fixtures::place(rules, 1);
    // Enough for three months, so that the home does not draw the farm's fresh food for its store.
    place.pops[0].stock[fixtures::good(rules, "oats")] = 5000;
    let farm = swap_tests::add_building(rules, &mut place, "farm", 1);
    swap_tests::own(&mut place, farm, 0, hands);
    let building = &mut place.buildings[farm];
    building.method_levels.fill(0);
    for &(id, count) in levels {
        building.method_levels[method(rules, id)] = count;
    }
    tests::sync_levels(rules, building);
    for &(id, units) in stock {
        building.stock[fixtures::good(rules, id)] = units;
    }
    tests::prepare_test_people(&mut place);
    place
}

const STORES: [(&str, u64); 2] = [("sea_salt", 50), ("hardwood", 20)];

fn day_of_work() -> Fraction {
    Fraction::integer(1)
}

fn work(
    rules: &Rules,
    place: &PlaceState,
    days: &[(u32, Fraction)],
    factors: &[u16],
) -> Vec<EveningWork> {
    let building = &place.buildings[0];
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut left = vec![Vec::new(); farm.unwrap().methods.len()];
    for (level, days) in days {
        let record = building
            .level_records
            .iter()
            .find(|record| record.number == *level)
            .unwrap();
        left[record.method as usize].push((*level, days.clone()));
    }
    let tools = vec![Fraction::integer(1); building.level_records.len()];
    work_left(rules, building, 0, &left, factors, &tools).unwrap()
}

/// Works the rows and returns the evening's row of the ledger.
fn keep(
    rules: &Rules,
    place: &mut PlaceState,
    book: &ContractBook,
    rows: &[EveningWork],
) -> daily_ledger::Segment {
    let prices = place.prices_milli.clone();
    let opening = total_stored_goods(rules, place).unwrap();
    let kept = work_place(rules, place, book, &prices, at(6, 18), rows, opening, 0);
    kept.unwrap().segment
}

#[test]
fn another_recipe_of_the_method_works_at_noon_and_leaves_the_rest() {
    let mut rules = rules("oats", 0);
    let dairy = method(&rules, "butter_making");
    let kind = rules.buildings.iter().position(|kind| kind.id == "farm");
    let kind = kind.unwrap();
    // Half a day turns a load of linen into cloth.
    rules.buildings[kind].methods[dairy]
        .recipes
        .push(crate::Recipe {
            input: crate::RecipeInput::Good("linen".into()),
            input_units: 1,
            input_denominator: 1,
            extra_inputs: Vec::new(),
            physical_byproducts: Vec::new(),
            work_milli: 500,
            outputs_milli: BTreeMap::from([("mead".into(), 1000)]),
            season: None,
        });
    let linen = fixtures::good(&rules, "linen");
    let mut store = STORES.to_vec();
    store.push(("cow_milk", 1000));
    let mut place = farm(&rules, &[("butter_making", 1)], 1, &store);
    let prices = place.prices_milli.clone();
    let definition = rules.buildings[kind].clone();
    let building = &place.buildings[0];
    let pools = crate::level_job_pools(&definition, &building.method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| ((0, 0, pool.job.id.clone()), pool.places * 1_000_000))
        .collect();
    let book = ContractBook::default();
    let rates = daily_recipe::recipe_credit_rates(&rules, &definition).unwrap();
    let morning = |place: &PlaceState| {
        daily_stage::plan_place_morning(&rules, place, &book, &prices, 6, &today).unwrap()
    };

    // In the morning the store has milk and no linen: nothing is bound.
    let mut plans = morning(&place);
    assert!(plans[0].recipes.recipes.is_empty());
    assert!(
        plans[0]
            .recipes
            .reservation
            .stock
            .iter()
            .all(|&units| units == 0)
    );
    let whole = plans[0].level_work[dairy][0].1.clone();
    // One load comes at the market, and the pass after it takes half a day.
    place.buildings[0].stock[linen] = 1;
    plans[0]
        .process_reserved(&rules, &mut place, 0, &prices, 6, &[1000], &rates)
        .unwrap();
    let left = whole.sub(&Fraction::ratio(1, 2)).unwrap();
    assert_eq!(plans[0].level_work[dairy][0].1, left);
    let one = [Fraction::integer(1)];
    let rows = work_left(
        &rules,
        &place.buildings[0],
        0,
        &plans[0].level_work,
        &[1000],
        &one,
    );
    let rows = rows.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].work.value().unwrap(), left);

    // Linen that lies there in the morning is bound as before, and the milk is not.
    place.buildings[0].stock[linen] = 1;
    let plans = morning(&place);
    let bound = &plans[0].recipes.reservation.stock;
    assert_eq!((bound[linen], bound.iter().sum::<u64>()), (1, 1));
}

#[test]
fn each_level_keeps_its_own_work_and_factor() {
    let rules = rules("oats", 0);
    let mut store = STORES.to_vec();
    store.push(("cow_milk", 1000));
    let place = farm(&rules, &[("butter_making", 2)], 2, &store);
    let butter = |days: [u128; 2], factors: [u16; 2]| {
        let mut place = place.clone();
        // A twenty-fifth of a day is half a pound of butter.
        let days = days.map(|parts| Fraction::ratio(parts * 2, 25));
        let [first, second] = days;
        let rows = work(&rules, &place, &[(0, first), (1, second)], &factors);
        keep(&rules, &mut place, &ContractBook::default(), &rows);
        place.buildings[0].current_made[fixtures::good(&rules, "butter")]
    };
    assert_eq!(butter([6, 4], [1000, 1000]), 10);
    assert_eq!(butter([6, 4], [1000, 500]), 8);
    assert_eq!(butter([6, 4], [500, 1000]), 7);
    assert_eq!(butter([6, 0], [1000, 1000]), 6);
}

#[test]
fn a_curer_and_a_salter_share_one_unit_of_salt() {
    let rules = rules("oats", 0);
    let made = |levels: &[(&str, u32)]| {
        let store = [
            ("sea_salt", 1),
            ("hardwood", 20),
            ("white_fish", 100),
            ("beef", 100),
        ];
        let mut place = farm(&rules, levels, 2, &store);
        place.salted_meat_orders = 1000;
        let days = place.buildings[0]
            .level_records
            .iter()
            .map(|record| (record.number, day_of_work()))
            .collect::<Vec<_>>();
        let rows = work(&rules, &place, &days, &vec![1000; days.len()]);
        keep(&rules, &mut place, &ContractBook::default(), &rows);
        let farm = &place.buildings[0];
        assert_eq!(farm.stock[fixtures::good(&rules, "sea_salt")], 0);
        ["cured_fish", "salted_meat"].map(|id| {
            farm.current_made
                .get(fixtures::good(&rules, id))
                .copied()
                .unwrap_or(0)
        })
    };
    assert_eq!(made(&[("fish_curing", 1)]), [4, 0]);
    assert_eq!(made(&[("meat_salting", 1)]), [0, 5]);
    let [cured, salted] = made(&[("fish_curing", 1), ("meat_salting", 1)]);
    assert!(cured * 250 + salted * 200 <= 1000, "{cured} and {salted}");
    assert!(cured + salted > 0);
}

#[test]
fn an_amount_is_saved_exactly() {
    for value in [
        Fraction::integer(0),
        Fraction::integer(3),
        Fraction::ratio(22, 7),
    ] {
        let saved = SavedAmount::new(&value).unwrap();
        let read = SavedAmount::from_bytes(&saved.to_bytes().unwrap()).unwrap();
        assert_eq!(read.value().unwrap(), value);
    }
}
