//! Tests for storage receipts.

use super::*;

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
    clothing::draw(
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
    let mut assets = contracts::PlaceAssetStage::snapshot(place).unwrap();
    assert_eq!(
        assets.draw_good(place, 0, oats, 10, &BTreeMap::new()),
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
    let assets = contracts::PlaceAssetStage::snapshot(place).unwrap();
    let receipt = assets
        .receive_good(&rules, place, 0, oats, 2_000, false)
        .unwrap();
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
            &food_plan::AlmsDay::default(),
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
fn ck821_surplus_enters_a_workshop_or_camp_only_if_it_has_use_for_it() {
    // The smithy belongs to its smiths. The camp belongs to the other household, and the labourers only work there.
    for (kind, job, id, enters) in [
        ("smithy", "smiths", "oats", 0),
        ("smithy", "smiths", "charcoal", 4),
        ("smithy", "smiths", "iron_tools", 4),
        ("lumber_camp", "fellers", "oats", 0),
        ("lumber_camp", "fellers", "hardwood", 4),
    ] {
        let rules = shipped_rules();
        let mut place = fixtures::place(&rules, 2);
        place.pops[0].kind = "labourer".into();
        let mut building = swap_tests::building_state(&rules, kind, 1, 2);
        building.method_levels[0] = 1;
        sync_levels(&rules, &mut building);
        building.heir = Some(1);
        let hands = Employment {
            workers: 1,
            jobs: BTreeMap::from([(job.into(), 1)]),
            ..Employment::default()
        };
        building.employment[0] = hands.clone();
        place.pops[0].employment = vec![hands];
        place.pops[1].employment = vec![Employment::default()];
        let good = good_at(&rules, id);
        let mut buildings = vec![building];
        route_pop_surplus(
            &rules,
            &food_plan::AlmsDay::default(),
            &mut place.pops,
            &mut buildings,
            0,
            good,
            4,
        )
        .unwrap();
        assert_eq!(buildings[0].stock[good], enters, "{kind} {id}");
        if kind == "smithy" && id == "oats" {
            // Two places have 200 litres beside the room for the tools. 500 pounds of iron leave 100 of them, for 166 pounds of bone.
            // Tools and what lies outside find their room as before.
            buildings[0].stock[good_at(&rules, "wrought_iron")] = 500;
            for (id, enters) in [("bone", 166), ("iron_tools", 100), ("hardwood", 4)] {
                let good = good_at(&rules, id);
                let offered = if id == "bone" { 200 } else { enters };
                route_pop_surplus(
                    &rules,
                    &food_plan::AlmsDay::default(),
                    &mut place.pops,
                    &mut buildings,
                    0,
                    good,
                    offered,
                )
                .unwrap();
                assert_eq!(buildings[0].stock[good], enters, "{id} beside iron");
            }
        }
    }
    // What a recipe leaves beside its main good is made too.
    let rules = shipped_rules();
    let buttermilk = good_at(&rules, "buttermilk");
    assert!(workshop_earnings::makes(&rules, "farm", buttermilk));
}

#[test]
fn ck821_what_a_smithy_refuses_goes_on_with_its_age_or_is_lost_once() {
    let rules = shipped_rules();
    for (id, ready) in [
        ("oats", true),
        ("oats", false),
        ("brushwood", true),
        ("brushwood", false),
    ] {
        let good = good_at(&rules, id);
        let key = u32::try_from(good).unwrap();
        let mut place = fixtures::place(&rules, 2);
        for (slot, pop) in place.pops.iter_mut().enumerate() {
            pop.stock.fill(0);
            if slot == 0 || !ready {
                receive_pop(&rules, pop, good, 1_000_000).unwrap();
            }
        }
        let smithy = swap_tests::add_building(&rules, &mut place, "smithy", 1);
        // Walls of wattle would use brushwood.
        place.buildings[smithy].form = BuildingForm::Timber;
        place.buildings[smithy].method_levels[0] = 1;
        swap_tests::own(&mut place, smithy, 0, 1);
        let before = place.pops[1].stock[good];
        let mut age = spoilage::Ages::default();
        age.set(key, 500);
        let (pops, buildings) = (&mut place.pops, &mut place.buildings);
        let lost = route_pop_surplus_aged(
            &rules,
            &food_plan::AlmsDay::default(),
            pops,
            buildings,
            0,
            good,
            1,
            &mut age,
        )
        .unwrap();
        assert_eq!(buildings[smithy].stock[good], 0, "{id}");
        assert_eq!(pops[1].stock[good] - before, u64::from(ready), "{id}");
        assert_eq!(lost, u64::from(!ready), "{id}");
        let moved = pops[1].consumption.stock_spoilage.get(key);
        assert_eq!(moved, if ready { 500 } else { 0 }, "{id}");
    }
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
            &food_plan::AlmsDay::default(),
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

#[test]
fn barn_and_granary_receipts_obey_capacity_goods_and_keepers() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let state = shipped_production_fixture(&rules);
    let mut storage = state.places[0].buildings[0].clone();
    let oats = good_at(&rules, "oats");
    let barley = good_at(&rules, "barley");
    let beef = good_at(&rules, "beef");
    let hardwood = good_at(&rules, "hardwood");
    let cattle = good_at(&rules, "cattle");
    storage.kind = "barn".into();
    storage.levels = 1;
    // Storage buildings have no production-method records.
    storage.level_records.clear();
    storage.method_levels.clear();
    storage.stock.fill(0);
    storage.employment.fill(Employment::default());
    assert_eq!(
        receive_building(&rules, &mut storage, oats, 10).unwrap(),
        10
    );
    assert!(storage.employment[0].add_sex_job("keepers", population::Sex::Man, 1));
    assert_eq!(store_capacity_ml(&rules, &storage).unwrap(), 50_000_000);
    assert_eq!(
        receive_building(&rules, &mut storage, oats, 2_000).unwrap(),
        572
    );
    assert_eq!(storage.stock[oats], 1_428);
    assert_eq!(
        receive_building(&rules, &mut storage, hardwood, 1).unwrap(),
        0,
        "CK-499 admits wood for the barn's maintenance"
    );
    assert_eq!(storage.stock[hardwood], 1);
    assert_eq!(
        receive_building(&rules, &mut storage, cattle, 1).unwrap(),
        1
    );
    storage.kind = "granary".into();
    storage.levels = 2;
    storage.stock.fill(0);
    assert_eq!(store_capacity_ml(&rules, &storage).unwrap(), 100_000_000);
    assert_eq!(
        receive_building(&rules, &mut storage, oats, 1_000).unwrap(),
        0
    );
    assert_eq!(
        receive_building(&rules, &mut storage, barley, 2_000).unwrap(),
        143
    );
    storage.employment.fill(Employment::default());
    assert_eq!(receive_building(&rules, &mut storage, oats, 1).unwrap(), 1);
    assert_eq!(storage.stock[oats], 1_000);
    assert!(storage.employment[0].add_sex_job("keepers", population::Sex::Man, 1));
    storage.levels = 5;
    storage.stock.fill(0);
    assert_eq!(store_capacity_ml(&rules, &storage).unwrap(), 250_000_000);
    assert_eq!(receive_building(&rules, &mut storage, beef, 1).unwrap(), 1);
    assert_eq!(
        receive_building(&rules, &mut storage, oats, 1_000).unwrap(),
        0
    );
    assert_eq!(
        receive_building(&rules, &mut storage, barley, 10_000).unwrap(),
        7_429
    );
}

#[test]
fn standing_levels_keep_volume_and_per_good_stock_capacity_without_workers() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let state = shipped_production_fixture(&rules);
    let mut farm = state.places[0].buildings[0].clone();
    let cow_milk = good_at(&rules, "cow_milk");
    let volume = store_capacity_ml(&rules, &farm).unwrap();
    let good = building_good_cap(&rules, &farm, cow_milk).unwrap();
    assert!(volume > 0 && good > 0);
    farm.employment.fill(Employment::default());
    for record in &mut farm.level_records {
        record.paused = true;
    }
    assert_eq!(store_capacity_ml(&rules, &farm).unwrap(), volume);
    assert_eq!(building_good_cap(&rules, &farm, cow_milk).unwrap(), good);
}
