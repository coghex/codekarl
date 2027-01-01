//! Tests of the private parts of a payday: its groups of levels, and which of two errors comes first.

use crate::fixtures::*;
use crate::step::production_payday::{monthly_production, payday_groups};
use crate::*;
use ck_sim::Date;
use std::collections::BTreeMap;

#[test]
fn paused_level_is_excluded_from_payday_but_keeps_grazing() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let state = shipped_production_fixture(&rules);
    let mut building = state.places[0].buildings[1].clone();
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == building.kind)
        .unwrap();
    let mut first = building.level_records[0].clone();
    first.method = 0;
    first.paused = false;
    let mut second = first.clone();
    second.number = 1;
    let both = vec![first.clone(), second.clone()];
    let (full_suitability, full_grazing) = derive_level_sums(&rules, definition, &both).unwrap();
    second.paused = true;
    building.level_records = vec![first, second].into();
    building.levels = 2;
    building.method_levels = vec![0; definition.methods.len()];
    building.method_levels[0] = 2;
    let groups = payday_groups("fixture", &building, definition).unwrap();
    assert_eq!(groups[0].values().sum::<u64>(), 1);
    let (working_suitability, grazing) =
        derive_level_sums(&rules, definition, &building.level_records).unwrap();
    assert_eq!(grazing, full_grazing);
    assert_eq!(
        working_suitability[0]
            .iter()
            .map(|v| v * 2)
            .collect::<Vec<_>>(),
        full_suitability[0]
    );
}

#[test]
fn ck480_payday_world_tally_error_precedes_later_place_error() {
    let rules = accounting_rules(0, 0);
    let mut state = accounting_state(1, 0);
    state.places[0].pops[0].stock[0] = u64::MAX;
    let mut second = state.places[0].clone();
    second.id = "second".into();
    second.pops[0].stock[0] = 1;
    let mut third = second.clone();
    third.id = "third".into();
    state.places.extend([second, third]);
    let land = state
        .places
        .iter()
        .map(|place| (place.id.clone(), LandCounts::default()))
        .collect();
    let prices = vec![vec![1000; rules.goods.len()]; 2];
    let mut no_overflow = state.clone();
    no_overflow.places[0].pops[0].stock[0] = 0;
    let later = monthly_production(
        &rules,
        &mut no_overflow,
        Date {
            year: 800,
            month: 1,
            day: 1,
            hour: 12,
        },
        &BTreeMap::new(),
        Some((&land, &prices)),
        0,
    )
    .unwrap_err();
    assert_eq!(later.entry, "places.third.prices_milli");
    for threads in [1, 8] {
        let mut candidate = state.clone();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let error = pool.install(|| {
            monthly_production(
                &rules,
                &mut candidate,
                Date {
                    year: 800,
                    month: 1,
                    day: 1,
                    hour: 12,
                },
                &BTreeMap::new(),
                Some((&land, &prices)),
                0,
            )
            .unwrap_err()
        });
        assert_eq!(error.entry, "ledger.stock");
        assert_eq!(error.problem, "opening stock total overflow");
        assert_eq!(candidate, state);
    }
}
