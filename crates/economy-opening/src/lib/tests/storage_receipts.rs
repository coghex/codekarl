//! Tests for storage receipts.

use super::*;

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
            &LiveCaps,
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
