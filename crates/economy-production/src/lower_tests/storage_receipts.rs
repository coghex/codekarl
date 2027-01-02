//! Tests for storage receipts.

use crate::fixtures::{
    flatten_pasture, good_at, shipped_production_fixture, shipped_rules, sync_levels,
};
use crate::live_caps::{LiveCaps, building_good_cap, receive_building};
use crate::{BuildingForm, Employment, fixtures, fixtures as swap_tests, store_capacity_ml};
use ck_economy::internal::production_tests::overflow_routes::{
    route_pop_surplus, route_pop_surplus_aged,
};
use ck_economy::internal::production_tests::stock_receipts::receive_pop;
use ck_economy::internal::production_tests::workshop_earnings;
use std::collections::BTreeMap;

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
            &ck_economy::food_plan::AlmsDay::default(),
            &LiveCaps,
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
                    &ck_economy::food_plan::AlmsDay::default(),
                    &LiveCaps,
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
        let mut age = ck_economy::spoilage::Ages::default();
        age.set(key, 500);
        let (pops, buildings) = (&mut place.pops, &mut place.buildings);
        let lost = route_pop_surplus_aged(
            &rules,
            &ck_economy::food_plan::AlmsDay::default(),
            &LiveCaps,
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
    assert!(storage.employment[0].add_sex_job("keepers", ck_economy::population::Sex::Man, 1));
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
    assert!(storage.employment[0].add_sex_job("keepers", ck_economy::population::Sex::Man, 1));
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
