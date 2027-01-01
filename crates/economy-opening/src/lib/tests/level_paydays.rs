//! Tests for level paydays.

use super::*;

#[test]
fn a_started_building_keeps_a_record_for_each_level_in_order_and_all_are_mature() {
    let rules = shipped_rules();
    let land = LandCounts {
        land_cells: BTreeMap::from([
            ("pasture".to_owned(), 400),
            ("forest".to_owned(), 400),
            ("bog".to_owned(), 400),
        ]),
        fertility_pm: BTreeMap::from([
            ("pasture".to_owned(), 400_000),
            ("forest".to_owned(), 400_000),
            ("bog".to_owned(), 400_000),
        ]),
        fertile_cells: 1200,
        fertile_cells_by_terrain: BTreeMap::new(),
        sea: 400,
        ..Default::default()
    };
    let data = ScenarioEconomy {
        building_forms: BTreeMap::new(),
        stone_built: Vec::new(),
        horses_always: Vec::new(),
        defaults: BTreeMap::from([(
            "ringfort".to_owned(),
            BTreeMap::from([(
                "1".to_owned(),
                StartDefaults {
                    peasants: 100,
                    clergy: 0,
                    labourers: 0,
                    farm_levels: 12,
                    monastery_levels: 0,
                    storehouse_levels: 0,
                    wright_levels: 0,
                },
            )]),
        )]),
        places: BTreeMap::from([(
            "fort".to_owned(),
            StartOverride {
                culture: Some("ulaid".to_owned()),
                religion: Some("christianity".to_owned()),
                clergy_religion: Some("christianity".to_owned()),
                ..StartOverride::default()
            },
        )]),
        nobles: BTreeMap::new(),
        opening_contracts: Vec::new(),
    };
    let (state, _) = starting_state(
        &rules,
        &data,
        &[StartLocation {
            id: "fort".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land,
        }],
        9,
    )
    .unwrap();
    let farm = state.places[0]
        .buildings
        .iter()
        .find(|b| b.kind == "farm")
        .unwrap();
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    assert_eq!(farm.level_records.len(), farm.levels as usize);
    assert!(farm.levels > 0);
    for (number, record) in farm.level_records.iter().enumerate() {
        assert_eq!(record.number as usize, number);
        assert_eq!(record.paydays, MATURE_PAYDAYS);
        let method = &definition.methods[record.method as usize];
        let fits = match method.resource.as_str() {
            "usable_land" => record
                .ground
                .as_deref()
                .is_some_and(|g| rules.terrain_order.iter().any(|t| t == g)),
            "sea" | "none" => record.ground.is_none(),
            other => record.ground.as_deref() == Some(other),
        };
        assert!(fits, "{record:?}");
    }
    // The counts are the records' counts, and the sums are the records' own.
    let mut counts = vec![0; definition.methods.len()];
    for record in &farm.level_records {
        counts[record.method as usize] += 1;
    }
    assert_eq!(counts, farm.method_levels);
    let (suitability, grazing) =
        derive_level_sums(&rules, definition, &farm.level_records).unwrap();
    assert_eq!(suitability, farm.method_suitability);
    assert_eq!(grazing, farm.herd_grazing_sums);
    validate_level_records(&rules, &state).unwrap();
}
