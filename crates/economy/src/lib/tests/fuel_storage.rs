//! Tests for fuel storage.

use super::*;

#[test]
fn storehouse_refuses_private_fuel_but_accepts_communal_upkeep_wood() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut building = shipped_production_fixture(&rules)
        .places
        .remove(0)
        .buildings
        .remove(0);
    // A storehouse has no production-method records; use real accounts.
    building.kind = "storehouse".into();
    building.level_records.clear();
    building.method_levels.clear();
    building.stock.fill(0);
    building.storehouse_accounts = Some(empty_storehouse_accounts(&rules, 1));
    let before = building.stock.clone();
    for id in ["hardwood", "peat"] {
        assert_eq!(
            receive_storehouse(&rules, &mut building, Some(0), good_at(&rules, id), 3).unwrap(),
            3
        );
        assert_eq!(building.stock, before);
    }
    let wood = good_at(&rules, "hardwood");
    assert_eq!(
        receive_storehouse(&rules, &mut building, None, wood, 1).unwrap(),
        0
    );
    assert_eq!(
        building.storehouse_accounts.as_ref().unwrap().communal[wood],
        1
    );
    assert_eq!(
        receive_storehouse(&rules, &mut building, None, good_at(&rules, "peat"), 1).unwrap(),
        1
    );
}

#[test]
fn noon_draw_uses_opening_price_without_a_building_reserve() {
    let mut rules = shipped_rules();
    fixtures::without_brushwood_fuel(&mut rules);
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

#[test]
fn fuel_draw_uses_building_order_and_obeys_the_pop_cap() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.truncate(1);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.buildings[0].employment.truncate(1);
    let wood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    place.buildings[0].stock[wood] = 2;
    let mut second = place.buildings[0].clone();
    second.stock[wood] = 0;
    second.stock[peat] = 2;
    place.buildings.push(second);
    let prices: Vec<_> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    fuel::draw_and_burn(&rules, place, 0, &prices, &mut ledger).unwrap();
    assert_eq!(
        (
            place.pops[0].stock[wood],
            place.buildings[0].stock[wood],
            place.buildings[1].stock[peat]
        ),
        (2, 0, 0)
    );
    assert_eq!(place.pops[0].consumption.hearth_milli, 680);
    place.pops[0].consumption.hearth_milli = 0;
    place.pops[0].stock[wood] = 45;
    place.pops[0].stock[peat] = 0;
    place.buildings[0].stock[wood] = 2;
    place.buildings[1].stock[peat] = 0;
    rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == "peasant")
        .unwrap()
        .fuel_need_milli_day = 1000;
    fuel::draw_and_burn(&rules, place, 0, &prices, &mut ledger).unwrap();
    assert_eq!(place.buildings[0].stock[wood], 2);
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.hearth_milli = 0;
    fuel::draw_and_burn_with_owners(&rules, place, 0, &prices, &mut ledger, &[], &mut [], 0)
        .unwrap();
    assert_eq!(
        place.buildings[0].stock[wood], 2,
        "no owner rows means no building draw"
    );
}
