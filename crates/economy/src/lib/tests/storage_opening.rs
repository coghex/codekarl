//! Tests for storage opening.

use super::*;

#[test]
fn shipped_scenario_authors_seven_granaries() {
    use std::collections::BTreeSet;
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/scenarios/ireland-768/economy.toml");
    let data = ScenarioEconomy::load(path).unwrap();
    let granaries = data
        .places
        .iter()
        .flat_map(|(place, data)| {
            data.storage
                .iter()
                .filter(|row| row.kind == "granary")
                .map(move |row| (place.as_str(), row.levels, row.owner_type.as_str()))
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(
        granaries,
        BTreeSet::from([
            ("ailech", 2, "noble"),
            ("cashel", 1, "noble"),
            ("rathcroghan", 1, "noble"),
            ("lyons_hill", 1, "noble"),
            ("downpatrick", 1, "noble"),
            ("armagh", 1, "religious"),
            ("kildare", 1, "religious"),
        ])
    );
}

#[test]
fn authored_empty_barn_starts_with_an_owner_keeper_and_granary_needs_owner() {
    let rules = shipped_rules();
    let mut pops = fixtures::place(&rules, 1).pops;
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
            &food_plan::AlmsDay::default(),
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
fn shipped_storage_methods_and_keeper_places_are_data() {
    let rules = shipped_rules();
    for (id, levels, expected) in [("barn", 5, 5), ("granary", 5, 2), ("granary", 2, 1)] {
        let building = rules
            .buildings
            .iter()
            .find(|building| building.id == id)
            .unwrap();
        assert_eq!(building.build_methods.len(), 3);
        let pools = level_job_pools(building, &[levels]).unwrap();
        assert_eq!(pools.len(), 1);
        assert_eq!(pools[0].job.id, "keepers");
        assert_eq!(pools[0].places, expected);
    }
}

#[test]
fn storage_footprints_contribute_to_place_land_use() {
    let rules = shipped_rules();
    let mut pops = fixtures::place(&rules, 1).pops;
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

#[test]
fn storage_original_owners_share_by_people_and_heir_stays_owner() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let state = shipped_production_fixture(&rules);
    let mut pops = state.places[0].pops[..2].to_vec();
    for (pop, people) in pops.iter_mut().zip([30, 10]) {
        pop.kind = "noble".into();
        pop.workers = people;
        pop.dependents = 0;
    }
    let mut barn = state.places[0].buildings[0].clone();
    barn.kind = "barn".into();
    barn.storage = Some(StorageIdentity {
        owner_type: "noble".into(),
    });
    barn.form = BuildingForm::Drystone;
    barn.employment = vec![Employment::default(); 2];
    let mut buildings = vec![barn];
    assert_eq!(
        resolve_owner_shares_for(&pops, &mut buildings, 0).unwrap(),
        [750, 250]
    );
    buildings[0].heir = Some(1);
    assert_eq!(
        resolve_owner_shares_for(&pops, &mut buildings, 0).unwrap(),
        [0, 1000]
    );
}

#[test]
fn loaded_storage_validates_its_owner_type_and_construction_method() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    for pop in &mut place.pops {
        pop.employment = vec![Employment::default()];
    }
    let row = StorageStart {
        kind: "barn".into(),
        levels: 1,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    place.buildings = vec![opening_storage(&rules, &place.pops, &row, "fixture", 0).unwrap()];
    let mut decoded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    validate_level_records(&rules, &decoded).unwrap();
    decoded.places[0].buildings[0].form = BuildingForm::Masonry;
    validate_level_records(&rules, &decoded).unwrap();
    decoded.places[0].buildings[0].storage = None;
    assert!(validate_level_records(&rules, &decoded).is_err());
}

#[test]
fn storage_identity_and_standing_levels_survive_a_save() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let storage = &mut state.places[0].buildings[0];
    storage.kind = "granary".into();
    storage.storage = Some(StorageIdentity {
        owner_type: "religious".into(),
    });
    storage.form = BuildingForm::Timber;
    storage.levels = 5;
    storage.units = 0;
    storage.level_records.clear();
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    let storage = &loaded.places[0].buildings[0];
    assert_eq!(storage.levels, 5);
    assert_eq!(storage.units, 0);
    assert_eq!(storage.storage.as_ref().unwrap().owner_type, "religious");
    assert_eq!(storage.form, BuildingForm::Timber);
}

#[test]
fn scenario_storage_rows_are_independent_and_name_invalid_entries() {
    let mut data = tiny_start_data();
    let placed: StartOverride = toml::from_str(
        r#"[[storage]]
kind = "barn"
levels = 3
owner_type = "noble"
method = "drystone"
[[storage]]
kind = "granary"
levels = 2
owner_type = "religious"
method = "raised_timber"
"#,
    )
    .unwrap();
    data.places.insert("fort".into(), placed);
    data.validate("scenario").unwrap();
    data.places.get_mut("fort").unwrap().storage[0].levels = 0;
    assert_eq!(
        data.validate("scenario").unwrap_err().entry,
        "places.fort.storage.0"
    );
}
