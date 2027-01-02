//! A home keeps the food that lasts it to its next harvest or payday, and offers the rest (CK-786, rule 7).

use super::*;
use crate::fixtures::place;
use crate::food_energy::{FoodHistory, YearFood, household_burn};
use ck_economy::fixtures::good;

/// A home on the noon of 2 October that was paid a year of food the day before, and eats oats and barley in equal parts.
fn paid_yesterday() -> (Rules, PlaceState, u64) {
    let mut rules = shipped_rules();
    let diet = [("oats".to_owned(), 500), ("barley".to_owned(), 500)];
    rules.diet_profiles.insert("peasant".into(), diet.into());
    let mut place = place(&rules, 1);
    place.pops[0].stock.fill(0);
    place.now = ck_sim::GameTime::from_date(Date {
        year: 768,
        month: 10,
        day: 2,
        hour: 12,
    })
    .unwrap();
    let burn = household_burn(&rules, &place, 0).unwrap().total;
    let mut year = YearFood::default();
    year.first[9] = 365 * burn;
    place.pops[0].consumption.food_history = FoodHistory::of_year(&year, 10).unwrap();
    (rules, place, burn)
}

/// The kcal of the two grains the place offers for sale when the home holds these days of its burn of each.
fn offered(rules: &Rules, place: &PlaceState, burn: u64, days: [u64; 2]) -> u128 {
    let mut place = place.clone();
    let grains = ["oats", "barley"].map(|id| good(rules, id));
    for (grain, days) in grains.into_iter().zip(days) {
        place.pops[0].stock[grain] = (days * burn).div_ceil(rules.goods[grain].kcal);
    }
    let orders = daily_market_orders(rules, &place).unwrap();
    let kcal = |grain: usize| orders.sell_units[grain] * u128::from(rules.goods[grain].kcal);
    grains.into_iter().map(kcal).sum()
}

#[test]
fn a_home_offers_only_what_its_leanest_point_leaves_over() {
    let (rules, place, burn) = paid_yesterday();
    let unit = ["oats", "barley"].map(|id| u128::from(rules.goods[good(&rules, id)].kcal));
    let near = |kcal: u128, days: u64| {
        assert!(
            kcal.abs_diff(u128::from(days * burn)) <= unit[0] + unit[1],
            "{kcal} kcal are not {days} days of {burn}"
        );
    };
    // The target is 364 days, 182 of each grain. What is held above a grain's own part is offered.
    near(offered(&rules, &place, burn, [183, 182]), 1);
    near(offered(&rules, &place, burn, [365, 0]), 183);
    assert_eq!(offered(&rules, &place, burn, [181, 181]), 0);
}
