//! Shipped level sizes, suitability and resource rules.

use super::*;
use std::{fs, path::Path};

// ---------------------------------------------------------------- the shipped rules

#[test]
fn the_shipped_rules_start_every_level_on_a_method_or_cut_and_report_it() {
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    let farm = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    // Enough people for ten levels (CK-815).
    let place = Place {
        land: land(AMPLE, 0),
        farm: 10,
        ..Place::new(200)
    };
    // With no sea cell the fishing method has no room; land can also hold herds.
    let counts = place.levels(&rules);
    assert_eq!(farm.methods[0].id, "mixed_farming");
    assert_eq!(counts["farm"][1], 0);
    assert_eq!(
        counts["farm"]
            .iter()
            .zip(&farm.methods)
            .map(|(count, method)| count * method.size_units)
            .sum::<u32>(),
        50
    );
}

#[test]
fn opening_places_only_five_unit_methods() {
    let mut small = farming("small");
    small.size_units = 1;
    let rules = farm_of(vec![small, farming("farming")], 4);
    let (counts, _) = place_levels(&rules, &peasants(&rules, 50), land(8, 0), &[("farm", 2)]);
    assert_eq!(counts[0], vec![0, 2]);
}

#[test]
fn method_size_is_required_and_positive() {
    let mut rules = farm_of(vec![farming("farming")], 4);
    rules.buildings[0].methods[0].size_units = 0;
    assert!(
        rules
            .validate("fixture")
            .unwrap_err()
            .entry
            .ends_with("size_units")
    );

    let source = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
    )
    .unwrap();
    let missing = source.replacen("size_units=5\n", "", 1);
    assert!(toml::from_str::<Rules>(&missing).is_err());
}

#[test]
fn material_suitability_does_not_depend_on_terrain() {
    let mut dig = farming("dig");
    dig.resource = "clay".into();
    dig.cells_per_level = Some(2);
    dig.serves = "materials".into();
    let rules = farm_of(vec![dig], 4);
    rules.validate("fixture").unwrap();
    let method = &rules.buildings[0].methods[0];
    assert_eq!(
        method_suitability_pm(&rules, &rules.buildings[0], method, "oats", None),
        1000
    );
}

#[test]
fn resource_free_method_uses_no_ground_or_cells() {
    let mut processing = farming("processing");
    processing.resource = "none".into();
    let mut rules = farm_of(vec![processing], 4);
    rules.validate("fixture").unwrap();
    let method = &rules.buildings[0].methods[0];
    assert_eq!(
        method_suitability_pm(&rules, &rules.buildings[0], method, "oats", None),
        1000
    );
    let candidates = level_candidates(
        &rules,
        &rules.buildings[0],
        &land(0, 0),
        0,
        &FarmlandQuality::uniform(1000),
        &[0],
        None,
        5,
        &[],
        None,
        (1, 1),
        None,
    )
    .unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].terrain, None);
    let shipped =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    let farm = shipped
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let mut no_resource = farm.methods[0].clone();
    no_resource.resource = "none".into();
    assert!(!herd_supplies(&shipped, farm, "beef"));
    assert_eq!(
        method_suitability_pm(&shipped, farm, &no_resource, "beef", None),
        1000
    );
    rules.buildings[0].methods[0].cells_per_level = Some(1);
    assert!(
        rules
            .validate("fixture")
            .unwrap_err()
            .entry
            .ends_with("cells_per_level")
    );
}
