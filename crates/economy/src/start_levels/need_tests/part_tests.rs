//! CK-669: a building does its own part of the place's food and orders first, then works for the whole place.

use std::collections::BTreeSet;

use super::*;
use crate::opening_level_selection::Opening;

mod hungry_tests;

/// Food that ten people need 1,000 units of in a year, and ale, which is only ever ordered. The farm has a one-unit
/// method for one worker for each `(good, units a year)`.
fn food_and_ale(methods: &[(&str, u64)]) -> Rules {
    let mut rules = rules_of(
        &[("food", 8760, 0, NONE), ("ale", 0, 0, NONE)],
        &[("food", 1000)],
    );
    making(&mut rules, methods);
    rules
}

fn making(rules: &mut Rules, methods: &[(&str, u64)]) {
    let goods = methods.iter().map(|(good, _)| (1, *good));
    with_methods(rules, &goods.collect::<Vec<_>>());
    for (method, (good, units)) in rules.buildings[0].methods.iter_mut().zip(methods) {
        method.size_units = 1;
        method.annual_output = BTreeMap::from([((*good).to_owned(), *units)]);
    }
}

/// Ten people whose yearly order is `order`.
fn ten_ordering(rules: &Rules, order: &[u128]) -> StartDemand {
    let mut demand = ten(rules);
    demand.order = order.to_vec();
    demand.target_order = order.to_vec();
    demand
}

/// The goods of a farm's levels in the order `units` units are given to them.
fn filled(rules: &Rules, units: u32, demand: &mut StartDemand) -> Vec<String> {
    let farm = &rules.buildings[0];
    let site = Site {
        rules,
        building: farm,
        quality_pm: &crate::FarmlandQuality::uniform(1000),
        culture: None,
        calendar: (768, 9),
    };
    let mut land = LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".to_owned(), 10_000)]),
        ..LandCounts::default()
    };
    let mut budget = crate::land_claims::LandBudget::new(&land);
    let mut ground = Ground {
        land: &mut land,
        sea: 0,
        budget: Some(&mut budget),
        free: None,
        hands: None,
    };
    let mut placing = Placing::new(&site, units, &mut ground, None).unwrap();
    placing
        .fill(&site, units, &mut ground, demand, None)
        .unwrap();
    let levels = placing.finish(&site).unwrap().level_records;
    levels
        .iter()
        .map(|record| farm.methods[record.method as usize].annual_output.keys())
        .map(|goods| goods.cloned().collect())
        .collect()
}

#[test]
fn a_building_fills_its_part_then_its_part_of_the_orders_then_the_place() {
    let first = food_and_ale(&[("food", 250), ("ale", 100)]);
    let mut demand = ten_ordering(&first, &[0, 200]);
    demand.begin_building(&first, 4, 8);
    assert_eq!(
        filled(&first, 4, &mut demand),
        ["food", "food", "ale", "food"]
    );
    // The last building's part is all that is left. With half of it the ale would come after one level of food.
    let second = food_and_ale(&[("food", 125), ("ale", 50)]);
    demand.begin_building(&second, 4, 4);
    assert_eq!(
        filled(&second, 4, &mut demand),
        ["food", "food", "ale", "ale"]
    );
    assert_eq!(
        demand.target_need(),
        (demand.food_need(), demand.fuel_need())
    );
}

#[test]
fn a_level_scores_by_the_whole_need_however_small_the_part() {
    let rules = food_and_ale(&[("food", 100), ("food", 500)]);
    let farm = &rules.buildings[0];
    let candidates = [candidate(0, &[(0, 100)]), candidate(1, &[(0, 500)])];
    let alone = ten_ordering(&rules, &[0, 0]);
    let mut demand = alone.clone();
    demand.begin_building(&rules, 1, 20);
    assert_eq!(demand.choose(&rules, farm, &candidates, &[0, 0]), Some(1));
    for level in &candidates {
        assert_eq!(
            demand.score(&rules, farm, level),
            alone.score(&rules, farm, level)
        );
    }
    // The part of 50 units only says when the building stops choosing for food.
    demand.provide(&rules, &vec![(0, 50)]);
    assert_eq!(demand.choose(&rules, farm, &candidates, &[0, 0]), None);
}

#[test]
fn a_raise_finds_the_building_on_the_whole_and_leaves_it_there() {
    let rules = food_and_ale(&[("food", 250), ("ale", 100)]);
    let farm = &rules.buildings[0];
    let mut demand = ten_ordering(&rules, &[0, 100]);
    demand.begin_building(&rules, 5, 10);
    let candidates = [candidate(0, &[(0, 1)]), candidate(1, &[(1, 1)])];
    demand.provide(&rules, &vec![(0, 1000), (1, 100)]);
    assert!(demand.go_to_whole());
    assert_eq!(demand.choose(&rules, farm, &candidates, &[0, 0]), None);
    demand.raise(&rules);
    demand.provide(&rules, &vec![(0, 999), (1, 99)]);
    assert_eq!(demand.choose(&rules, farm, &candidates, &[0, 0]), Some(0));
    demand.provide(&rules, &vec![(0, 1)]);
    assert_eq!(demand.choose(&rules, farm, &candidates, &[0, 0]), Some(1));
    demand.provide(&rules, &vec![(1, 1)]);
    assert_eq!(demand.choose(&rules, farm, &candidates, &[0, 0]), None);
    assert!(!demand.go_to_whole());
}

#[test]
fn the_share_is_by_the_units_left_after_the_herds() {
    let mut rules = food_and_ale(&[("food", 250), ("ale", 100)]);
    rules.goods[0].vitamin_c_mg = 10;
    let mut horses = rules.buildings[0].methods[0].clone();
    horses.id = "horse_herding".to_owned();
    horses.size_units = 2;
    horses.herding_land_size = Some(0);
    rules.buildings[0].methods.push(horses);
    let opening = |reserved_horse: Option<usize>| Opening {
        kind: "farm",
        units: 4,
        building: &rules.buildings[0],
        culture: None,
        calendar: (768, 9),
        reserved_horse,
        excluded_species: BTreeSet::new(),
    };
    let mut land = LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".to_owned(), 10_000)]),
        ..LandCounts::default()
    };
    let mut budget = crate::land_claims::LandBudget::new(&land);
    let mut ground = Ground {
        land: &mut land,
        sea: 0,
        budget: Some(&mut budget),
        free: None,
        hands: None,
    };
    let [first, second] = [opening(Some(2)), opening(None)].map(|opening| {
        let quality = crate::FarmlandQuality::uniform(1000);
        let site = opening.site(&rules, &quality);
        let placing = Placing::new(&site, 4, &mut ground, opening.reserved_horse).unwrap();
        placing.free_units(&opening)
    });
    assert_eq!((first, second), (2, 4));
    // Of ten people's 8,760,000 kcal, 300 ale and 146,000 mg of vitamin C a third, where opening units would give half.
    let mut demand = ten_ordering(&rules, &[0, 300]);
    demand.begin_building(&rules, first, first + second);
    let own = demand.own.as_ref().unwrap();
    assert_eq!(own.kcal, 2_920_000);
    assert_eq!(own.order, [0, 100]);
    assert_eq!(food(&demand).part(0), 48_666);
}

/// A farm that can only catch 50 fish a level, at a place where another catch gives everybody all they eat in the only
/// month with fish, so that not even hungry people eat more (CK-701). Half of the order of 200 is the farm's own.
fn full_room() -> (Rules, StartDemand) {
    let mut rules = fish_rules();
    rules.goods[1].vitamin_d_ug = 0;
    let other = rules.buildings[0].methods[1].clone();
    making(&mut rules, &[("poor", 50)]);
    let mut demand = ten_ordering(&rules, &[0, 0, 200]);
    demand.provide_by_month(&rules, &other, &vec![(1, 7440)], &Vec::new());
    demand.begin_building(&rules, 5, 10);
    let level = candidate(0, &[(2, 50)]);
    assert_eq!(demand.score(&rules, &rules.buildings[0], &level), 0);
    assert!(demand.provided_need().0 < demand.own.as_ref().unwrap().kcal);
    (rules, demand)
}

#[test]
fn a_building_no_food_level_helps_fills_its_part_of_the_orders() {
    let (rules, mut demand) = full_room();
    assert_eq!(filled(&rules, 2, &mut demand), ["poor", "poor"]);
    assert!(demand.own.is_some());
    assert_eq!(demand.target_need().0, demand.food_need());
}

#[test]
fn a_building_leaves_an_unmet_part_for_the_places_orders_before_a_raise() {
    let (rules, mut demand) = full_room();
    assert_eq!(filled(&rules, 3, &mut demand), ["poor", "poor", "poor"]);
    assert!(demand.own.is_none());
    assert_eq!(demand.provided_goods()[2], 150);
    assert_eq!(demand.target_need().0, demand.food_need());
}
