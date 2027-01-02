//! The ground that buildings of the start stand on.

use ck_economy::{LandCounts, StorageStart};
use ck_economy_herds_upkeep::{building_footprint, can_build};
use ck_economy_opening::fixtures::method_starts::{Place, farm_of, farming, land};
use ck_economy_opening::internal::opening_storage;
use ck_economy_opening::{StartLocation, starting_state};
use ck_economy_world::fixtures::{place, shipped_rules, tiny_rules, tiny_start_data};
use std::collections::BTreeMap;

#[test]
fn a_cut_for_want_of_land_and_sea_is_reported_as_that() {
    // Farming is the only method and its field room is two levels: the two cut levels have no room, whatever they serve.
    let rules = farm_of(vec![farming("farming")], 0);
    let place = Place {
        land: land(2, 0),
        farm: 4,
        ..Place::new(50)
    };
    let (state, report) = place.start(&rules);
    let farm = state.places[0]
        .buildings
        .iter()
        .find(|building| building.kind == "farm")
        .unwrap();
    assert_eq!(farm.units, 10);
    assert_eq!(
        building_footprint(&rules, std::slice::from_ref(farm)).unwrap(),
        4000
    );
    assert!(
        report
            .iter()
            .any(|line| line.ends_with("cut levels 4 -> 2 (no method has enough land or sea)")),
        "{report:?}"
    );
}

#[test]
fn starting_footprints_are_saved_and_construction_obeys_the_smaller_cap() {
    let data = tiny_start_data();
    let location = StartLocation {
        id: "built".to_owned(),
        kind: "ringfort".to_owned(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".to_owned(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".to_owned(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    let rules = tiny_rules();
    let (state, report) =
        starting_state(&rules, &data, std::slice::from_ref(&location), 10).unwrap();
    assert!(report.is_empty());
    let place = &state.places[0];
    assert_eq!(place.prepared_m2, 22_200);
    assert_eq!(place.development_pm, 1000);
    let footprint = building_footprint(&rules, &place.buildings).unwrap();
    let mut switched = place.buildings.clone();
    switched[0].method_levels = vec![0, 1];
    assert_eq!(building_footprint(&rules, &switched).unwrap(), footprint);
    assert!(can_build(&rules, place, &location.land, 20_000).unwrap());
    assert!(!can_build(&rules, place, &location.land, 20_001).unwrap());

    let mut overbuilt_rules = rules;
    overbuilt_rules
        .footprint_m2_per_unit
        .insert("farm".to_owned(), 6_000);
    let (overbuilt, report) =
        starting_state(&overbuilt_rules, &data, std::slice::from_ref(&location), 10).unwrap();
    assert_eq!(
        report,
        [
            "built starts over building cap: footprint 30200 m², prepared 50200 m², max_buildable 22400 m²"
        ]
    );
    let place = &overbuilt.places[0];
    assert!(!can_build(&overbuilt_rules, place, &location.land, 0).unwrap());
    assert!(!can_build(&overbuilt_rules, place, &location.land, 1).unwrap());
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
