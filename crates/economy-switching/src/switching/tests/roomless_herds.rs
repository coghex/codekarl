//! Founders of a herd after a switch to grazing.

use super::*;

#[test]
fn founders_arrive_in_a_herd_that_has_none_and_are_not_births() {
    let (rules, mut state, _, cattle) = culling(0);
    let (first, second) = switch_sea_levels_to_cattle(&rules, &mut state);
    assert_eq!(
        first.herd_arrivals[cattle], 10,
        "two founders for each of five new records"
    );
    assert_eq!(first.herd_births[cattle], 0);
    assert_eq!(
        second.herd_arrivals[cattle], 0,
        "an existing herd gets no founders"
    );
    assert_eq!(state.places[0].buildings[0].herds[cattle], 10);
}

#[test]
fn a_founder_herd_respects_the_hard_cap() {
    let (mut rules, mut state, _, cattle) = culling(0);
    rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap()
        .herds
        .get_mut("cattle")
        .unwrap()
        .maximum = 1;
    let (first, _) = switch_sea_levels_to_cattle(&rules, &mut state);
    assert_eq!(first.herd_arrivals[cattle], 10);
    assert_eq!(first.herd_deaths[cattle], 0);
}

fn switch_sea_levels_to_cattle(
    rules: &Rules,
    state: &mut EconomyState,
) -> (crate::PlaceProductionLedger, crate::PlaceProductionLedger) {
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let target = def
        .methods
        .iter()
        .position(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap();
    let place = &mut state.places[0];
    let farm = &mut place.buildings[0];
    for record in &mut farm.level_records {
        record.method = 1;
        record.ground = None;
        record.unpaid_work.clear();
    }
    farm.method_levels = vec![0; def.methods.len()];
    farm.method_levels[1] = 10;
    (farm.method_suitability, farm.herd_grazing_sums) =
        derive_level_sums(rules, def, &farm.level_records).unwrap();
    for method in &def.methods {
        for job in &method.jobs {
            farm.wage_offers.entry(job.id.clone()).or_insert(0);
        }
    }
    let groups = [LevelGroup {
        method: target,
        grounds: vec![Some("pasture".into()); 5],
        ore_claims: Vec::new(),
    }];
    let mut first =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let prices = place.prices_milli.clone();
    make_move(
        rules,
        place,
        0,
        &[0],
        &groups,
        YEAR,
        3,
        &prices,
        &crate::FarmlandQuality::uniform(1000),
        &mut first,
        0,
    )
    .unwrap();
    let sea = place.buildings[0]
        .level_records
        .iter()
        .find(|record| record.method == 1)
        .unwrap()
        .number;
    let mut second =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let prices = place.prices_milli.clone();
    make_move(
        rules,
        place,
        0,
        &[sea],
        &groups,
        YEAR + 1,
        3,
        &prices,
        &crate::FarmlandQuality::uniform(1000),
        &mut second,
        0,
    )
    .unwrap();
    (first, second)
}
