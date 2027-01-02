//! Whole-day fuel storage test (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use ck_economy_market::internal::testing::daily_market_orders;

use super::*;

#[test]
fn noon_draw_uses_opening_price_without_a_building_reserve() {
    let mut rules = shipped_rules();
    without_brushwood_fuel(&mut rules);
    flatten_pasture(&mut rules);
    let wool_index = good_at(&rules, "wool");
    rules.goods[wool_index].stacked_outside = true;
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.truncate(1);
    place.pops[0].employment.truncate(1);
    place.buildings[0].employment.truncate(1);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.buildings[0].employment[0] = Employment {
        workers: 1,
        jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { men: 1, women: 0 })]),
        labour: BTreeMap::new(),
    };
    place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
    prepare_test_people(place);
    place.pops[0].stock[wool_index] = 1000;
    place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
    place.pops[0].consumption.ticking_carries = vec![0; rules.goods.len()];
    place.pops[0].consumption.hearth_milli = 500;
    let wood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    place.buildings[0].stock[wood] = 1;
    place.buildings[0].stock[peat] = 1;
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    place.prices_milli[peat] = 6999;
    place.price_drift_carries = vec![0; rules.goods.len()];
    let orders = daily_market_orders(&rules, place).unwrap();
    assert_eq!(
        (
            orders.buy_units[peat],
            orders.sell_units[wood],
            orders.sell_units[peat]
        ),
        (9, 0, 1)
    );
    run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let place = &state.places[0];
    // The unassigned peat is now offered, so the price step sees one unit of supply.
    assert_eq!(place.prices_milli[peat], 7139);
    assert_eq!(place.pops[0].consumption.hearth_milli, 480);
    assert_eq!(
        (
            place.pops[0].stock[peat],
            place.buildings[0].stock[wood],
            place.buildings[0].stock[peat]
        ),
        (1, 0, 0)
    );
}
