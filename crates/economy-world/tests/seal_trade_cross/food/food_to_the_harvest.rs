//! A home keeps the food that lasts it to its next harvest or payday, and offers the rest (CK-786, rule 7).

use ck_economy_consumption::internal::testing::cargo_ahead;

use crate::common::tick;
use crate::{TradeOrders as _, fixtures, fixtures::good, food_energy, run_daily_consumption};

/// Whatever the place's clock says, a meal counts the days ahead, and those to a cargo's arrival, from its own date.
#[test]
fn a_meal_by_itself_goes_by_its_own_date() {
    use crate::expedition_tests::{at, hours, the_plan};
    use ck_economy_consumption::fixtures::expeditions::two_places;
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
    assert!(cargo_ahead(&ahead(11)) > 0);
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
