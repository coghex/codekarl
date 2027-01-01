//! Tests for shipped levels witness.

use super::*;

// ---------------------------------------------------------------- CK-406: two years of the real start, day by day

/// The real start of one place on mixed ground, with its farm, monastery, demesne and storehouse, and its pops partly staffed.
fn levels_witness_state(rules: &Rules) -> EconomyState {
    let data = ScenarioEconomy {
        building_forms: BTreeMap::new(),
        stone_built: Vec::new(),
        horses_always: Vec::new(),
        defaults: BTreeMap::from([(
            "ringfort".to_owned(),
            BTreeMap::from([(
                "1".to_owned(),
                StartDefaults {
                    peasants: 1500,
                    clergy: 24,
                    labourers: 0,
                    farm_levels: 12,
                    monastery_levels: 6,
                    storehouse_levels: 3,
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
        nobles: BTreeMap::from([(
            "fort".to_owned(),
            NobleStart {
                culture: "ulaid".to_owned(),
                religion: "christianity".to_owned(),
                people: 40,
                demesne_levels: 4,
            },
        )]),
        opening_contracts: Vec::new(),
    };
    let cells = |terrain: &str| (terrain.to_owned(), 300_u32);
    let fertility = |terrain: &str| (terrain.to_owned(), 300_000_u64);
    let (mut state, _) = starting_state(
        rules,
        &data,
        &[StartLocation {
            id: "fort".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts {
                land_cells: BTreeMap::from([cells("pasture"), cells("forest"), cells("bog")]),
                fertility_pm: BTreeMap::from([
                    fertility("pasture"),
                    fertility("forest"),
                    fertility("bog"),
                ]),
                fertile_cells: 900,
                fertile_cells_by_terrain: BTreeMap::new(),
                sea: 300,
                ..Default::default()
            },
        }],
        9,
    )
    .unwrap();
    for place in &mut state.places {
        for pop in &mut place.pops {
            let heads = pop.workers + pop.dependents;
            pop.stock[good_at(rules, "oats")] = heads * 30;
            pop.stock[good_at(rules, "cow_milk")] = heads * 4;
        }
        for building in &mut place.buildings {
            if matches!(
                building.kind.as_str(),
                "farm" | "monastery" | "nunnery" | "demesne"
            ) {
                building.stock[good_at(rules, "oats")] = 20;
            }
        }
    }
    // Partly staffed: every building has half of the workers its start gave it.
    for place in &mut state.places {
        for (index, building) in place.buildings.iter_mut().enumerate() {
            for (slot, employment) in building.employment.iter_mut().enumerate() {
                for workers in employment.jobs.values_mut() {
                    *workers /= 2;
                }
                employment.jobs.retain(|_, workers| *workers > 0);
                employment.workers = employment.jobs.values().sum();
                place.pops[slot].employment[index] = employment.clone();
            }
        }
    }
    state
}

#[test]
fn ck739_manure_changes_no_level_field_herd_or_claim_of_the_start() {
    let rules = without_milling(shipped_rules());
    let mut without = rules.clone();
    assert_eq!(without.goods.pop().unwrap().id, "night_soil");
    assert_eq!(without.goods.pop().unwrap().id, "manure");
    without.meal_output = None;
    without.goods_class.remove("fertilizer");
    for species in &mut without.herd_species {
        species.manure_bundles_year = None;
    }
    for culture in without.culture_goods.values_mut() {
        culture
            .known
            .retain(|id| id != "manure" && id != "night_soil");
    }
    let [with, without] = [&rules, &without].map(levels_witness_state);
    let place = &with.places[0];
    assert!(
        place
            .buildings
            .iter()
            .any(|b| b.herds.iter().any(|&n| n > 0))
    );
    assert_eq!(place.buildings.len(), without.places[0].buildings.len());
    for (a, b) in place.buildings.iter().zip(&without.places[0].buildings) {
        assert_eq!(a.kind, b.kind);
        assert_eq!(a.level_records, b.level_records, "{}", a.kind);
        assert_eq!(a.method_levels, b.method_levels, "{}", a.kind);
        assert_eq!((&a.herds, &a.employment), (&b.herds, &b.employment));
    }
    // The year before play leaves manure drying at the farm.
    let drying = |b: &BuildingState| !b.recipe_state.drying.is_empty();
    assert!(place.buildings.iter().any(drying));
}

#[test]
fn the_witness_start_has_valid_mixed_levels_and_partial_staffing() {
    let rules = shipped_rules();
    let state = levels_witness_state(&rules);
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let place = &state.places[0];
    let farm = place.buildings.iter().find(|b| b.kind == "farm").unwrap();
    assert!(
        farm.level_records
            .iter()
            .any(|record| definition.methods[record.method as usize].herding.is_some())
    );
    assert!(farm.level_records.iter().any(|record| {
        !definition.methods[record.method as usize]
            .annual_output
            .is_empty()
    }));
    let pools = level_job_pools(definition, &farm.method_levels).unwrap();
    let filled: u64 = farm
        .employment
        .iter()
        .map(|employment| employment.workers)
        .sum();
    assert!(filled > 0 && filled < pools.iter().map(|pool| pool.places).sum());
    validate_level_records(&rules, &state).unwrap();
}
