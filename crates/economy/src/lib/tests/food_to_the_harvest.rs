//! A home keeps the food that lasts it to its next harvest or payday, and offers the rest (CK-786, rule 7).

use super::*;
use crate::{
    fixtures::{good, place},
    food_energy::{FoodHistory, YearFood, household_burn},
};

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

/// Whatever the place's clock says, a meal counts the days ahead, and those to a cargo's arrival, from its own date.
#[test]
fn a_meal_by_itself_goes_by_its_own_date() {
    use crate::expedition_tests::{at, hours, the_plan, tick, two_places};
    let mut rules = fixtures::herd_rules();
    let mut state = two_places(&mut rules);
    let fish = good(&rules, "white_fish");
    let mut plan = the_plan(&rules, 6, 60);
    plan.wanted[fish] = 4;
    state
        .order_trade(&rules, 0, 0, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=12 {
        tick(&rules, &mut state, at(10, hour));
    }
    let clock = |day| ck_sim::GameTime::from_date(at(day, 12)).unwrap();
    let ahead = |day| {
        let mut place = state.places[0].clone();
        place.now = clock(day);
        food_energy::FoodAhead::of(&rules, &place, 0).unwrap()
    };
    // The cargo is on its way and arrives within the month, so that yesterday's plan is another one.
    assert!(ahead(11).cargo() > 0);
    assert_ne!(ahead(10), ahead(11));
    let eaten = |clock_day| {
        let mut state = state.clone();
        for place in &mut state.places {
            place.now = clock(clock_day);
        }
        run_daily_consumption(&rules, &mut state, at(11, 12)).unwrap();
        state
    };
    let right = eaten(11);
    assert!(right.places[0].pops[0].consumption.sustainability.is_some());
    assert!(eaten(10) == right);
    assert!(eaten(1) == right);
}
