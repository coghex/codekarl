//! Tests for level paydays.

use super::*;

#[test]
fn manager_coverage_uses_working_levels() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[1];
    let mut working = building.level_records[0].clone();
    working.method = 0;
    working.paused = false;
    let mut paused = working.clone();
    paused.number = 1;
    paused.paused = true;
    building.level_records = vec![working, paused].into();
    building.levels = 2;
    building.method_levels.fill(0);
    building.method_levels[0] = 2;
    building.employment[0].jobs.insert("steward".into(), 1);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "demesne")
        .unwrap();
    assert_eq!(
        manager_factor(definition, building, &[0, 0, 0], 1).unwrap(),
        1000
    );
    building.level_records[0].paused = true;
    assert_eq!(
        manager_factor(definition, building, &[0, 0, 0], 1).unwrap(),
        u64::from(definition.penalty_pm)
    );
}

#[test]
fn a_building_derives_its_sums_from_levels_on_mixed_ground() {
    let rules = level_rules();
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let index =
        |id: &str| u32::try_from(farm.methods.iter().position(|m| m.id == id).unwrap()).unwrap();
    let (field, sea, wood, turf) = (
        index("mixed_farming"),
        index("sea_fishing"),
        index("woodcutting"),
        index("turf_cutting"),
    );
    // Crop, fuel and sea levels give no herd room; only each species' herding record adds grazing.
    let records = vec![
        level(0, field, Some("pasture"), 13),
        level(1, field, Some("forest"), 13),
        level(2, field, Some("bog"), 13),
        level(3, wood, Some("forest"), 13),
        level(4, turf, Some("bog"), 13),
        level(5, sea, None, 13),
        level(6, index("cattle_herding"), Some("pasture"), 13),
        level(7, index("pig_keeping"), Some("forest"), 13),
    ];
    let (suitability, grazing) = derive_level_sums(&rules, farm, &records).unwrap();
    let crops = |terrain: &str| u64::from(rules.suitability[terrain]["crops"]);
    let oats = good_at(&rules, "oats");
    // The field's oats are the crops of each level's own ground, added up.
    assert_eq!(
        suitability[field as usize][oats],
        1000 + crops("forest") + crops("bog")
    );
    assert_eq!(
        suitability[wood as usize][good_at(&rules, "hardwood")],
        u64::from(rules.suitability["forest"]["hardwood"])
    );
    assert_eq!(
        suitability[turf as usize][good_at(&rules, "peat")],
        u64::from(rules.suitability["bog"]["peat"])
    );
    assert_eq!(
        suitability[sea as usize][good_at(&rules, "white_fish")],
        1000
    );
    // Each herding record contributes only to its named species.
    let species = |animal: &str| {
        rules
            .herd_species
            .iter()
            .position(|s| s.animal == animal)
            .unwrap()
    };
    for (animal, expected) in [("cattle", 1000), ("pigs", 1000)] {
        assert_eq!(grazing[species(animal)], expected, "{animal}");
    }
    let without_sea = records
        .iter()
        .filter(|record| record.method != sea)
        .cloned()
        .collect::<Vec<_>>();
    let without_sea = derive_level_sums(&rules, farm, &without_sea).unwrap().1;
    assert_eq!(grazing, without_sea, "a sea level adds no grazing");
}
