//! Light for services (CK-801): the lamps, the light opened for them, and the month of it that a church keeps.

use ck_economy::Rules;
use ck_economy::contracts::PlaceEstateLocks;
use ck_economy::fixtures::church_light::{choir, even_rules, on};
use ck_economy::fixtures::good_at;
use ck_economy_production::internal::market::church_light;
use ck_economy_world::fixtures::meals::daily_consumption::run_daily_consumption_with_ledger;

/// A noon on 1 April with this heat at home, in thousandths of the near need, this light at home and three of tallow in the church. Returns
/// the tallow left in the church, the light opened there, and what it would order.
fn noon_with_three(rules: &Rules, heat_pm: u128, light: u64) -> (u64, u64, u64) {
    let tallow = good_at(rules, "tallow");
    let mut state = choir(rules, 25, &["monastery"]);
    let place = &mut state.places[0];
    let year = ck_economy::fuel::fuel_year_target(rules, place, &place.pops[0]).unwrap();
    let near = year * u128::from(rules.fuel_near_pm) / 1000;
    let today = ck_economy_consumption::fuel::fuel_daily_need_at(rules, &place.pops[0], 0).unwrap();
    assert!(today < near);
    place.pops[0].consumption.hearth_milli = u64::try_from(near * heat_pm / 1000).unwrap();
    place.pops[0].stock[good_at(rules, "beeswax")] = light;
    place.buildings[0].stock[tallow] = 3;
    run_daily_consumption_with_ledger(rules, &mut state, on(767, 4, 1)).unwrap();
    let place = &state.places[0];
    let orders = church_light::orders(rules, place, &PlaceEstateLocks::default(), 0, 2).unwrap();
    let order = orders.into_iter().find(|&(good, _)| good == tallow);
    let church = &place.buildings[0];
    (
        church.stock[tallow],
        church.recipe_state.church_light,
        order.map_or(0, |(_, units)| units),
    )
}

#[test]
fn a_home_that_is_short_takes_the_churchs_month_of_light() {
    let rules = even_rules();
    // Three months of heat and enough light at home: it takes the pound past the month, one lights the lamps, and nothing is ordered.
    assert_eq!(noon_with_three(&rules, 3000, 10), (1, 952, 0));
    // Half a month of heat, or no light: the home takes all three and the service is dark.
    assert_eq!(noon_with_three(&rules, 500, 10), (0, 0, 2));
    assert_eq!(noon_with_three(&rules, 3000, 0), (0, 0, 2));
    // At the near need itself the church keeps its month.
    assert_eq!(noon_with_three(&rules, 1000, 10), (1, 952, 0));
}
