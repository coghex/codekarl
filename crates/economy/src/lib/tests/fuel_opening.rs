//! Tests for fuel opening.

use super::*;

#[test]
fn opening_cold_coverage_uses_held_survival_fuel_before_first_noon() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(2);
    for pop in &mut place.pops {
        pop.workers = 1;
        pop.dependents = 0;
        pop.stock.fill(0);
        pop.consumption.hearth_milli = 0;
    }
    let wood = good_at(&rules, "hardwood");
    place.pops[1].stock[wood] = 1000;
    initialize_cold_coverage(&rules, &mut state, &BTreeMap::new()).unwrap();
    assert_eq!(state.places[0].pops[0].cold_state.cover_pm, 0);
    assert!(state.places[0].pops[1].cold_state.cover_pm > 0);
    assert_eq!(state.places[0].pops[1].stock[wood], 1000);
}

#[test]
fn fuel_methods_respect_terrain_room_without_using_fields() {
    let mut rules = shipped_rules();
    with_farm_wood(&mut rules);
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let mut land = LandCounts {
        land_cells: BTreeMap::from([("forest".into(), 9), ("bog".into(), 5)]),
        fertility_pm: BTreeMap::new(),
        ..LandCounts::default()
    };
    let result = assign_building_levels(
        &rules,
        farm,
        5,
        &mut land,
        &mut 0,
        &mut StartDemand::fixture(&rules, 0, 100_000_000),
        &FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert_eq!(result.method_levels[..4], [0, 0, 2, 2]);
    assert_eq!(result.method_levels[4..].iter().sum::<u32>(), 0);
    assert_eq!(result.used_land, 0);
    assert!(land.fertility_pm.is_empty());
    let mut short = LandCounts {
        land_cells: BTreeMap::from([("forest".into(), 3)]),
        ..LandCounts::default()
    };
    let result = assign_building_levels(
        &rules,
        farm,
        1,
        &mut short,
        &mut 0,
        &mut StartDemand::fixture(&rules, 0, 100_000_000),
        &FarmlandQuality::uniform(550),
    )
    .unwrap();
    assert!(result.method_levels.iter().all(|count| *count == 0));
}

#[test]
fn fuel_and_crop_levels_do_not_add_an_emergency_breeding_floor() {
    let mut rules = shipped_rules();
    for levels in [vec![0, 0, 1, 1], vec![1, 0, 1, 0]] {
        flatten_pasture(&mut rules);
        let mut state = shipped_production_fixture(&rules);
        let place = &mut state.places[0];
        place.pops[0].consumption.necessities_pm = 400;
        place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        place.buildings[0].method_levels = levels;
        sync_levels(&rules, &mut place.buildings[0]);
        place.buildings[0].herds = vec![4, 4, 4];
        let mut ledger = DailyConsumptionLedger {
            butchered: vec![0; rules.goods.len()],
            lost: vec![0; rules.goods.len()],
            herd_slaughter: vec![0; 3],
            ..DailyConsumptionLedger::default()
        };
        butcher_emergency(&rules, place, 0, 1_000_000, &mut ledger).unwrap();
        assert!(ledger.herd_slaughter.iter().sum::<u64>() > 0);
        for (before, (after, slaughtered)) in [4_u64; 3]
            .into_iter()
            .zip(place.buildings[0].herds.iter().zip(&ledger.herd_slaughter))
        {
            assert_eq!(before, after + slaughtered);
        }
    }
}

#[test]
fn opening_fuel_levels_follow_need_and_terrain_room() {
    let mut rules = shipped_rules();
    with_farm_wood(&mut rules);
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let land = LandCounts {
        land_cells: BTreeMap::from([
            ("forest".into(), 8),
            ("bog".into(), 4),
            ("pasture".into(), 8),
        ]),
        fertility_pm: BTreeMap::from([("pasture".into(), 8000)]),
        ..LandCounts::default()
    };
    let candidates = level_candidates(
        &rules,
        farm,
        &land,
        0,
        &FarmlandQuality::uniform(550),
        &[0; 4],
        None,
        5,
        &[],
        None,
        (1, 1),
        None,
    )
    .unwrap();
    for (candidate, food, fuel) in [(0, 34_249_000, 0), (1, 0, 12_000_000), (2, 0, 11_200_000)] {
        let output = &candidates[candidate].output;
        let food_actual: u128 = output
            .iter()
            .map(|(index, units)| units * u128::from(rules.goods[*index].kcal))
            .sum();
        let fuel_actual: u128 = output
            .iter()
            .map(|(index, units)| rules.goods[*index].category_supplied("fuel", *units))
            .sum();
        assert_eq!((food_actual, fuel_actual), (food, fuel));
    }
    for (levels, expected) in [
        (1, [1, 0, 0, 0]),
        (2, [1, 0, 1, 0]),
        (3, [2, 0, 1, 0]),
        (4, [2, 0, 1, 1]),
    ] {
        let result = assign_building_levels(
            &rules,
            farm,
            levels,
            &mut land.clone(),
            &mut 0,
            &mut StartDemand::fixture(&rules, 124_759_331, 24_820_000),
            &FarmlandQuality::uniform(550),
        )
        .unwrap();
        assert_eq!(result.method_levels[..4], expected);
        assert_eq!(result.method_levels[4..].iter().sum::<u32>(), 0);
    }
    for (food, fuel, expected) in [
        (124_759_331, 24_820_000, vec![2, 0, 1, 1]),
        (124_759_331, 0, vec![4, 0, 0, 0]),
    ] {
        let result = assign_building_levels(
            &rules,
            farm,
            4,
            &mut land.clone(),
            &mut 0,
            &mut StartDemand::fixture(&rules, food, fuel),
            &FarmlandQuality::uniform(550),
        )
        .unwrap();
        assert_eq!(result.method_levels[..4], expected);
        assert_eq!(result.method_levels[4..].iter().sum::<u32>(), 0);
    }
    let mut limited = land.clone();
    limited.fertility_pm.insert("pasture".into(), 4000);
    let result = assign_building_levels(
        &rules,
        farm,
        4,
        &mut limited,
        &mut 0,
        &mut StartDemand::fixture(&rules, 124_759_331, 0),
        &FarmlandQuality::uniform(550),
    )
    .unwrap();
    assert_eq!(result.method_levels[..4], [2, 0, 0, 0]);
    assert_eq!(result.method_levels[4..].iter().sum::<u32>(), 0);
    assert_eq!(result.cut_for_room, Some(false));
}

#[test]
fn fuel_start_balances_demand_and_shares_available_methods() {
    let mut rules = shipped_rules();
    with_farm_wood(&mut rules);
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let land = |forest, bog| LandCounts {
        land_cells: BTreeMap::from([
            ("pasture".into(), 52),
            ("forest".into(), forest),
            ("bog".into(), bog),
        ]),
        fertility_pm: BTreeMap::from([("pasture".into(), 52_000)]),
        ..LandCounts::default()
    };
    for (forest, bog) in [(8, 0), (8, 4), (0, 0)] {
        let mut demand = StartDemand::fixture(&rules, 18_250_000, 3_650_000);
        let result = assign_building_levels(
            &rules,
            farm,
            26,
            &mut land(forest, bog),
            &mut 0,
            &mut demand,
            &FarmlandQuality::uniform(550),
        )
        .unwrap();
        assert_eq!(result.method_levels.iter().sum::<u32>(), 26);
        assert!(result.method_levels[2] <= forest / 4);
        assert!(result.method_levels[3] <= bog / 2);
        if forest + bog > 0 {
            assert!(result.method_levels[2] + result.method_levels[3] > 0);
        }
    }
    for levels in [1, 2, 24, 25, 26] {
        let result = assign_building_levels(
            &rules,
            farm,
            levels,
            &mut land(8, 4),
            &mut 0,
            &mut StartDemand::fixture(&rules, 18_250_000, 3_650_000),
            &FarmlandQuality::uniform(550),
        )
        .unwrap();
        assert_eq!(result.method_levels.iter().sum::<u32>(), levels);
        assert!(result.method_levels[2] <= 2 && result.method_levels[3] <= 2);
    }
}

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

#[test]
fn fuel_need_is_in_the_start_projection_but_unfunded_live_orders_are_empty() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.pops[0].workers = 500;
    place.pops[0].dependents = 0;
    place.pops[0].employment.clear();
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let wood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    let demand = StartDemand::new(&rules, &place.pops).unwrap();
    assert_eq!(
        (demand.food_need(), demand.fuel_need()),
        (438_000_000, 3_650_000)
    );
    assert_eq!((demand.orders()[wood], demand.orders()[peat]), (0, 0));
    assert_eq!(
        fuel::fuel_daily_need(&rules, &place.pops[0]).unwrap(),
        10_000
    );
    let orders = daily_market_orders(&rules, place).unwrap();
    assert_eq!((orders.buy_units[wood], orders.buy_units[peat]), (0, 0));
}
