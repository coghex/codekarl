//! Source candidates.

use super::*;

#[test]
fn multi_source_plan_selects_highest_numbered_paused_level_first() {
    let (mut rules, mut place, land, prices) = capacity_review_fixture();
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    def.methods[0].annual_output.insert("oats".into(), 1200);
    def.methods[1].size_units = 10;
    let farm = &mut place.buildings[0];
    let mut second = farm.level_records[0].clone();
    second.number = 1;
    let mut paused = second.clone();
    paused.number = 2;
    paused.paused = true;
    farm.level_records.extend([second, paused]);
    for record in &mut farm.level_records {
        record.unpaid_work.clear();
    }
    farm.levels = 3;
    farm.units = 15;
    farm.method_levels[0] = 3;
    let looked = test_look_in_year(
        &rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &BTreeMap::from([("oats".into(), 100_000)]),
    )
    .unwrap();
    let merge = looked.moves.iter().find(|entry| entry.method == 1).unwrap();
    assert_eq!(merge.plan.as_ref().unwrap().sources, [0, 2]);
    assert_eq!(merge.plan.as_ref().unwrap().grounds.len(), 1);
}

#[test]
fn one_source_per_method_and_ground_prefers_eligible_paused_record() {
    let (mut rules, mut place, land, prices) = capacity_review_fixture();
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    def.methods[0].annual_output.insert("oats".into(), 1200);
    def.methods[1].size_units = 5;
    let farm = &mut place.buildings[0];
    let mut paused = farm.level_records[0].clone();
    paused.number = 1;
    paused.paused = true;
    let mut ineligible = paused.clone();
    ineligible.number = 2;
    ineligible.last_switch = Some((768, 5));
    farm.level_records.extend([paused, ineligible]);
    for record in &mut farm.level_records {
        record.unpaid_work.clear();
    }
    farm.levels = 3;
    farm.units = 15;
    farm.method_levels[0] = 3;
    let looked = test_look_in_year(
        &rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &BTreeMap::from([("oats".into(), 100_000)]),
    )
    .unwrap();
    let candidates = looked
        .moves
        .iter()
        .filter(|entry| entry.method == 1)
        .collect::<Vec<_>>();
    assert_eq!(candidates.len(), 1);
    assert_eq!(
        candidates[0]
            .plan
            .as_ref()
            .map_or(candidates[0].level, |plan| plan.sources[0]),
        1
    );
}

#[test]
fn six_identical_source_records_produce_one_candidate() {
    let (mut rules, mut place, land, prices) = capacity_review_fixture();
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    def.methods[1].size_units = 5;
    let farm = &mut place.buildings[0];
    let original = farm.level_records[0].clone();
    farm.level_records = (0..6)
        .map(|number| {
            let mut record = original.clone();
            record.number = number;
            record
        })
        .collect();
    farm.levels = 6;
    farm.units = 30;
    farm.method_levels[0] = 6;
    let looked = test_look_in_year(
        &rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &BTreeMap::new(),
    )
    .unwrap();
    let candidates = looked
        .moves
        .iter()
        .filter(|entry| entry.method == 1)
        .collect::<Vec<_>>();
    assert_eq!(candidates.len(), 1);
    assert_eq!(
        candidates[0]
            .plan
            .as_ref()
            .map_or(candidates[0].level, |plan| plan.sources[0]),
        0
    );
}

#[test]
fn source_groups_keep_distinct_grounds() {
    let (mut rules, mut place, land, prices) = capacity_review_fixture();
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    def.methods[1].size_units = 5;
    let farm = &mut place.buildings[0];
    let mut second = farm.level_records[0].clone();
    second.number = 1;
    second.ground = Some("bog".into());
    farm.level_records.push(second);
    farm.levels = 2;
    farm.units = 10;
    farm.method_levels[0] = 2;
    let looked = test_look_in_year(
        &rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &BTreeMap::new(),
    )
    .unwrap();
    let levels = looked
        .moves
        .iter()
        .filter(|entry| entry.method == 1)
        .map(|entry| {
            entry
                .plan
                .as_ref()
                .map_or(entry.level, |plan| plan.sources[0])
        })
        .collect::<Vec<_>>();
    assert_eq!(levels, vec![0, 1]);
}

#[test]
fn switching_with_a_paused_level_keeps_fixed_tick_carry() {
    let (rules, mut place, _, prices) = capacity_review_fixture();
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let oats = crate::tests::good_at(&rules, "oats");
    let building = &mut place.buildings[0];
    let mut second = building.level_records[0].clone();
    second.number = 1;
    let mut paused = second.clone();
    paused.number = 2;
    paused.paused = true;
    building.level_records.extend([second, paused]);
    building.levels = 3;
    building.units = 15;
    building.method_levels[0] = 3;
    building.production_carries[0][oats] = 10_000;
    test_offers(def, building);
    replace_levels(
        &rules,
        &mut place.pops,
        &mut place.buildings,
        def,
        0,
        &[0],
        1,
        &[None],
        &[],
        768,
        5,
        &prices,
        &crate::FarmlandQuality::uniform(1000),
        None,
        &place.waters,
        None,
    )
    .unwrap();
    let building = &place.buildings[0];
    assert!(building.level_records.iter().any(|record| record.paused));
    assert_eq!(building.production_carries[0][oats], 10_000);
}
