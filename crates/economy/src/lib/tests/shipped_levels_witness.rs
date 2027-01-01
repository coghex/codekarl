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
    let rules = fixtures::without_milling(shipped_rules());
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
fn each_months_look_runs_on_the_partly_staffed_real_start() {
    let rules = shipped_rules();
    let mut state = levels_witness_state(&rules);
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let land = LandCounts {
        land_cells: BTreeMap::from([
            ("pasture".into(), 300),
            ("forest".into(), 300),
            ("bog".into(), 300),
        ]),
        fertility_pm: BTreeMap::from([
            ("pasture".into(), 300_000),
            ("forest".into(), 300_000),
            ("bog".into(), 300_000),
        ]),
        fertile_cells: 900,
        fertile_cells_by_terrain: BTreeMap::new(),
        sea: 300,
        ..Default::default()
    };
    run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    for month in 1..=12 {
        let place = &state.places[0];
        for (i, building) in place.buildings.iter().enumerate() {
            if rules
                .buildings
                .iter()
                .find(|b| b.id == building.kind)
                .unwrap()
                .methods
                .len()
                > 1
            {
                switching::look_with_test_offers(
                    &rules,
                    place,
                    &land,
                    i,
                    month,
                    &place.prices_milli,
                    &BTreeMap::new(),
                )
                .unwrap();
            }
        }
    }
}

/// A building with none of its levels, so that a month's production is one other building's alone.
fn clear_levels(building: &mut BuildingState) {
    building.method_levels.fill(0);
    building.level_records.clear();
}

/// Each day of two years, as a digest of everything the daily economy changes: prices, stores, herds, wages, staffing and
/// the production carries in their exact saved units.
#[expect(
    clippy::too_many_lines,
    reason = "The daily trace keeps its shared fixture and isolated per-building witness together."
)]
fn levels_two_year_trace() -> String {
    use std::fmt::Write as _;

    let rules = shipped_rules();
    let mut state = levels_witness_state(&rules);
    prepare_test_people(&mut state.places[0]);
    let mut trace = String::new();
    let mut any_carry = false;
    for year in 768..=769 {
        for month in 1..=12 {
            for day in 1..=days_in_month(year, month).unwrap() {
                let date = Date {
                    year,
                    month,
                    day,
                    hour: 12,
                };
                // Isolate each building's first-day output using the same daily
                // stages as the live world, including payday on the first.
                let mut isolated_output: Vec<Vec<u64>> = Vec::new();
                if day == 1 {
                    for index in 0..state.places[0].buildings.len() {
                        let building = &state.places[0].buildings[index];
                        let definition = rules
                            .buildings
                            .iter()
                            .find(|b| b.id == building.kind)
                            .unwrap();
                        if definition.methods.is_empty() {
                            continue;
                        }
                        let mut isolated = state.clone();
                        for (other, building) in isolated.places[0].buildings.iter_mut().enumerate()
                        {
                            if other != index {
                                clear_levels(building);
                                building.levels = 0;
                                building.employment.fill(Employment::default());
                                building.herds.clear();
                                building.recipe_state.fleece.clear();
                                building.herd_birth_carries.clear();
                                building.herd_death_carries.clear();
                                building.herd_grazing_sums.clear();
                            }
                        }
                        for pop in &mut isolated.places[0].pops {
                            for (other, employment) in pop.employment.iter_mut().enumerate() {
                                if other != index {
                                    *employment = Employment::default();
                                }
                            }
                        }
                        let output = run_daily_economy(&rules, &mut isolated, date)
                            .unwrap()
                            .produced;
                        isolated_output.push(output);
                    }
                }
                let ledger = run_daily_economy(&rules, &mut state, date).unwrap();
                let place = &state.places[0];
                let mut text = format!(
                    "{:?} {:?} {isolated_output:?}",
                    place.prices_milli, ledger.produced
                );
                for building in &place.buildings {
                    let scaled: Vec<u128> = building
                        .production_carries
                        .iter()
                        .flatten()
                        .copied()
                        .collect();
                    any_carry |= scaled.iter().any(|carry| *carry > 0);
                    write!(
                        text,
                        " {} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                        building.kind,
                        building.stock,
                        building.herds,
                        building.wage_offers,
                        building.wage_arrears,
                        building.wage_current,
                        building.employment,
                        building.herd_product_carries,
                        scaled
                    )
                    .unwrap();
                }
                for pop in &place.pops {
                    write!(
                        text,
                        " {} {} {} {:?} {:?}",
                        pop.kind, pop.workers, pop.dependents, pop.stock, pop.employment
                    )
                    .unwrap();
                }
                let digest = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                    (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
                });
                writeln!(trace, "{year}-{month:02}-{day:02} {digest:016x}").unwrap();
            }
        }
    }
    assert!(
        any_carry,
        "the witness has production carries above nothing"
    );
    trace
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

#[test]
#[ignore = "year-scale: steps two years of a fixture; it runs only in the methods.year group, and only when the owner asks for it"]
fn two_years_of_the_real_start_follow_seeded_opening() {
    let trace = levels_two_year_trace();
    assert_eq!(
        trace,
        include_str!("../../../tests/levels_paused_daily.txt")
    );
}
