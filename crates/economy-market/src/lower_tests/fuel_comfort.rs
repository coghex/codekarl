//! Tests for fuel comfort.

use super::*;

#[test]
fn fuel_orders_choose_cheapest_per_unit_and_preserve_fractional_target() {
    let mut rules = shipped_rules();
    fixtures::without_brushwood_fuel(&mut rules);
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    let hardwood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    let pop = &mut place.pops[0];
    pop.workers = 100;
    pop.dependents = 0;
    pop.stock[hardwood] = 300;
    pop.stock[peat] = 100;
    ck_economy_consumption::fixtures::settle_the_rest(&rules, place, &["hardwood", "peat"]);
    ck_economy_consumption::fixtures::spare(&rules, place, 0, "wool", 100_000);
    let orders = daily_market_orders(&rules, place).unwrap();
    assert_eq!(
        (orders.buy_units[hardwood], orders.buy_units[peat]),
        (0, 514)
    );
    place.prices_milli[peat] = 8000;
    let orders = daily_market_orders(&rules, place).unwrap();
    assert_eq!(
        (orders.buy_units[hardwood], orders.buy_units[peat]),
        (308, 0)
    );
}
