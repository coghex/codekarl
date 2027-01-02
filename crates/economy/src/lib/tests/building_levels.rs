//! Tests for building levels.

use super::*;

#[test]
fn footprint_uses_building_units_not_method_levels() {
    let rules = level_rules();
    let mut state = shipped_production_fixture(&rules);
    farm_with(&rules, &mut state, vec![level(0, 0, Some("pasture"), 13)]);
    let farm = &mut state.places[0].buildings[0];
    farm.units = 7;
    assert_eq!(
        building_footprint(&rules, &state.places[0].buildings[..1]).unwrap(),
        2800
    );
    state.places[0].buildings[0].method_levels[0] = 0;
    assert_eq!(
        building_footprint(&rules, &state.places[0].buildings[..1]).unwrap(),
        2800
    );
}

#[test]
fn capacity_units_round_trip_and_refuse_overuse() {
    let rules = level_rules();
    let mut state = shipped_production_fixture(&rules);
    farm_with(&rules, &mut state, vec![level(0, 0, Some("pasture"), 13)]);
    state.places[0].buildings[0].units = 7;
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    let loaded = EconomyState::decode(&mut reader).unwrap();
    reader.finish().unwrap();
    assert_eq!(loaded.to_bytes().unwrap(), bytes);
    assert_eq!(loaded.places[0].buildings[0].units, 7);
    validate_level_records(&rules, &loaded).unwrap();
    state.places[0].buildings[0].units = 4;
    let error = validate_level_records(&rules, &state).unwrap_err();
    assert!(
        error.contains("building farm") && error.contains("exceeds 4 units"),
        "{error}"
    );
}

#[test]
fn saved_unpaid_accounts_must_match_the_levels_method_and_herd() {
    let rules = level_rules();
    let mut state = shipped_production_fixture(&rules);
    farm_with(&rules, &mut state, vec![level(0, 0, Some("pasture"), 13)]);
    validate_level_records(&rules, &state).unwrap();
    let good = state.places[0].buildings[0].level_records[0]
        .unpaid_work
        .keys()
        .next()
        .unwrap()
        .clone();
    state.places[0].buildings[0].level_records[0]
        .unpaid_work
        .remove(&good);
    let error = validate_level_records(&rules, &state).unwrap_err();
    assert!(
        error.contains(&format!("building farm level 0 good {good}: missing")),
        "{error}"
    );
    state.places[0].buildings[0].level_records[0]
        .unpaid_work
        .insert(good, bigint::Big::default());
    state.places[0].buildings[0].level_records[0]
        .unpaid_work
        .insert("not_a_product".into(), bigint::Big::default());
    let error = validate_level_records(&rules, &state).unwrap_err();
    assert!(
        error.contains("building farm level 0 good not_a_product: unexpected"),
        "{error}"
    );
}

#[test]
fn each_fault_of_a_saved_level_record_is_refused_naming_the_building_and_the_level() {
    let rules = level_rules();
    let mut state = shipped_production_fixture(&rules);
    let records = vec![
        level(0, 0, Some("pasture"), 13),
        level(1, 0, Some("forest"), 13),
        level(2, 0, Some("bog"), 13),
        level(3, 2, Some("forest"), 13),
        level(4, 3, Some("bog"), 13),
        level(5, 1, None, 13),
    ];
    farm_with(&rules, &mut state, records);
    validate_level_records(&rules, &state)
        .expect("land levels on forest and bog ground are good records");
    let refused = |change: &dyn Fn(&mut BuildingState), needle: &str| {
        let mut bad = state.clone();
        change(&mut bad.places[0].buildings[0]);
        let error = validate_level_records(&rules, &bad).unwrap_err();
        assert!(error.contains("place fixture building farm"), "{error}");
        assert!(error.contains(needle), "{error}");
    };
    refused(
        &|b| b.level_records[0].method = 100,
        "level 0: method 100 is not one of the building's",
    );
    refused(
        &|b| b.level_records[0].ground = None,
        "level 0: ground (none) does not fit",
    );
    refused(
        &|b| b.level_records[0].ground = Some("sea".into()),
        "level 0: ground sea does not fit",
    );
    refused(
        &|b| b.level_records[3].ground = Some("bog".into()),
        "level 3: ground bog does not fit",
    );
    refused(
        &|b| b.level_records[4].ground = Some("forest".into()),
        "level 4: ground forest does not fit",
    );
    refused(
        &|b| b.level_records[5].ground = Some("pasture".into()),
        "level 5: ground pasture does not fit",
    );
    refused(
        &|b| b.level_records[2].paydays = 14,
        "level 2: 14 completed paydays",
    );
    refused(
        &|b| b.level_records[2].number = 1,
        "the number is used twice",
    );
    refused(
        &|b| b.level_records[2].number = 6,
        "level 6: the number is not below",
    );
    refused(
        &|b| {
            b.level_records.pop();
        },
        "5 level records for 6 levels",
    );
    refused(&|b| b.method_levels[0] = 4, "the level records count");
    refused(
        &|b| b.production_carries[0][0] = daily_production::TICKS_PER_UNIT,
        "is invalid for fixed tick",
    );
    // The values in order are the derived ones, but a value has moved from one method's row to the next one's.
    refused(
        &|b| {
            let moved = b.method_suitability[0].pop().unwrap();
            b.method_suitability[1].insert(0, moved);
        },
        "the saved suitability sums are not those of the level records",
    );
}
