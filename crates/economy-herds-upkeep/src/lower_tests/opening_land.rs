//! Tests for opening land: shelter and the ground that can carry buildings.

use crate::fixtures::tiny_rules;
use crate::*;
use std::collections::BTreeMap;

#[test]
fn natural_shelter_uses_literal_weighted_counts_across_three_terrains() {
    let mut rules = tiny_rules();
    rules.shelter_pm.insert("forest".to_owned(), 75);
    let land = LandCounts {
        land_cells: BTreeMap::from([
            ("pasture".to_owned(), 18),
            ("forest".to_owned(), 12),
            ("bog".to_owned(), 22),
        ]),
        ..LandCounts::default()
    };

    // (18 × 50 + 12 × 75 + 22 × 10) / 1000 = 2.02, floored to 2.
    assert_eq!(natural_shelter(&rules, &land).unwrap(), 2);
}

#[test]
fn buildable_area_uses_all_land_and_scales_with_checked_development() {
    let rules = tiny_rules();
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), 1)]),
        fertility_pm: BTreeMap::new(),
        fertile_cells: 0,
        fertile_cells_by_terrain: BTreeMap::new(),
        sea: 0,
        ..Default::default()
    };
    assert_eq!(max_buildable_m2(&rules, 1000, &land).unwrap(), 20_300);
    assert_eq!(max_buildable_m2(&rules, 500, &land).unwrap(), 10_150);
    assert_eq!(max_buildable_m2(&rules, 2000, &land).unwrap(), 40_600);
    let mixed = LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), 2), ("bog".to_owned(), 3)]),
        ..land.clone()
    };
    assert_eq!(max_buildable_m2(&rules, 1000, &mixed).unwrap(), 21_050);
    let huge = LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), u32::MAX)]),
        ..land
    };
    let mut huge_rules = rules.clone();
    huge_rules
        .buildable_per_cell_m2
        .insert("pasture".to_owned(), u64::MAX);
    assert!(max_buildable_m2(&huge_rules, u32::MAX, &huge).is_err());
}
