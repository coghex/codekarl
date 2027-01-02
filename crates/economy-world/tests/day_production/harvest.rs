//! Whole-day straw harvest tests (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use ck_economy::internal::testing::fraction_value;
use ck_economy_hiring::internal::testing::validate_carries_across_levels;
use ck_economy_production::internal::testing::check_production_carries;
use ck_sim::exact_ratio::ExactRatio;

use super::*;

fn at(month: u8) -> Date {
    Date {
        year: 768,
        month,
        day: 1,
        hour: 12,
    }
}

/// The exact carry ratio a level holds of a good made of the weight of its grain.
fn level_carried(
    _rules: &Rules,
    state: &EconomyState,
    building: usize,
    record: usize,
    id: &str,
) -> ExactRatio {
    let record = &state.places[0].buildings[building].level_records[record];
    fraction_value(record.byproduct_carries.get(id)).unwrap()
}

/// A September day's exact grain yield makes straw at 1.5 times its weight, with each level retaining its own fractional truss.
#[test]
fn a_farms_daily_straw_is_one_and_a_half_times_the_weight_of_its_grain() {
    for (grain, annual, grain_today, straw_today, carry_num, carry_den) in [
        ("oats", 300_u64, 10_u64, 8_u64, 7_u64, 10_u64),
        ("barley", 50, 1, 2, 18, 100),
    ] {
        let mut rules = shipped();
        flatten_pasture(&mut rules);
        let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        farm.methods[0].annual_output = BTreeMap::from([(grain.to_owned(), annual)]);
        farm.methods[0].made_by.clear();
        farm.methods[0].score_share_pm = BTreeMap::from([(grain.to_owned(), 1000)]);
        let mut state = production_fixture(&rules);
        let (grain_index, straw_index) = (good_at(&rules, grain), good_at(&rules, "straw"));
        prepare_test_people(&mut state.places[0]);
        rehydrate_market_prices(&rules, &mut state).unwrap();
        let ledger = run_daily_economy(
            &rules,
            &mut state,
            Date {
                year: 768,
                month: 9,
                day: 15,
                hour: 12,
            },
        )
        .unwrap();
        assert_eq!(ledger.produced[grain_index], grain_today, "{grain}");
        assert_eq!(ledger.produced[straw_index], straw_today, "{grain} straw");
        let ratio = level_carried(&rules, &state, 0, 0, "straw");
        assert_eq!(
            ratio,
            ExactRatio::from_unsigned(u128::from(carry_num), u128::from(carry_den)),
            "{grain} straw carry"
        );
    }
}

/// A monastic level's mixed daily harvest makes straw from the exact oats and barley weights before either grain is rounded to whole units.
#[test]
fn a_mixed_harvests_straw_is_made_from_its_exact_kilograms_and_keeps_its_own_carry() {
    let (mut rules, mut state) = two_method_staffing_fixture(1000);
    let monastery = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "monastery")
        .unwrap();
    monastery.methods[0].annual_output =
        BTreeMap::from([("oats".to_owned(), 104), ("barley".to_owned(), 26)]);
    monastery.methods[0].score_share_pm =
        BTreeMap::from([("oats".to_owned(), 800), ("barley".to_owned(), 200)]);
    monastery.methods[0].made_by = BTreeMap::from([
        ("oats".to_owned(), "field_hands".to_owned()),
        ("barley".to_owned(), "field_hands".to_owned()),
    ]);
    // The fixture harvests in the spring; the case is the September harvest.
    rules.seasons.insert(
        "grain".to_owned(),
        vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0],
    );
    let table = rules.suitability.get_mut("pasture").unwrap();
    table.insert("oats".to_owned(), 100);
    table.insert("barley".to_owned(), 100);
    let (oats, barley, straw) = (
        good_at(&rules, "oats"),
        good_at(&rules, "barley"),
        good_at(&rules, "straw"),
    );
    for account in state.places[0].buildings[1].level_records[0]
        .unpaid_work
        .values_mut()
    {
        *account = bigint::Big::new(1_000_000_000);
    }
    state.places[0].buildings[1].level_records[0]
        .unpaid_work
        .insert("barley".into(), bigint::Big::new(1_000_000_000));
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 9,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(
        (
            ledger.produced[oats],
            ledger.produced[barley],
            ledger.produced[straw]
        ),
        (0, 0, 0)
    );
    let ratio = level_carried(&rules, &state, 1, 0, "straw");
    assert_eq!(
        ratio,
        ExactRatio::from_unsigned(5_187, 12_500),
        "0.41496 trusses retained from exact grain"
    );
}

/// A monastic level with monks but no field hands makes no grain in September, and so no straw, though its monks make their own goods.
#[test]
fn without_field_hands_there_is_no_grain_and_no_straw() {
    let (rules, mut state) = two_method_staffing_fixture(1000);
    set_monastery_staffing(&mut state, 0, 7, 0, 0);
    let (oats, straw) = (good_at(&rules, "oats"), good_at(&rules, "straw"));
    rehydrate_market_prices(&rules, &mut state).unwrap();
    for month in [3, 7] {
        let ledger = run_daily_economy(
            &rules,
            &mut state,
            Date {
                day: 15,
                ..at(month)
            },
        )
        .unwrap();
        assert_eq!(ledger.produced[oats], 0, "month {month}");
        assert_eq!(ledger.produced[straw], 0, "month {month}");
    }
}

/// Two daily harvests give each monastic level 0.87 truss of straw per day; the separate carries survive reload and each makes a truss on day two.
#[test]
fn each_level_keeps_its_own_straw_carry_through_a_reload() {
    let (mut rules, mut state) = two_method_staffing_fixture(1000);
    // Keep the staffing factor fixed while testing fractional harvest carries.
    rules.body.strength_drift_milli_year = 0;
    let monastery = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "monastery")
        .unwrap();
    monastery.methods[0].annual_output = BTreeMap::from([("oats".to_owned(), 300)]);
    monastery.methods[0].score_share_pm = BTreeMap::from([("oats".to_owned(), 1000)]);
    monastery.methods[0].made_by = BTreeMap::from([("oats".to_owned(), "field_hands".to_owned())]);
    rules.seasons.insert(
        "grain".to_owned(),
        vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0],
    );
    rules
        .suitability
        .get_mut("pasture")
        .unwrap()
        .insert("oats".to_owned(), 100);
    {
        let building = &mut state.places[0].buildings[1];
        building.levels = 2;
        building.method_levels = vec![2, 0];
    }
    sync_levels(&rules, &mut state.places[0].buildings[1]);
    set_monastery_staffing(&mut state, 0, 7, 0, 10);
    let (oats, straw) = (good_at(&rules, "oats"), good_at(&rules, "straw"));
    for record in &mut state.places[0].buildings[1].level_records {
        record
            .unpaid_work
            .insert("oats".into(), bigint::Big::new(1_000_000_000));
    }
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let first = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 9,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!((first.produced[oats], first.produced[straw]), (2, 0));
    let records = state.places[0].buildings[1].level_records.len();
    assert_eq!(records, 2);
    for record in 0..records {
        let ratio = level_carried(&rules, &state, 1, record, "straw");
        assert_eq!(
            ratio,
            ExactRatio::from_unsigned(87, 100),
            "level {record}: 0.87 of a truss"
        );
    }
    assert_eq!(state.places[0].buildings[1].production_carries[0][straw], 0);
    let mut reloaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(
        reloaded.places[0].buildings[1].level_records,
        state.places[0].buildings[1].level_records
    );
    for record in 0..records {
        let ratio = level_carried(&rules, &reloaded, 1, record, "straw");
        assert_eq!(
            ratio,
            ExactRatio::from_unsigned(87, 100),
            "level {record} after a reload"
        );
    }
    rehydrate_market_prices(&rules, &mut reloaded).unwrap();
    let date = Date {
        year: 768,
        month: 9,
        day: 16,
        hour: 12,
    };
    let second = run_daily_economy(&rules, &mut state, date).unwrap();
    let replay = run_daily_economy(&rules, &mut reloaded, date).unwrap();
    assert_eq!(second.produced[straw], 2);
    assert_eq!(replay.produced[straw], second.produced[straw]);
    assert_eq!(
        reloaded.places[0].buildings[1].level_records,
        state.places[0].buildings[1].level_records
    );
    for record in 0..records {
        let ratio = level_carried(&rules, &state, 1, record, "straw");
        assert_eq!(
            ratio,
            ExactRatio::from_unsigned(74, 100),
            "level {record}: 0.74 of a truss"
        );
    }
}

/// Pauses or resumes the monastery's levels while preserving their fixed-tick carries.
fn set_paused(rules: &Rules, state: &mut EconomyState, paused: &[bool]) {
    let building = &mut state.places[0].buildings[1];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .unwrap();
    let old = working_method_levels(building).unwrap();
    for (record, paused) in building.level_records.iter_mut().zip(paused) {
        record.paused = *paused;
    }
    let new = working_method_levels(building).unwrap();
    validate_carries_across_levels(rules, building, definition, &old, &new).unwrap();
}

/// Pausing either level preserves its straw carry through an out-of-season daily step and reload; resuming keeps the two carries separate.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness follows both level carries through pause, reload and resume."
)]
fn a_pause_and_a_resume_keep_each_levels_straw_carry_as_it_was() {
    let (mut rules, mut state) = two_method_staffing_fixture(1000);
    let monastery = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "monastery")
        .unwrap();
    monastery.methods[0].annual_output = BTreeMap::from([("oats".to_owned(), 300)]);
    monastery.methods[0].score_share_pm = BTreeMap::from([("oats".to_owned(), 1000)]);
    monastery.methods[0].made_by = BTreeMap::from([("oats".to_owned(), "field_hands".to_owned())]);
    rules.seasons.insert(
        "grain".to_owned(),
        vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0],
    );
    rules
        .suitability
        .get_mut("pasture")
        .unwrap()
        .insert("oats".to_owned(), 100);
    {
        let building = &mut state.places[0].buildings[1];
        building.levels = 2;
        building.method_levels = vec![2, 0];
    }
    sync_levels(&rules, &mut state.places[0].buildings[1]);
    set_monastery_staffing(&mut state, 0, 7, 0, 10);
    let straw = good_at(&rules, "straw");
    for record in &mut state.places[0].buildings[1].level_records {
        record
            .unpaid_work
            .insert("oats".into(), bigint::Big::new(1_000_000_000));
    }
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 9,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    for record in &mut state.places[0].buildings[1].level_records {
        for account in record.unpaid_work.values_mut() {
            *account = bigint::Big::default();
        }
    }
    let loads = |state: &EconomyState| {
        EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
        // The check a loaded save passes for its carries, on the monastery whose levels pause.
        let building = &state.places[0].buildings[1];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap();
        check_production_carries(&rules, definition, building, "monastery").unwrap();
    };
    let carries = |state: &EconomyState| {
        (0..2)
            .map(|record| level_carried(&rules, state, 1, record, "straw"))
            .collect::<Vec<_>>()
    };
    let at_first = carries(&state);
    assert!(
        at_first
            .iter()
            .all(|ratio| *ratio == ExactRatio::from_unsigned(87, 100))
    );

    // One level pauses: the job capacity halves, the carries stay what they were, and the working level makes no truss out of season.
    set_paused(&rules, &mut state, &[false, true]);
    loads(&state);
    assert_eq!(carries(&state), at_first);
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 10,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(ledger.produced[straw], 0, "out of season");
    assert_eq!(carries(&state), at_first);
    loads(&state);

    // Both pause: a carry is kept with no working position at all.
    set_paused(&rules, &mut state, &[true, true]);
    loads(&state);
    assert_eq!(carries(&state), at_first);

    // Both resume: the second September makes a truss from each, as it would have unbroken.
    set_paused(&rules, &mut state, &[false, false]);
    loads(&state);
    for record in &mut state.places[0].buildings[1].level_records {
        record
            .unpaid_work
            .insert("oats".into(), bigint::Big::new(1_000_000_000));
    }
    prepare_test_people(&mut state.places[0]);
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 769,
            month: 9,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(ledger.produced[straw], 2);
    assert!(
        carries(&state)
            .iter()
            .all(|ratio| *ratio == ExactRatio::from_unsigned(74, 100))
    );
}

/// A straw fraction one harvest leaves is kept exactly into the next when the staffing, and so the denominator, changes (review 3 of
/// CK-495). Seven identical mature farm levels of oats on fully suitable land with their upkeep supplied each yield 300 bushels and 261
/// trusses per fixture day at full staffing. With 30 of the 70 positions staffed each level makes 111 + 6/7 trusses; with 40 of 70 the next day gives
/// each 149 + 1/7. The fractions sum to a whole truss: 150 each, 1,050 in all, and 1,827 over the two harvests with nothing carried, where
/// a carry rounded down to parts of a power of ten would lose one truss a level.
#[test]
fn a_straw_fraction_is_kept_exactly_when_the_staffing_changes_between_harvests() {
    let mut rules = shipped();
    flatten_pasture(&mut rules);
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    farm.methods[0].annual_output = BTreeMap::from([("oats".to_owned(), 9000)]);
    farm.methods[0].made_by.clear();
    farm.methods[0].score_share_pm = BTreeMap::from([("oats".to_owned(), 1000)]);
    let mut state = production_fixture(&rules);
    farm_with(
        &rules,
        &mut state,
        (0..7).map(|n| level(n, 0, Some("pasture"), 13)).collect(),
    );
    let (hardwood, hemp, straw) = (
        good_at(&rules, "hardwood"),
        good_at(&rules, "hemp"),
        good_at(&rules, "straw"),
    );
    state.places[0].buildings[0].stock[hardwood] = 10_000;
    state.places[0].buildings[0].stock[hemp] = 10_000;
    state.places[0].pops[0].workers = 70;
    let staff = |state: &mut EconomyState, workers: u64| {
        let entry = Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("peasant_labour".to_owned(), workers)]),
            workers,
            labour: BTreeMap::new(),
        };
        state.places[0].buildings[0].employment[0] = entry.clone();
        state.places[0].pops[0].employment[0] = entry;
    };
    for record in &mut state.places[0].buildings[0].level_records {
        record
            .unpaid_work
            .insert("oats".into(), bigint::Big::new(1_000_000_000_000));
    }
    staff(&mut state, 30);
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let first = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 9,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(first.produced[straw], 7 * 111);
    for record in 0..7 {
        let ratio = level_carried(&rules, &state, 0, record, "straw");
        assert_eq!(ratio, ExactRatio::from_unsigned(6, 7), "level {record}");
    }
    staff(&mut state, 40);
    prepare_test_people(&mut state.places[0]);
    let second = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 9,
            day: 16,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(first.produced[straw] + second.produced[straw], 7 * 261);
    for record in 0..7 {
        let ratio = level_carried(&rules, &state, 0, record, "straw");
        assert_eq!(
            ratio,
            ExactRatio::from_unsigned(0, 1),
            "level {record} carries nothing"
        );
    }
    // A save keeps the fractions exactly as well.
    let bytes = state.to_bytes().unwrap();
    let reloaded = EconomyState::from_bytes(&bytes).unwrap();
    assert_eq!(
        reloaded.places[0].buildings[0].level_records,
        state.places[0].buildings[0].level_records
    );
}
