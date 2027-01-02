//! Tests for fuel balances.

use super::*;

#[test]
fn fuel_orders_follow_price_and_abundant_fuels_settle_apart() {
    let mut rules = shipped_rules();
    fixtures::without_brushwood_fuel(&mut rules);
    flatten_pasture(&mut rules);
    let mut initial = shipped_production_fixture(&rules);
    let place = &mut initial.places[0];
    place.pops.truncate(1);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].employment.truncate(1);
    place.buildings.truncate(1);
    place.buildings[0].employment.truncate(1);
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    place.price_drift_carries = vec![0; rules.goods.len()];
    let wood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    place.buildings[0].stock[wood] = 100;
    let mut only_wood = initial.clone();
    assert!(
        daily_market_orders(&rules, &only_wood.places[0])
            .unwrap()
            .buy_units[peat]
            > 0
    );
    for _ in 0..1000 {
        update_daily_prices(&rules, &mut only_wood).unwrap();
    }
    let order = daily_market_orders(&rules, &only_wood.places[0]).unwrap();
    assert!(order.buy_units[wood] > 0);
    assert_eq!(order.buy_units[peat], 0);
    initial.places[0].buildings[0].stock[peat] = 100;
    for _ in 0..1000 {
        update_daily_prices(&rules, &mut initial).unwrap();
    }
    let place = &initial.places[0];
    let order = daily_market_orders(&rules, place).unwrap();
    assert_eq!(order.buy_units[wood], 0);
    assert!(order.buy_units[peat] > 0);
    assert!(place.prices_milli[wood] < rules.goods[wood].base_price * 1000);
    assert!(place.prices_milli[peat] < rules.goods[peat].base_price * 1000);
}
