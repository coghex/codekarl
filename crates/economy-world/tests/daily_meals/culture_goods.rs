//! Tests for culture goods.

use ck_economy::{EconomyState, fixtures};
use ck_economy_consumption::culture_goods;
use ck_economy_world::run_daily_consumption;
use ck_sim::{Canonical, Date};
use std::collections::BTreeMap;

#[test]
fn ck462_real_daily_consumption_records_food_use_by_culture_and_survives_reload() {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 1);
    let oats = fixtures::good(&rules, "oats");
    place.pops[0].stock[oats] = 100_000;
    let culture = place.pops[0].culture.clone();
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let entries = culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    let mut state = EconomyState {
        places: vec![place],
        culture_goods: BTreeMap::from([(culture.clone(), entries)]),
        culture_samples: BTreeMap::new(),
        ..EconomyState::default()
    };
    let date = Date {
        year: 768,
        month: 2,
        day: 2,
        hour: 12,
    };
    run_daily_consumption(&rules, &mut state, date).unwrap();
    let used = state.culture_goods[&culture][oats].used_year;
    assert!(used > 0, "the meal must credit actual food use");
    let saved = state.to_bytes().unwrap();
    let loaded = EconomyState::from_bytes(&saved).unwrap();
    assert_eq!(loaded.culture_goods[&culture][oats].used_year, used);
}

#[test]
fn household_salt_use_is_credited_to_its_culture_and_survives_reload() {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 1);
    let salt = fixtures::good(&rules, "sea_salt");
    place.pops[0].stock[salt] = 100;
    let culture = place.pops[0].culture.clone();
    let ids = rules
        .goods
        .iter()
        .map(|good| good.id.clone())
        .collect::<Vec<_>>();
    let entries = culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    let mut state = EconomyState {
        places: vec![place],
        culture_goods: BTreeMap::from([(culture.clone(), entries)]),
        culture_samples: BTreeMap::new(),
        ..EconomyState::default()
    };
    run_daily_consumption(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 2,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let used = state.culture_goods[&culture][salt].used_year;
    assert!(used > 0);
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.culture_goods[&culture][salt].used_year, used);
}
