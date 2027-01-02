//! Tests for storage receipts.

use super::*;
use ck_sim::Canonical;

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
    place.pops[0].cells = population::Population::default();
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
    food_energy::draw_kcal(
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

#[test]
fn contract_payments_draw_ordinary_buildings_then_barns_then_granaries() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    let oats = good_at(&rules, "oats");
    place.pops[0].stock[oats] = 0;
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
    let mut assets = PlaceAssetStage::snapshot(place).unwrap();
    assert_eq!(
        contracts::draw_good(&mut assets, place, 0, oats, 10, &BTreeMap::new()),
        Some(10)
    );
    assert_eq!(place.buildings[2].stock[oats], 0);
    assert_eq!(place.buildings[1].stock[oats], 2);
    assert_eq!(place.buildings[0].stock[oats], 8);
}

#[test]
fn contract_receipts_fill_ordinary_buildings_then_granaries_then_barns() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    let oats = good_at(&rules, "oats");
    let (_, capacity) = pop_store_limits(
        &rules,
        place.pops[0].workers + place.pops[0].dependents,
        oats,
    )
    .unwrap();
    place.pops[0].stock[oats] =
        u64::try_from(capacity / u128::from(rules.goods[oats].volume_ml)).unwrap();
    let mut farm = place.buildings[0].clone();
    farm.stock.fill(0);
    receive_building(&rules, &mut farm, oats, u64::MAX).unwrap();
    farm.stock[oats] -= 10;
    let initial_farm = farm.stock[oats];
    let make_storage = |kind: &str, method: &str| {
        let row = StorageStart {
            kind: kind.into(),
            levels: 1,
            owner_type: "peasant".into(),
            method: method.into(),
        };
        let mut building = opening_storage(&rules, &place.pops, &row, "fixture", 0).unwrap();
        assert!(building.employment[0].add_sex_job("keepers", population::Sex::Man, 1));
        building
    };
    let barn = make_storage("barn", "timber_wattle");
    let granary = make_storage("granary", "raised_timber");
    place.buildings = vec![farm, barn, granary];
    let assets = PlaceAssetStage::snapshot(place).unwrap();
    let receipt = contracts::receive_good(&assets, &rules, place, 0, oats, 2_000, false).unwrap();
    assert_eq!((receipt.held, receipt.unplaced), (2_000, 0));
    assert_eq!(place.buildings[0].stock[oats], initial_farm + 10);
    assert_eq!(place.buildings[2].stock[oats], 1_428);
    assert_eq!(place.buildings[1].stock[oats], 562);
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
        assert!(building.employment[0].add_sex_job("keepers", population::Sex::Man, 1));
        building
    };
    let barn = make_storage("barn", "timber_wattle");
    let granary = make_storage("granary", "raised_timber");
    let mut buildings = vec![farm, barn, granary];
    assert_eq!(
        route_pop_surplus(
            &rules,
            &ck_economy::internal::food_plan::AlmsDay::default(),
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

#[test]
fn abandoned_storage_prefers_a_returning_original_owner() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(2);
    place.pops[1].kind = "noble".into();
    for pop in &mut place.pops {
        pop.workers = 1;
        pop.dependents = 0;
        pop.cells = population::Population::default();
        pop.cells.men.adults = 1;
        pop.employment = vec![Employment::default()];
    }
    let row = StorageStart {
        kind: "barn".into(),
        levels: 1,
        owner_type: "noble".into(),
        method: "timber_wattle".into(),
    };
    place.buildings = vec![opening_storage(&rules, &place.pops, &row, "fixture", 0).unwrap()];
    place.buildings[0].abandoned = true;
    let named = BTreeMap::from([("fixture".into(), vec![population::Population::default(); 2])]);
    place_hiring::fill_places(
        &rules,
        &mut state,
        &place_hiring::FillInputs {
            named: &named,
            nearby: &BTreeMap::new(),
            degree_hours: &BTreeMap::new(),
            placement: None,
        },
    )
    .unwrap();
    let place = &state.places[0];
    assert_eq!(place.buildings[0].employment[0].workers, 0);
    assert_eq!(place.buildings[0].employment[1].workers, 1);
    assert!(!place.buildings[0].abandoned);
    assert_eq!(place.buildings[0].heir, None);
}

#[test]
fn abandoned_storage_hires_an_heir_who_keeps_it_when_original_type_returns() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].employment = vec![Employment::default()];
    let row = StorageStart {
        kind: "barn".into(),
        levels: 1,
        owner_type: "noble".into(),
        method: "timber_wattle".into(),
    };
    place.buildings = vec![opening_storage(&rules, &place.pops, &row, "fixture", 0).unwrap()];
    place.buildings[0].abandoned = true;
    let named = BTreeMap::from([("fixture".into(), vec![population::Population::default()])]);
    place_hiring::fill_places(
        &rules,
        &mut state,
        &place_hiring::FillInputs {
            named: &named,
            nearby: &BTreeMap::new(),
            degree_hours: &BTreeMap::new(),
            placement: None,
        },
    )
    .unwrap();
    let mut state = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    let place = &mut state.places[0];
    assert!(!place.buildings[0].abandoned);
    assert_eq!(place.buildings[0].heir, Some(0));
    let mut noble = place.pops[0].clone();
    noble.kind = "noble".into();
    noble.employment = vec![Employment::default()];
    place.pops.push(noble);
    place.buildings[0].employment.push(Employment::default());
    assert_eq!(resolve_owner_shares(place, 0).unwrap(), [1000, 0]);
}

#[test]
fn surplus_prefers_the_larger_storage_owner_share() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let state = shipped_production_fixture(&rules);
    let mut pops = state.places[0].pops[..2].to_vec();
    for (pop, people) in pops.iter_mut().zip([30, 10]) {
        pop.kind = "peasant".into();
        pop.workers = people;
        pop.dependents = 0;
    }
    let start = StorageStart {
        kind: "granary".into(),
        levels: 1,
        owner_type: "peasant".into(),
        method: "raised_timber".into(),
    };
    let mut shared = opening_storage(&rules, &pops, &start, "test", 0).unwrap();
    let mut inherited = opening_storage(&rules, &pops, &start, "test", 1).unwrap();
    inherited.heir = Some(0);
    assert!(shared.employment[0].add_sex_job("keepers", population::Sex::Man, 1));
    assert!(inherited.employment[0].add_sex_job("keepers", population::Sex::Man, 1));
    let mut buildings = vec![shared, inherited];
    let oats = good_at(&rules, "oats");
    assert_eq!(
        route_pop_surplus(
            &rules,
            &ck_economy::internal::food_plan::AlmsDay::default(),
            &mut pops,
            &mut buildings,
            0,
            oats,
            100
        )
        .unwrap(),
        0
    );
    assert_eq!(buildings[0].stock[oats], 0);
    assert_eq!(buildings[1].stock[oats], 100);
}
