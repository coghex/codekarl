//! Tests for storage opening.

use super::*;

#[test]
fn authored_empty_barn_starts_with_an_owner_keeper_and_granary_needs_owner() {
    let rules = shipped_rules();
    let mut pops = place(&rules, 1).pops;
    let authored = StorageStart {
        kind: "barn".into(),
        levels: 1,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    let mut buildings = vec![opening_storage(&rules, &pops, &authored, "test", 0).unwrap()];
    fill_starting_employment(&rules, &mut pops, &mut buildings);
    assert_eq!(buildings[0].employment[0].jobs.get("keepers"), Some(&1));
    assert!(buildings[0].stock.iter().all(|stock| *stock == 0));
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
            2_000
        )
        .unwrap(),
        572
    );
    assert_eq!(buildings[0].stock[oats], 1_428);
    let absent = StorageStart {
        kind: "granary".into(),
        owner_type: "noble".into(),
        method: "raised_timber".into(),
        ..authored
    };
    assert_eq!(
        opening_storage(&rules, &pops, &absent, "test", 3)
            .unwrap_err()
            .entry,
        "places.test.storage.3"
    );
}

#[test]
fn storage_footprints_contribute_to_place_land_use() {
    let rules = shipped_rules();
    let mut pops = place(&rules, 1).pops;
    pops[0].kind = "noble".into();
    let barn = StorageStart {
        kind: "barn".into(),
        levels: 2,
        owner_type: "noble".into(),
        method: "drystone".into(),
    };
    let granary = StorageStart {
        kind: "granary".into(),
        levels: 5,
        owner_type: "noble".into(),
        method: "raised_timber".into(),
    };
    let buildings = [
        opening_storage(&rules, &pops, &barn, "test", 0).unwrap(),
        opening_storage(&rules, &pops, &granary, "test", 1).unwrap(),
    ];
    assert_eq!(building_footprint(&rules, &buildings).unwrap(), 300);
}
