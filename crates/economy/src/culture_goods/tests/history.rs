//! Cultural usage history, learning and aggregate tests.

use super::*;

use ck_sim::Canonical;

#[test]
fn defaults_add_knowledge_and_replace_factors() {
    let parent = Defaults {
        known: vec!["a".into()],
        factor: [("a".into(), 1250)].into(),
        arrival: std::collections::BTreeMap::new(),
    };
    let local = Defaults {
        known: vec!["b".into()],
        factor: [("a".into(), 1500)].into(),
        arrival: std::collections::BTreeMap::new(),
    };
    let state = opening(&["a".into(), "b".into(), "c".into()], &parent, &local);
    assert_eq!(
        state
            .iter()
            .map(|e| (e.known, e.factor_pm))
            .collect::<Vec<_>>(),
        [(true, 1500), (true, 1000), (false, 1000)]
    );
}

#[test]
fn learning_precedes_january_update_and_saved_counts_round_trip() {
    let mut state = opening(&["a".into()], &Defaults::default(), &Defaults::default());
    state[0].used_year = 99_000;
    advance_for_tests(&mut state, 2000, &[50], &[10], false, 100, 250, 2000).unwrap();
    assert!(!state[0].known);
    state[0].used_year = 100_000;
    state[0].wanted_year = 50_000;
    state[0] = CultureGood::from_bytes(&state[0].to_bytes().unwrap()).unwrap();
    advance_for_tests(&mut state, 2000, &[50], &[10], true, 100, 250, 2000).unwrap();
    assert!(state[0].known);
    assert_eq!(
        (state[0].factor_pm, state[0].used_year, state[0].wanted_year),
        (1000, 0, 0)
    );
    advance_for_tests(&mut state, 0, &[50], &[10], false, 100, 250, 2000).unwrap();
    assert!(state[0].known);
}

#[test]
fn habit_handles_equal_zero_and_double_use_with_one_rounding() {
    let mut state = opening(
        &["a".into(), "b".into()],
        &Defaults {
            known: vec!["a".into(), "b".into()],
            ..Defaults::default()
        },
        &Defaults::default(),
    );
    state[0].used_year = 2000;
    state[0].wanted_year = 1000;
    state[1].used_year = 0;
    state[1].wanted_year = 1000;
    advance_for_tests(&mut state, 20, &[50, 50], &[10, 10], true, 100, 250, 2000).unwrap();
    assert_eq!((state[0].factor_pm, state[1].factor_pm), (1100, 900));
}

#[test]
fn habit_rounds_the_exact_half_up_before_clamping() {
    let mut state = opening(
        &["a".into(), "b".into()],
        &Defaults {
            known: vec!["a".into(), "b".into()],
            ..Defaults::default()
        },
        &Defaults::default(),
    );
    state[0].factor_pm = 500;
    state[0].used_year = 5;
    state[1].used_year = 3;
    state[0].wanted_year = 1;
    state[1].wanted_year = 1;
    advance_for_tests(&mut state, 20, &[50, 50], &[10, 10], true, 100, 250, 2000).unwrap();
    assert_eq!(state[0].factor_pm, 513);
}

#[test]
fn empty_cultures_and_zero_use_never_learn_and_population_changes_threshold() {
    let mut state = opening(&["a".into()], &Defaults::default(), &Defaults::default());
    state[0].used_year = 75_000;
    advance_for_tests(&mut state, 0, &[50], &[10], false, 100, 250, 2000).unwrap();
    assert!(!state[0].known);
    advance_for_tests(&mut state, 2000, &[50], &[10], false, 100, 250, 2000).unwrap();
    assert!(!state[0].known);
    advance_for_tests(&mut state, 1500, &[50], &[10], false, 100, 250, 2000).unwrap();
    assert!(state[0].known);
    let mut none = opening(&["a".into()], &Defaults::default(), &Defaults::default());
    advance_for_tests(&mut none, 1, &[50], &[10], false, 100, 250, 2000).unwrap();
    assert!(!none[0].known);
}

#[test]
fn habit_preserves_equal_or_unwanted_shares_and_clamps_both_limits() {
    let defaults = Defaults {
        known: vec!["a".into(), "b".into(), "c".into()],
        ..Defaults::default()
    };
    let mut state = opening(
        &["a".into(), "b".into(), "c".into()],
        &defaults,
        &Defaults::default(),
    );
    state[0].used_year = 1000;
    state[0].wanted_year = 1000;
    state[1].used_year = 1000;
    state[1].wanted_year = 1000;
    state[2].used_year = 9_000; // No want: excluded entirely.
    advance_for_tests(
        &mut state,
        20,
        &[50, 50, 50],
        &[10, 10, 10],
        true,
        100,
        250,
        2000,
    )
    .unwrap();
    assert_eq!(
        state
            .iter()
            .map(|entry| entry.factor_pm)
            .collect::<Vec<_>>(),
        [1000, 1000, 1000]
    );
    state[0].factor_pm = 1990;
    state[1].factor_pm = 260;
    state[0].used_year = 2000;
    state[0].wanted_year = 1000;
    state[1].used_year = 0;
    state[1].wanted_year = 1000;
    advance_for_tests(
        &mut state,
        20,
        &[50, 50, 50],
        &[10, 10, 10],
        true,
        100,
        250,
        2000,
    )
    .unwrap();
    assert_eq!((state[0].factor_pm, state[1].factor_pm), (2000, 250));
}
