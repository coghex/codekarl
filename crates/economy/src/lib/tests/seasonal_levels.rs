//! Tests for seasonal levels.

use super::*;

#[test]
fn mature_crop_accounts_follow_the_calendar_across_two_years() {
    let mut account = bigint::Big::new(30 * 144_000);
    for month in (1..=12).cycle().take(24) {
        accrue_unpaid_work(
            &mut account,
            120,
            1000,
            13,
            if month == 9 { 1000 } else { 0 },
            10,
            10,
            1000,
            1,
            1,
        );
        let expected = match month {
            8 => Some(110),
            9 => Some(0),
            10 => Some(10),
            12 => Some(30),
            _ => None,
        };
        if let Some(units) = expected {
            assert_eq!(account.to_u128(), Some(units * 144_000), "month {month}");
        }
    }
}

#[test]
fn opening_uses_the_first_payday_at_or_after_the_actual_start() {
    let mut rules = tiny_rules();
    rules.fertility_reference_pm = 1000;
    rules.buildings[0].methods[0].grows = true;
    rules.buildings[0].methods[0]
        .annual_output
        .insert("food".into(), 120);
    let location = StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    for (month, day, hour, expected) in [
        (10, 9, 0, 10),
        (10, 1, 11, 0),
        (10, 1, 12, 0),
        (10, 1, 13, 10),
        (12, 31, 23, 30),
    ] {
        let (state, _) = starting_state_at(
            &rules,
            &tiny_start_data(),
            std::slice::from_ref(&location),
            Date {
                year: 768,
                month,
                day,
                hour,
            },
        )
        .unwrap();
        let mut expected_days = (1..=12)
            .map(|m| days_in_month(768, m).unwrap())
            .collect::<Vec<_>>();
        expected_days.rotate_left(usize::from(month - 1));
        assert_eq!(state.places[0].dh_month_days, expected_days);
        let account = &state.places[0].buildings[0].level_records[0].unpaid_work["food"];
        assert_eq!(
            account.to_u128(),
            Some(expected * 144_000),
            "{month}/{day} {hour}:00"
        );
    }
}

#[test]
fn opening_accounts_cover_the_twelve_months_before_the_first_payday() {
    let mut rules = level_rules();
    rules.fertility_reference_pm = 1000;
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[0]
        .annual_output = BTreeMap::from([("oats".into(), 120)]);
    let mut state = shipped_production_fixture(&rules);
    farm_with(&rules, &mut state, vec![level(0, 0, Some("pasture"), 13)]);
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    for (month, expected) in [(1, 30_u128), (5, 70)] {
        place.buildings[0].level_records[0]
            .unpaid_work
            .get_mut("oats")
            .unwrap()
            .clone_from(&bigint::Big::default());
        seed_unpaid_work(
            &rules,
            &place.pops,
            &mut place.buildings,
            &FarmlandQuality::uniform(1000),
            month,
        )
        .unwrap();
        assert_eq!(
            place.buildings[0].level_records[0].unpaid_work["oats"].to_u128(),
            Some(expected * 144_000)
        );
    }
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[1]
        .annual_output = BTreeMap::from([("white_fish".into(), 1000)]);
    farm_with(&rules, &mut state, vec![level(0, 1, None, 13)]);
    let place = &mut state.places[0];
    for month in [1, 5] {
        seed_unpaid_work(
            &rules,
            &place.pops,
            &mut place.buildings,
            &FarmlandQuality::uniform(1000),
            month,
        )
        .unwrap();
        assert!(place.buildings[0].level_records[0].unpaid_work.is_empty());
    }
}

#[test]
fn seasonal_account_arithmetic_tracks_the_fish_season_for_two_years() {
    let rules = shipped_rules();
    let mut account = bigint::Big::new(166 * 144_000);
    for month in (1..=12).cycle().take(24) {
        accrue_unpaid_work(
            &mut account,
            1000,
            1000,
            13,
            u128::from(rules.seasons["white_fish"][month - 1]),
            10,
            10,
            1000,
            1,
            1,
        );
        let expected = match month {
            4 => Some(55_200_000),
            9 => Some(0),
            12 => Some(166 * 144_000),
            _ => None,
        };
        if let Some(expected) = expected {
            assert_eq!(account.to_u128(), Some(expected), "month {month}");
        }
    }
}

#[test]
fn unpaid_work_rounds_each_fractional_month_down() {
    let mut third = bigint::Big::default();
    accrue_unpaid_work(&mut third, 301, 1000, 13, 0, 1, 3, 1000, 1, 1);
    assert_eq!(third.to_u128(), Some(1_204_000));
    let mut account = bigint::Big::default();
    // A yearly amount of 100 + 1/7 units, from one worker in seven positions.
    accrue_unpaid_work(&mut account, 701, 1000, 13, 0, 1, 7, 1000, 1, 1);
    assert_eq!(account.to_u128(), Some(1_201_714));
}

#[test]
fn unpaid_work_accrues_at_each_months_yield_and_saturates_at_zero() {
    let mut full = bigint::Big::default();
    let mut half = bigint::Big::default();
    // October: the first level is fully staffed, the second half staffed.
    accrue_unpaid_work(&mut full, 100, 1000, 13, 0, 10, 10, 1000, 1, 1);
    accrue_unpaid_work(&mut half, 100, 1000, 13, 0, 5, 10, 1000, 1, 1);
    // November: both are half staffed; previous work retains October's yield.
    for account in [&mut full, &mut half] {
        accrue_unpaid_work(account, 100, 1000, 13, 0, 5, 10, 1000, 1, 1);
    }
    assert_eq!(full.to_u128(), Some(1_800_000));
    assert_eq!(half.to_u128(), Some(1_200_000));
    accrue_unpaid_work(&mut full, 100, 1000, 13, 1000, 5, 10, 1000, 1, 1);
    assert_eq!(full, bigint::Big::default());
    // Grain taken up on 1 December reaches its first payday on 1 January.
    let mut young = bigint::Big::default();
    accrue_unpaid_work(&mut young, 100, 1000, 1, 0, 10, 10, 1000, 1, 1);
    assert_eq!(young, bigint::Big::default());
}

#[test]
fn production_carry_never_enters_a_levels_unpaid_work() {
    let rules = level_rules();
    let mut zero = shipped_production_fixture(&rules);
    farm_with(&rules, &mut zero, vec![level(0, 0, Some("pasture"), 13)]);
    rehydrate_market_prices(&rules, &mut zero).unwrap();
    let mut carry = zero.clone();
    let oats = good_at(&rules, "oats");
    carry.places[0].buildings[0].production_carries[0][oats] = 1;
    let date = Date {
        year: 768,
        month: 10,
        day: 2,
        hour: 12,
    };
    run_daily_economy(&rules, &mut zero, date).unwrap();
    run_daily_economy(&rules, &mut carry, date).unwrap();
    assert_eq!(
        zero.places[0].buildings[0].level_records[0].unpaid_work,
        carry.places[0].buildings[0].level_records[0].unpaid_work
    );
}

#[test]
fn non_growing_level_refuses_an_unpaid_account() {
    let rules = level_rules();
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = &definition.methods[1];
    assert!(!method.grows);
    let mut record = level(0, 1, None, 13);
    assert!(check_unpaid_accounts(&rules, definition, method, &record, "farm level 0").is_ok());
    record
        .unpaid_work
        .insert("white_fish".into(), bigint::Big::default());
    assert!(
        check_unpaid_accounts(&rules, definition, method, &record, "farm level 0")
            .unwrap_err()
            .contains("farm level 0")
    );
}

#[test]
fn paused_level_rejects_nonzero_unpaid_work_with_level_name() {
    let rules = level_rules();
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = &definition.methods[0];
    let mut record = level(0, 0, Some("pasture"), 13);
    record.paused = true;
    record.unpaid_work = seasonal_accounts(&rules, definition, method);
    *record.unpaid_work.values_mut().next().unwrap() = bigint::Big::new(1);
    let error =
        check_unpaid_accounts(&rules, definition, method, &record, "farm level 0").unwrap_err();
    assert!(error.contains("farm level 0"));
    assert!(error.contains("non-zero"));
}

#[test]
fn paused_level_state_round_trips() {
    let mut record = level(0, 0, Some("pasture"), 13);
    record.paused = true;
    let mut bytes = Vec::new();
    encode_level_records(&[record.clone()], &mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    assert_eq!(decode_level_records(&mut reader).unwrap(), vec![record]);
    reader.finish().unwrap();
}

#[test]
fn level_upkeep_year_round_trips_with_scheduled_baseline() {
    let mut record = level(0, 0, Some("pasture"), 13);
    record.upkeep_year.insert(
        "tools".into(),
        upkeep::YearToDate {
            worker_days_micro: 310_000_000,
            scheduled_milli: 85,
            ..Default::default()
        },
    );
    let mut bytes = Vec::new();
    encode_level_records(&[record.clone()], &mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    assert_eq!(decode_level_records(&mut reader).unwrap(), vec![record]);
    reader.finish().unwrap();
}

#[test]
fn unpaid_accounts_round_trip_without_a_fixed_integer_limit() {
    let mut record = level(0, 0, Some("pasture"), 13);
    let amount = bigint::Big::new(u128::MAX).add(&bigint::Big::new(1));
    record.unpaid_work.insert("oats".into(), amount);
    let mut bytes = Vec::new();
    encode_level_records(&[record.clone()], &mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    assert_eq!(decode_level_records(&mut reader).unwrap(), vec![record]);
    reader.finish().unwrap();
}
