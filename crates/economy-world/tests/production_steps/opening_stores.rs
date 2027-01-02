//! Barns and granaries of the opening: what they take, and what their keepers are offered.

use ck_economy::internal::food_plan::AlmsDay;
use ck_economy::population::Sex;
use ck_economy::wages::pop_minimum_wage;
use ck_economy::{EconomyState, FarmlandQuality, StorageStart, validate_wage_state};
use ck_economy_consumption::internal::opening::{LiveCaps, receive_building};
use ck_economy_consumption::internal::testing::commit_wage_offers;
use ck_economy_opening::internal::opening_storage;
use ck_economy_production::internal::opening::route_pop_surplus;
use ck_economy_world::fixtures::{
    flatten_pasture, good_at, shipped_production_fixture, shipped_rules,
};
use ck_sim::Canonical;

#[test]
fn storage_keeper_offer_uses_highest_eligible_household_minimum() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(2);
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1_000)
        .collect();
    for (pop, food_part) in place.pops.iter_mut().zip([1_000, 500]) {
        pop.kind = "peasant".into();
        pop.consumption.food_part_pm = food_part;
    }
    let minima = place
        .pops
        .iter()
        .map(|pop| pop_minimum_wage(&rules, &place.prices_milli, pop, &pop.kind).unwrap())
        .collect::<Vec<_>>();
    assert!(minima[0] > minima[1]);
    let expected = minima[0];
    let row = StorageStart {
        kind: "barn".into(),
        levels: 1,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    place.buildings = vec![opening_storage(&rules, &place.pops, &row, "test", 0).unwrap()];
    commit_wage_offers(
        &rules,
        place,
        None,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    assert_eq!(
        place.buildings[0].wage_offers.get("keepers"),
        Some(&expected)
    );
    place.buildings[0].abandoned = true;
    for pop in &mut place.pops {
        pop.workers = 0;
        pop.dependents = 0;
    }
    commit_wage_offers(
        &rules,
        place,
        None,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    assert_eq!(place.buildings[0].wage_offers.get("keepers"), Some(&0));
    let mut restored = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    validate_wage_state(&rules, &restored).unwrap();
    restored.places[0].buildings[0].wage_offers.clear();
    assert!(validate_wage_state(&rules, &restored).is_err());
}

#[test]
fn surplus_fills_owned_buildings_then_granaries_then_barns() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let state = shipped_production_fixture(&rules);
    let mut pops = state.places[0].pops.clone();
    let oats = good_at(&rules, "oats");
    let mut farm = state.places[0].buildings[0].clone();
    farm.stock.fill(0);
    receive_building(&rules, &mut farm, oats, u64::MAX).unwrap();
    assert!(farm.stock[oats] >= 10);
    farm.stock[oats] -= 10;
    let original_farm = farm.stock[oats];
    let make_storage = |kind: &str, method: &str| {
        let start = StorageStart {
            kind: kind.into(),
            levels: 1,
            owner_type: "peasant".into(),
            method: method.into(),
        };
        let mut building = opening_storage(&rules, &pops, &start, "test", 0).unwrap();
        assert!(building.employment[0].add_sex_job("keepers", Sex::Man, 1));
        building
    };
    let barn = make_storage("barn", "timber_wattle");
    let granary = make_storage("granary", "raised_timber");
    let mut buildings = vec![farm, barn, granary];
    assert_eq!(
        route_pop_surplus(
            &rules,
            &AlmsDay::default(),
            &LiveCaps,
            &mut pops,
            &mut buildings,
            0,
            oats,
            2_000
        )
        .unwrap(),
        0
    );
    assert_eq!(buildings[0].stock[oats], original_farm + 10);
    assert_eq!(buildings[2].stock[oats], 1_428);
    assert_eq!(buildings[1].stock[oats], 562);
}
