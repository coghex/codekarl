//! Tests for storage receipts.

use ck_economy::StorageStart;
use ck_economy::fixtures::{flatten_pasture, good_at, shipped_production_fixture, shipped_rules};
use ck_economy_consumption::clothing::draw;
use ck_economy_opening::internal::opening_storage;

#[test]
fn clothing_draw_uses_working_buildings_before_barns() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let clothing = rules
        .goods
        .iter()
        .position(|good| good.clothing_person_days > 0)
        .unwrap();
    for good in &mut rules.goods {
        good.clothing_person_days = 0;
    }
    rules.goods[clothing].clothing_person_days = 1;
    rules.goods[clothing].volume_ml = 1;
    rules.goods[clothing].pop_limit_milli = 1_000_000;
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].cells = ck_economy::population::Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].stock.fill(0);
    let mut farm = place.buildings[0].clone();
    farm.stock.fill(0);
    farm.stock[clothing] = 100;
    let row = StorageStart {
        kind: "barn".into(),
        levels: 1,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    let mut barn = opening_storage(&rules, &place.pops, &row, "fixture", 0).unwrap();
    barn.stock[clothing] = 500;
    place.buildings = vec![barn, farm];
    let owners = vec![vec![1000, 0, 0]; 2];
    let mut allowances = vec![vec![0; rules.goods.len()]; place.pops.len()];
    draw(
        &rules,
        place,
        0,
        &vec![1_000; rules.goods.len()],
        &owners,
        &mut allowances,
    )
    .unwrap();
    assert_eq!(place.buildings[1].stock[clothing], 0);
    assert_eq!(place.buildings[0].stock[clothing], 235);
}

#[test]
fn food_draw_uses_barns_before_granary_reserves() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    let oats = good_at(&rules, "oats");
    place.pops[0].stock.fill(0);
    let mut farm = place.buildings[0].clone();
    farm.stock.fill(0);
    farm.stock[oats] = 5;
    let make_storage = |kind: &str, method: &str, stock| {
        let row = StorageStart {
            kind: kind.into(),
            levels: 1,
            owner_type: "peasant".into(),
            method: method.into(),
        };
        let mut building = opening_storage(&rules, &place.pops, &row, "fixture", 0).unwrap();
        building.stock[oats] = stock;
        building
    };
    let granary = make_storage("granary", "raised_timber", 8);
    let barn = make_storage("barn", "timber_wattle", 7);
    place.buildings = vec![granary, barn, farm];
    let owners = vec![vec![1000, 0, 0]; 3];
    let mut allowances = vec![vec![0; rules.goods.len()]; place.pops.len()];
    ck_economy_consumption::food_energy::draw_kcal(
        &rules,
        place,
        0,
        &owners,
        &mut allowances,
        u128::from(rules.goods[oats].kcal) * 10,
    )
    .unwrap();
    assert_eq!(place.buildings[2].stock[oats], 0);
    assert_eq!(place.buildings[1].stock[oats], 2);
    assert_eq!(place.buildings[0].stock[oats], 8);
}
