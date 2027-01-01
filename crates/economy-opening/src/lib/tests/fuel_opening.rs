//! Tests for fuel opening.

use super::*;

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
    assert_eq!(result.short, Some(Short::Need));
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
    assert_eq!(fuel_daily_need(&rules, &place.pops[0]).unwrap(), 10_000);
    let orders = daily_market_orders(&rules, place).unwrap();
    assert_eq!((orders.buy_units[wood], orders.buy_units[peat]), (0, 0));
}
