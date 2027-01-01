//! Tests for opening land.

use super::*;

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

#[test]
fn farmland_quality_is_the_floored_mean_of_fertile_cells_only() {
    assert_eq!(mean_fertility(&LandCounts::default()).unwrap(), 0);
    assert_eq!(
        mean_fertility(&LandCounts {
            fertility_pm: BTreeMap::from([("pasture".to_owned(), 4)]),
            fertile_cells: 1,
            fertile_cells_by_terrain: BTreeMap::new(),
            ..LandCounts::default()
        })
        .unwrap(),
        4
    );
    assert_eq!(
        mean_fertility(&LandCounts {
            fertility_pm: BTreeMap::from([("pasture".to_owned(), 8), ("forest".to_owned(), 5),]),
            fertile_cells: 3,
            fertile_cells_by_terrain: BTreeMap::new(),
            ..LandCounts::default()
        })
        .unwrap(),
        4
    );
}

#[test]
fn terrain_score_beats_palette_order_and_ties_keep_palette_order() {
    let mut rules = tiny_rules();
    rules.terrain_order.push("forest".to_owned());
    rules.suitability.insert(
        "pasture".to_owned(),
        BTreeMap::from([("food".to_owned(), 100), ("crops".to_owned(), 100)]),
    );
    rules.suitability.insert(
        "forest".to_owned(),
        BTreeMap::from([("food".to_owned(), 900), ("crops".to_owned(), 900)]),
    );
    let method = &rules.buildings[0].methods[0];
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), 2), ("forest".to_owned(), 2)]),
        fertility_pm: BTreeMap::from([("pasture".to_owned(), 2000), ("forest".to_owned(), 2000)]),
        fertile_cells: 4,
        fertile_cells_by_terrain: BTreeMap::new(),
        sea: 0,
        ..Default::default()
    };
    assert_eq!(
        choose_terrain(
            &rules,
            method,
            &land,
            2000,
            &FarmlandQuality::of(&land).unwrap()
        )
        .as_deref(),
        Some("forest")
    );

    rules
        .suitability
        .get_mut("forest")
        .unwrap()
        .insert("food".to_owned(), 100);
    rules
        .suitability
        .get_mut("forest")
        .unwrap()
        .insert("crops".to_owned(), 100);
    assert_eq!(
        choose_terrain(
            &rules,
            method,
            &land,
            2000,
            &FarmlandQuality::of(&land).unwrap()
        )
        .as_deref(),
        Some("pasture")
    );
}
