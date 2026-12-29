//! Material moves.

use super::*;

#[test]
fn saved_material_move_keeps_paused_claims_and_releases_sources() {
    let (mut rules, mut place) = fixture(100, "oats");
    let farm = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    farm.methods[0].resource = "clay".into();
    farm.methods[0].id = "clay_digging".into();
    farm.methods[0].cells_per_level = Some(2);
    farm.methods[1].resource = "quality_stone".into();
    farm.methods[1].id = "quarrying".into();
    farm.methods[1].cells_per_level = Some(2);
    place.buildings.truncate(1);
    let mut paused = crate::tests::level(0, 0, None, 13);
    paused.paused = true;
    let working = crate::tests::level(1, 0, None, 13);
    place.buildings[0].level_records = vec![paused, working].into();
    let farm = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let land = LandCounts {
        material_pm: BTreeMap::from([("clay".into(), 4002), ("quality_stone".into(), 2000)]),
        ..Default::default()
    };
    let records = &place.buildings[0].level_records;
    assert!(
        !saved_grounds_fit(
            &rules,
            &place,
            &land,
            farm,
            &[],
            &farm.methods[0],
            &[None],
            &[]
        )
        .unwrap()
    );
    assert!(
        saved_grounds_fit(
            &rules,
            &place,
            &land,
            farm,
            &[&records[0]],
            &farm.methods[0],
            &[None],
            &[]
        )
        .unwrap()
    );
    assert!(
        saved_grounds_fit(
            &rules,
            &place,
            &land,
            farm,
            &[],
            &farm.methods[1],
            &[None],
            &[]
        )
        .unwrap()
    );
}

fn live_material_move_fixture() -> (Rules, PlaceState, LandCounts) {
    let (mut rules, mut place) = fixture(100, "oats");
    for good in ["clay", "quarry_stone"] {
        rules.seasons.insert(
            good.into(),
            vec![84, 84, 84, 84, 83, 83, 83, 83, 83, 83, 83, 83],
        );
    }
    for kind in ["farm", "other"] {
        let def = rules
            .buildings
            .iter_mut()
            .find(|item| item.id == kind)
            .unwrap();
        def.methods[0].resource = "none".into();
        def.methods[1].id = "clay_digging".into();
        def.methods[1].resource = "clay".into();
        def.methods[1].cells_per_level = Some(2);
        def.methods[1].size_units = def.methods[0].size_units;
        def.methods[2].id = "quarrying".into();
        def.methods[2].resource = "quality_stone".into();
        def.methods[2].cells_per_level = Some(2);
        def.methods[2].size_units = def.methods[0].size_units;
        def.methods[3] = def.methods[0].clone();
        def.methods[3].id = "crop".into();
        def.methods[3].resource = "usable_land".into();
        def.methods[3].herding = None;
    }
    for (index, building) in place.buildings.iter_mut().enumerate() {
        building.abandoned = false;
        building.heir = Some(0);
        building.level_records = if index == 0 {
            vec![crate::tests::level(0, 0, None, 13)].into()
        } else {
            vec![
                crate::tests::level(0, 1, None, 13),
                crate::tests::level(1, 1, None, 13),
                crate::tests::level(2, 3, Some("pasture"), 13),
            ]
            .into()
        };
        building.levels = u32::try_from(building.level_records.len()).unwrap();
        let def = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap();
        building.units = building.levels * def.methods[0].size_units;
        building.method_levels.fill(0);
        if index == 0 {
            building.method_levels[0] = 1;
        } else {
            building.method_levels[1] = 2;
            building.method_levels[3] = 1;
        }
        test_offers(def, building);
    }
    let land = LandCounts {
        material_pm: BTreeMap::from([("clay".into(), 4002), ("quality_stone".into(), 2000)]),
        land_cells: BTreeMap::from([("pasture".into(), 100)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 100_000)]),
        ..Default::default()
    };
    (rules, place, land)
}

#[test]
fn live_material_moves_refuse_overclaim_and_release_only_the_source_layer() {
    let (rules, mut place, land) = live_material_move_fixture();
    let prices = place.prices_milli.clone();
    let crop_fertility = Usage::new(&rules, &place).unwrap().by_ground["pasture"];
    assert!(crop_fertility > 0);
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    for (building, target, month) in [(0, 1, 1), (1, 2, 2), (0, 1, 3)] {
        let entry = &mut place.buildings[building];
        let source = &entry.level_records[0];
        entry.planned_move = Some(crate::PlannedMove {
            ore_claims: Vec::new(),
            records_version: entry.records_version,
            sources: vec![crate::PlannedSource {
                number: source.number,
                method: source.method,
                ground: source.ground.clone(),
            }],
            target,
            grounds: vec![None],
            feeders: Vec::new(),
            downsize: None,
        });
        run_place_switches(
            &rules,
            &mut place,
            &land,
            Date {
                year: 768,
                month,
                day: 1,
                hour: 12,
            },
            &prices,
            &mut ledger,
            0,
        )
        .unwrap();
        let usage = Usage::new(&rules, &place).unwrap();
        assert_eq!(usage.by_ground["pasture"], crop_fertility);
        match month {
            1 => assert_eq!(place.buildings[0].level_records[0].method, 0),
            2 => {
                assert_eq!(usage.materials["clay"], 2000);
                assert_eq!(usage.materials["quality_stone"], 2000);
            }
            _ => assert_eq!(usage.materials["clay"], 4000),
        }
    }
}

#[test]
fn material_placement_floors_the_decoded_cell_total() {
    let (rules, _) = fixture(100, "oats");
    let mut def = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .clone();
    def.methods[0].resource = "clay".into();
    def.methods[0].cells_per_level = Some(2);
    let usage = Usage {
        free: std::sync::Arc::default(),
        by_ground: BTreeMap::new(),
        cells: BTreeMap::new(),
        materials: BTreeMap::new(),
    };
    for (amount, expected) in [(3999, 1), (4002, 2)] {
        let land = LandCounts {
            material_pm: BTreeMap::from([("clay".into(), amount)]),
            ..Default::default()
        };
        assert_eq!(
            capacity_grounds(
                &rules,
                &def,
                &land,
                &crate::FarmlandQuality::of(&land).unwrap(),
                &usage,
                &[],
                &def.methods[0],
                2
            )
            .len(),
            expected
        );
    }
}

#[test]
fn material_capacity_releases_source_and_keeps_layers_independent() {
    let (rules, _) = fixture(100, "oats");
    let mut def = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .clone();
    def.methods[0].resource = "clay".into();
    def.methods[0].cells_per_level = Some(2);
    let source = crate::tests::level(0, 0, None, 13);
    let land = LandCounts {
        material_pm: BTreeMap::from([("clay".into(), 4002), ("quality_stone".into(), 2000)]),
        ..Default::default()
    };
    let usage = Usage {
        free: std::sync::Arc::default(),
        by_ground: BTreeMap::new(),
        cells: BTreeMap::new(),
        materials: BTreeMap::from([("clay".into(), 4000)]),
    };
    assert!(
        capacity_grounds(
            &rules,
            &def,
            &land,
            &crate::FarmlandQuality::of(&land).unwrap(),
            &usage,
            &[],
            &def.methods[0],
            1
        )
        .is_empty()
    );
    assert_eq!(
        capacity_grounds(
            &rules,
            &def,
            &land,
            &crate::FarmlandQuality::of(&land).unwrap(),
            &usage,
            &[&source],
            &def.methods[0],
            2
        ),
        vec![None]
    );
    let mut quarry = def.methods[0].clone();
    quarry.resource = "quality_stone".into();
    assert_eq!(
        capacity_grounds(
            &rules,
            &def,
            &land,
            &crate::FarmlandQuality::of(&land).unwrap(),
            &usage,
            &[],
            &quarry,
            1
        ),
        vec![None]
    );
}

#[test]
fn capacity_ground_selection_releases_sources_then_reserves_each_target() {
    let (rules, _) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let one = crate::tests::level(0, 0, Some("pasture"), 13);
    let two = crate::tests::level(1, 0, Some("pasture"), 13);
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 4)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 4_000)]),
        fertile_cells: 4,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 4)]),
        sea: 0,
        ..Default::default()
    };
    let usage = Usage {
        free: std::sync::Arc::default(),
        by_ground: BTreeMap::from([("pasture".into(), 4_000)]),
        cells: BTreeMap::new(),
        materials: BTreeMap::new(),
    };
    let grounds = capacity_grounds(
        &rules,
        def,
        &land,
        &crate::FarmlandQuality::of(&land).unwrap(),
        &usage,
        &[&one, &two],
        &def.methods[0],
        3,
    );
    assert_eq!(
        grounds,
        vec![Some("pasture".into()), Some("pasture".into())]
    );
}

#[test]
fn material_look_counts_the_full_five_month_season_once() {
    let (mut rules, place) = fixture(300, "oats");
    rules.seasons.insert(
        "bog_ore".into(),
        vec![0, 0, 0, 0, 200, 200, 200, 200, 200, 0, 0, 0],
    );
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "other")
        .unwrap();
    def.methods[0].resource = "iron_ore".into();
    def.methods[0].grows = false;
    let building = &place.buildings[1];
    let def = definition(&rules, building).unwrap();
    let oats = crate::tests::good_at(&rules, "oats");
    for month in 1..=12 {
        let quantities = output(
            &rules,
            &place,
            building,
            def,
            &def.methods[0],
            None,
            13,
            month,
            &crate::FarmlandQuality::uniform(1000),
            true,
            None,
            None,
        )
        .unwrap();
        assert_eq!(quantities[oats], Fraction::integer(300), "month {month}");
    }
}
