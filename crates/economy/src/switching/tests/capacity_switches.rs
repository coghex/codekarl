//! Capacity switches.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The same staffed fixture compares both switch paths and their settlements."
)]
fn paused_source_switch_scores_zero_in_single_and_capacity_looks() {
    let (mut rules, mut place, land, prices) = capacity_review_fixture();
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    def.methods[0].annual_output.insert("oats".into(), 1200);
    def.methods[1].size_units = 5;
    def.methods[1].jobs[0].places = 5;
    let building = &mut place.buildings[0];
    let mut working = building.level_records[0].clone();
    working.number = 1;
    building.level_records.push(working);
    building.level_records[0].paused = true;
    building.method_levels[0] = 2;
    building.levels = 2;
    building.units = 10;
    let def = def.clone();
    let active_output = output(
        &rules,
        &place,
        &place.buildings[0],
        &def,
        &def.methods[0],
        Some("pasture"),
        13,
        5,
        &crate::FarmlandQuality::uniform(1000),
        true,
        None,
        None,
    )
    .unwrap();
    let oats = crate::tests::good_at(&rules, "oats");
    assert!(active_output[oats].cmp(&Fraction::integer(0)) == Ordering::Greater);
    assert_eq!(
        own_output(
            &rules,
            &place,
            &place.buildings[0],
            &def,
            &place.buildings[0].level_records[0],
            5,
            &crate::FarmlandQuality::uniform(1000)
        )
        .unwrap()[oats],
        Fraction::integer(0)
    );
    let orders = BTreeMap::from([("oats".into(), 100_000)]);
    let single =
        test_look_in_year(&rules, &place, &land, 0, 5, Some(768), &prices, &orders).unwrap();
    let paused = single
        .moves
        .iter()
        .find(|entry| entry.method == 1 && entry.level == 0)
        .unwrap();
    let mut only_working = place.clone();
    only_working.buildings[0].level_records[0].last_switch = Some((768, 5));
    let working_single = test_look_in_year(
        &rules,
        &only_working,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &orders,
    )
    .unwrap();
    let working = working_single
        .moves
        .iter()
        .find(|entry| entry.method == 1 && entry.level == 1)
        .unwrap();
    assert!(paused.plan.as_ref().is_some_and(|plan| plan.sources == [0]));
    assert_eq!(paused.staying, Fraction::integer(0));
    assert!(working.staying.cmp(&Fraction::integer(0)) == Ordering::Greater);
    let mut switched = place.clone();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    test_make_move(&rules, &mut switched, 0, paused, 768, 5, 1000, &mut ledger).unwrap();
    assert!(!switched.buildings[0].level_records[0].paused);

    rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap()
        .methods[1]
        .size_units = 1;
    rules.invalidate_derived_caches();
    let planned =
        test_look_in_year(&rules, &place, &land, 0, 5, Some(768), &prices, &orders).unwrap();
    let paused = planned
        .moves
        .iter()
        .rfind(|entry| {
            entry.method == 1 && entry.plan.as_ref().is_some_and(|plan| plan.sources == [0])
        })
        .unwrap();
    let working_planned = test_look_in_year(
        &rules,
        &only_working,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &orders,
    )
    .unwrap();
    let working = working_planned
        .moves
        .iter()
        .rfind(|entry| {
            entry.method == 1 && entry.plan.as_ref().is_some_and(|plan| plan.sources == [1])
        })
        .unwrap();
    assert_eq!(paused.staying, Fraction::integer(0));
    assert!(working.staying.cmp(&Fraction::integer(0)) == Ordering::Greater);
    let mut switched = place.clone();
    test_make_move(&rules, &mut switched, 0, paused, 768, 5, 1000, &mut ledger).unwrap();
    assert_eq!(switched.buildings[0].method_levels[1], 5);
    assert!(
        switched.buildings[0]
            .level_records
            .iter()
            .filter(|record| record.method == 1)
            .all(|record| !record.paused)
    );
}

#[test]
fn capacity_split_charges_one_combined_ramp_under_the_demand_cap() {
    let (mut rules, mut place, land, prices) = capacity_review_fixture();
    crate::tests::homes_keep_none(&mut rules, &["oats"]);
    crate::tests::stock_fixture_upkeep(&rules, &mut place.buildings[0]);
    // Keep the isolated harvest at the same point in the corrected forecast window.
    rules.seasons.get_mut("grain").unwrap().rotate_left(1);
    // The cap is for oats jobs; household diets use another kcal food.
    for profile in rules.diet_profiles.values_mut() {
        *profile = BTreeMap::from([("barley".into(), 1000)]);
    }
    rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap()
        .methods[1]
        .grows = true;
    let look = test_look_in_year(
        &rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &BTreeMap::from([("oats".into(), 15)]),
    )
    .unwrap();
    let entry = look.moves.iter().rfind(|entry| entry.method == 1).unwrap();
    assert_eq!(entry.plan.as_ref().unwrap().grounds.len(), 5);
    assert_eq!(entry.switching, Fraction::integer(15));
    assert_eq!(entry.slow_start, Fraction::ratio(5, 2));
    assert_eq!(entry.surplus.magnitude, Fraction::ratio(25, 2));
}

#[test]
fn capacity_equal_replacements_charge_each_sources_unpaid_work() {
    let (mut rules, mut place, land, prices) = capacity_review_fixture();
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    def.methods[1].size_units = 5;
    def.methods[1].jobs[0].places = 5;
    def.methods[1].annual_output.insert("oats".into(), 100);
    let farm = &mut place.buildings[0];
    let mut second = farm.level_records[0].clone();
    second.number = 1;
    second.ground = Some("bog".into());
    second
        .unpaid_work
        .insert("oats".into(), Big::new(5 * 144_000));
    farm.level_records.push(second);
    farm.method_levels[0] = 2;
    farm.levels = 2;
    farm.units = 11; // Free capacity forces look_capacity for the equal-size alternatives.
    let look = test_look_in_year(
        &rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &BTreeMap::from([("oats".into(), 1_000)]),
    )
    .unwrap();
    let first = look
        .moves
        .iter()
        .find(|entry| entry.method == 1 && entry.plan.as_ref().is_some_and(|p| p.sources == [0]))
        .unwrap();
    let second = look
        .moves
        .iter()
        .find(|entry| entry.method == 1 && entry.plan.as_ref().is_some_and(|p| p.sources == [1]))
        .unwrap();
    assert_eq!(first.unpaid, Fraction::integer(0));
    assert_eq!(second.unpaid, Fraction::integer(5));
    assert_eq!(
        first.surplus.magnitude,
        second.surplus.magnitude.add(&Fraction::integer(5))
    );
    assert_eq!(
        look.moves[look.answer.unwrap()]
            .plan
            .as_ref()
            .unwrap()
            .sources,
        vec![0]
    );
}

#[test]
fn aggregate_capacity_look_does_not_invent_roomless_herd_output() {
    let (mut rules, mut place, land, prices) = capacity_review_fixture();
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    def.methods[1].resource = "usable_land".into();
    def.herds.retain(|animal, _| animal == "cattle");
    let jobs = BTreeMap::from([("oats".into(), 1_000), ("cow_milk".into(), 1_000)]);
    let mut no_herd_rules = rules.clone();
    no_herd_rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap()
        .herds
        .clear();
    let without = test_look_in_year(
        &no_herd_rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &jobs,
    )
    .unwrap();
    place.buildings[0].herds[0] = 1;
    let with = test_look_in_year(&rules, &place, &land, 0, 5, Some(768), &prices, &jobs).unwrap();
    let a = without
        .moves
        .iter()
        .rfind(|entry| entry.method == 1)
        .unwrap();
    let b = with.moves.iter().rfind(|entry| entry.method == 1).unwrap();
    assert_eq!(a.plan.as_ref().unwrap().grounds.len(), 5);
    assert_eq!(a.staying, b.staying);
    assert_eq!(a.switching, b.switching);
    assert_eq!(a.surplus, b.surplus);
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    def.methods[1].resource = "none".into();
    rules.invalidate_derived_caches();
    let shrinking =
        test_look_in_year(&rules, &place, &land, 0, 5, Some(768), &prices, &jobs).unwrap();
    let c = shrinking
        .moves
        .iter()
        .rfind(|entry| entry.method == 1)
        .unwrap();
    assert_eq!(
        c.staying, a.staying,
        "the roomless herd makes no automatic output"
    );
    assert_eq!(
        c.switching, a.switching,
        "the old herd is not added to the new method"
    );
}

#[test]
fn splitting_to_a_non_land_method_does_not_found_herds_on_remaining_land() {
    let (mut rules, mut place, land, prices) = capacity_review_fixture();
    rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap()
        .methods[1]
        .annual_output
        .insert("oats".into(), 10_000);
    let farm = &mut place.buildings[0];
    let mut second = farm.level_records[0].clone();
    second.number = 1;
    farm.level_records.push(second);
    farm.method_levels[0] = 2;
    farm.levels = 2;
    farm.units = 10;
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
    let chosen = &looked.moves[looked.answer.unwrap()];
    assert_eq!(chosen.plan.as_ref().unwrap().grounds.len(), 5);
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    test_make_move(&rules, &mut place, 0, chosen, 768, 5, 1000, &mut ledger).unwrap();
    assert_eq!(place.buildings[0].method_levels, vec![1, 5]);
    assert!(place.buildings[0].herds.iter().all(|heads| *heads == 0));
    assert!(ledger.herd_arrivals.iter().all(|heads| *heads == 0));
}

#[test]
fn switch_keeps_fixed_tick_carries_both_directions_across_save() {
    let (rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "monastery")
        .unwrap();
    let oats = crate::tests::good_at(&rules, "oats");
    let building = &mut place.buildings[0];
    building.kind = "monastery".into();
    building.levels = 2;
    building.method_levels = vec![1, 1];
    building.method_levels.resize(def.methods.len(), 0);
    building.production_carries = vec![vec![0; rules.goods.len()]; def.methods.len()];
    building.production_carries[0][oats] = 25_000_000_000;
    let mut farming = vec![0; def.methods.len()];
    farming[0] = 2;
    validate_carries_for_levels(&rules, building, def, &farming).unwrap();
    building.method_levels = vec![2, 0];
    building.method_levels.resize(def.methods.len(), 0);
    assert_eq!(building.production_carries[0][oats], 25_000_000_000);
    let state = crate::EconomyState {
        supper: crate::SupperState::default(),
        contracts: crate::contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: crate::Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: crate::OpeningPeasantReservations::default(),
        places: vec![place],
        trade: crate::TradeCounters::default(),
    };
    let bytes = state.to_bytes().unwrap();
    let mut state = crate::EconomyState::from_bytes(&bytes).unwrap();
    let building = &mut state.places[0].buildings[0];
    crate::check_production_carries(&rules, def, building, "fixture").unwrap();
    let mut mixed = vec![0; def.methods.len()];
    mixed[0] = 1;
    mixed[1] = 1;
    validate_carries_for_levels(&rules, building, def, &mixed).unwrap();
    building.method_levels = vec![1, 1];
    building.method_levels.resize(def.methods.len(), 0);
    assert_eq!(building.production_carries[0][oats], 25_000_000_000);
    let bytes = state.to_bytes().unwrap();
    let state = crate::EconomyState::from_bytes(&bytes).unwrap();
    crate::check_production_carries(&rules, def, &state.places[0].buildings[0], "fixture").unwrap();
}
