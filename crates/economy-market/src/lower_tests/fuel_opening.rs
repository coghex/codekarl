//! Tests for fuel opening.

use super::*;
use ck_economy_consumption::internal::opening::building_supply_protection;

#[test]
fn fuel_sale_protects_inputs_without_a_building_reserve() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.truncate(1);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].employment.truncate(1);
    place.buildings[0].employment.truncate(1);
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let wood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    place.buildings[0].stock[wood] = 1000;
    place.buildings[0].stock[peat] = 1;
    let (_, protected) = building_supply_protection(&rules, place, &place.prices_milli).unwrap();
    let reserved = protected[0][wood];
    assert!(reserved > 0);
    place.buildings[0].stock[wood] = reserved + 1;
    let orders = daily_market_orders(&rules, place).unwrap();
    assert_eq!((orders.sell_units[wood], orders.sell_units[peat]), (1, 1));
    place.buildings[0].stock[wood] = reserved;
    let orders = daily_market_orders(&rules, place).unwrap();
    assert_eq!((orders.sell_units[wood], orders.sell_units[peat]), (0, 1));
}
