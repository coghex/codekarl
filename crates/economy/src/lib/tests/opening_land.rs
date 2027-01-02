//! Tests for opening land.

use super::*;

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
