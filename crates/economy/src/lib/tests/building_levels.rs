//! Tests for building levels.

use super::*;

#[test]
fn resource_free_levels_have_no_ground_or_herd_room_or_breeding_floor() {
    let mut rules = level_rules();
    for good in &mut rules.goods {
        good.pop_limit_milli = 1_000_000;
    }
    let farm = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    let mut processor = farm.methods[0].clone();
    processor.id = "processor".into();
    processor.resource = "none".into();
    processor.size_units = 1;
    let processor_index = u32::try_from(farm.methods.len()).unwrap();
    farm.methods.push(processor);
    let mut state = shipped_production_fixture(&rules);
    let mut records = vec![level(0, 0, Some("pasture"), 13)];
    records.extend((1..=5).map(|number| level(number, processor_index, None, 13)));
    farm_with(&rules, &mut state, records);
    let farm = &mut state.places[0].buildings[0];
    farm.units = 10;
    farm.herds.fill(0);
    farm.herds[0] = 8;
    assert_eq!(herd_maximums(&rules, farm).unwrap()[0], Some(0));
    validate_level_records(&rules, &BTreeMap::new(), &state).unwrap();
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    let mut restored = EconomyState::decode(&mut reader).unwrap();
    assert_eq!(restored.to_bytes().unwrap(), bytes);
    assert_eq!(
        restored.places[0].buildings[0].herds,
        state.places[0].buildings[0].herds
    );
    let mut bad = restored.clone();
    bad.places[0].buildings[0].level_records[1].ground = Some("pasture".into());
    assert!(
        validate_level_records(&rules, &BTreeMap::new(), &bad)
            .unwrap_err()
            .contains("does not fit")
    );
    rehydrate_market_prices(&rules, &mut restored).unwrap();
    let mut next_month = restored.clone();
    next_month.places[0].buildings[0].herds[0] = 24;
    run_closing_payday(
        &rules,
        &mut next_month,
        Date {
            year: 768,
            month: 10,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(next_month.places[0].buildings[0].herds[0], 22);
    let place = &mut state.places[0];
    place.pops[0].consumption.necessities_pm = 400;
    place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
    place.pops[0].stock.fill(0);
    let mut ledger = DailyConsumptionLedger {
        butchered: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; rules.herd_species.len()],
        ..DailyConsumptionLedger::default()
    };
    butcher_emergency(&rules, place, 0, u128::MAX, &mut ledger).unwrap();
    assert_eq!(place.buildings[0].herds[0], 0);
}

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
    validate_level_records(&rules, &BTreeMap::new(), &loaded).unwrap();
    state.places[0].buildings[0].units = 4;
    let error = validate_level_records(&rules, &BTreeMap::new(), &state).unwrap_err();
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
    validate_level_records(&rules, &BTreeMap::new(), &state).unwrap();
    let good = state.places[0].buildings[0].level_records[0]
        .unpaid_work
        .keys()
        .next()
        .unwrap()
        .clone();
    state.places[0].buildings[0].level_records[0]
        .unpaid_work
        .remove(&good);
    let error = validate_level_records(&rules, &BTreeMap::new(), &state).unwrap_err();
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
    let error = validate_level_records(&rules, &BTreeMap::new(), &state).unwrap_err();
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
    validate_level_records(&rules, &BTreeMap::new(), &state)
        .expect("land levels on forest and bog ground are good records");
    let refused = |change: &dyn Fn(&mut BuildingState), needle: &str| {
        let mut bad = state.clone();
        change(&mut bad.places[0].buildings[0]);
        let error = validate_level_records(&rules, &BTreeMap::new(), &bad).unwrap_err();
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
