//! Switch schedule.

use super::*;

#[test]
fn a_non_growing_move_is_mature_and_drops_old_accounts() {
    let (rules, mut state, land) = march();
    crate::tests::stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
    let oats = good_at(&rules, "oats");
    let wood = good_at(&rules, "hardwood");
    state.places[0].buildings[0].level_records[0]
        .unpaid_work
        .insert("oats".into(), Big::new(50 * 144_000));
    let mut baseline = state.clone();
    apply_plans(&rules, &mut baseline, &land, on(3, YEAR), 1);
    step(&rules, &mut state, &land, on(3, YEAR));
    let farm = &state.places[0].buildings[0];
    assert_eq!(
        farm.level_records,
        vec![LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            weight_pm: 1000,
            boat: None,
            boat_wear: crate::boat_wear::BoatWear::default(),
            paused: false,
            number: 0,
            method: 2,
            ground: Some("forest".into()),
            paydays: 13,
            unpaid_work: BTreeMap::new(),
            upkeep_year: BTreeMap::from([(
                "tools".into(),
                crate::upkeep::YearToDate {
                    worker_days_micro: 10_000_000,
                    scheduled_milli: 3,
                    ..Default::default()
                }
            )]),
            unpaid_month: BTreeMap::new(),
            shear_month: crate::upkeep::ShearMonth::default(),
            last_switch: Some((YEAR, 3)),
            byproduct_carries: BTreeMap::new(),
            paydays_at_pause: None,
            paused_month: None,
        }]
        .into()
    );
    assert_eq!(farm.method_levels, vec![0, 0, 1, 0]);
    let def = definition(&rules, farm).unwrap();
    assert_eq!(
        (
            farm.method_suitability.clone(),
            farm.herd_grazing_sums.clone()
        ),
        derive_level_sums(&rules, def, &farm.level_records).unwrap()
    );
    // The building's levels, workers, carries, wage history and stores are as the month's production left them.
    let base = &baseline.places[0].buildings[0];
    assert_eq!(
        (
            farm.levels,
            &farm.employment,
            &farm.production_carries,
            &farm.wage_history,
            &farm.paid_history,
            &farm.paid_years,
            &farm.wage_offers,
            &farm.fee_pending,
            &farm.stock,
        ),
        (
            base.levels,
            &base.employment,
            &base.production_carries,
            &base.wage_history,
            &base.paid_history,
            &base.paid_years,
            &base.wage_offers,
            &base.fee_pending,
            &base.stock,
        )
    );
    // What the level had worked for and not been paid is gone, and nothing was paid for it.
    assert_eq!(held(&state, oats), held(&baseline, oats));
    validate_level_records(&rules, &state).unwrap();
    // No wood is made in April–October; check the season as data and the boundary days through the live driver.
    assert!(
        rules.seasons["hardwood"][3..10]
            .iter()
            .all(|share| *share == 0)
    );
    let mut paid = Vec::new();
    for month in [4, 11, 12] {
        let ledger = step(&rules, &mut state, &land, on(month, YEAR));
        let record = &state.places[0].buildings[0].level_records[0];
        assert_eq!(
            (record.method, record.last_switch, record.paydays),
            (2, Some((YEAR, 3)), 13)
        );
        assert_eq!(ledger.produced[oats], 0, "month {month}: no crop");
        paid.push(ledger.produced[wood]);
    }
    assert_eq!(paid[0], 0, "April");
    assert_eq!(
        (paid[1], paid[2]),
        (5, 4),
        "daily mature wood is no longer used as tools"
    );
}

#[test]
fn a_level_that_switched_this_year_is_not_tried_and_is_tried_again_in_the_next() {
    let (rules, state, land) = march();
    let prices = vec![1; rules.goods.len()];
    for (switched, tried) in [
        (Some((YEAR, 3)), false),
        (Some((YEAR - 1, 12)), true),
        (None, true),
    ] {
        let mut case = state.clone();
        case.places[0].buildings[0].level_records[0].last_switch = switched;
        let looked = look_in_year_with_test_offers(
            &rules,
            &case.places[0],
            &land,
            0,
            3,
            Some(YEAR),
            &prices,
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(!looked.moves.is_empty(), tried, "{switched:?}");
        step(&rules, &mut case, &land, on(3, YEAR));
        assert_eq!(methods(&case, 0) == vec![2], tried, "{switched:?}");
        let record = &case.places[0].buildings[0].level_records[0];
        assert_eq!(
            record.last_switch,
            if tried { Some((YEAR, 3)) } else { switched }
        );
    }
}

#[test]
fn equal_size_look_groups_records_and_picks_the_lower_unpaid_account() {
    let (rules, mut state, mut land) = march();
    land.land_cells.insert("forest".into(), 8);
    farm_with(
        &rules,
        &mut state,
        vec![
            level(0, 0, Some("pasture"), 13),
            level(1, 0, Some("pasture"), 13),
        ],
    );
    state.places[0].buildings[0].herds.fill(0);
    state.places[0].buildings[0].level_records[1]
        .unpaid_work
        .insert("oats".into(), Big::new(50 * 144_000));
    let prices = vec![1; rules.goods.len()];
    let result = look_in_year_with_test_offers(
        &rules,
        &state.places[0],
        &land,
        0,
        3,
        Some(YEAR),
        &prices,
        &BTreeMap::new(),
    )
    .unwrap();
    assert!(
        result
            .moves
            .iter()
            .any(|entry| entry.method == 2 && entry.level == 0)
    );
    assert!(
        !result
            .moves
            .iter()
            .any(|entry| entry.method == 2 && entry.level == 1)
    );
    let best = &result.moves[result.answer.unwrap()];
    assert_eq!((best.method, best.level), (2, 0));
}

#[test]
fn two_levels_that_pass_move_one_a_month_the_larger_surplus_first() {
    let (rules, mut state, mut land) = march();
    land.land_cells.insert("forest".into(), 8);
    farm_with(
        &rules,
        &mut state,
        vec![
            level(0, 0, Some("pasture"), 13),
            level(1, 0, Some("pasture"), 13),
        ],
    );
    state.places[0].buildings[0].herds.fill(0);
    state.places[0].buildings[0].level_records[0]
        .unpaid_work
        .insert("oats".into(), Big::new(50 * 144_000));
    step(&rules, &mut state, &land, on(3, YEAR));
    assert_eq!(
        methods(&state, 0),
        vec![0, 2],
        "level 1, with nothing unpaid, has the larger surplus"
    );
    step(&rules, &mut state, &land, on(4, YEAR));
    assert_eq!(
        methods(&state, 0),
        vec![2, 2],
        "level 0 is looked at again in April, with level 1 among the other levels"
    );
    let years: Vec<_> = state.places[0].buildings[0]
        .level_records
        .iter()
        .map(|record| record.last_switch)
        .collect();
    assert_eq!(years, vec![Some((YEAR, 4)), Some((YEAR, 3))]);
}

#[test]
fn a_save_with_a_year_of_last_switch_after_the_game_is_refused_naming_the_level() {
    let (_, mut state, _) = march();
    state.places[0].buildings[0].level_records[0].last_switch = Some((YEAR, 3));
    crate::validate_switch_years(&state, YEAR, 3).unwrap();
    crate::validate_switch_years(&state, YEAR, 4).unwrap();
    for stamp in [(YEAR, 0), (YEAR, 13), (YEAR, 4)] {
        state.places[0].buildings[0].level_records[0].last_switch = Some(stamp);
        let error = crate::validate_switch_years(&state, YEAR, 3).unwrap_err();
        assert!(error.contains("fixture") && error.contains("farm") && error.contains("level 0"));
    }
    state.places[0].buildings[0].level_records[0].last_switch = Some((YEAR - 1, 12));
    crate::validate_switch_years(&state, YEAR, 1).unwrap();
    state.places[0].buildings[0].level_records[0].last_switch = Some((YEAR, 3));
    let error = crate::validate_switch_years(&state, YEAR - 1, 3).unwrap_err();
    assert!(
        error.contains("fixture") && error.contains("farm") && error.contains("level 0"),
        "{error}"
    );
    let bytes = state.to_bytes().unwrap();
    let loaded = EconomyState::from_bytes(&bytes).unwrap();
    assert_eq!(loaded.to_bytes().unwrap(), bytes);
    assert_eq!(
        loaded.places[0].buildings[0].level_records[0].last_switch,
        Some((YEAR, 3))
    );
}
