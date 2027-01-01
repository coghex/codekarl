//! Private noon consumption and the real replay decision on throwaway place work.

use super::*;
use crate::run_supper_staged;
use crate::step::daily_sequence::with_consumption_retry;
use ck_sim::Canonical;

fn stages(
    rules: &Rules,
    state: &EconomyState,
    present: bool,
) -> Option<Vec<contracts::PlaceAssetStage>> {
    if !present {
        return None;
    }
    Some(
        state
            .places
            .iter()
            .map(|place| {
                assert_eq!(place.prices_milli.len(), rules.goods.len());
                contracts::PlaceAssetStage::snapshot_for_book(place, &state.contracts).unwrap()
            })
            .collect(),
    )
}

fn staged_world(rules: &Rules) -> EconomyState {
    let mut state = world(rules);
    let farm = swap_tests::add_building(rules, &mut state.places[0], "farm", 1);
    state.places[0].buildings[farm].paused_owners = BTreeMap::from([(0, 1000)]);
    state.places[0].buildings[farm].stock[fixtures::good(rules, "oats")] = 20;
    state
}

#[test]
fn ck630_private_noon_matches_staged_and_reloaded_supper() {
    let rules = fixtures::shipped();
    let first = Date {
        month: 11,
        day: 1,
        ..DATE
    };
    for threads in [1, 8] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        for stage_mode in 0..3 {
            let stage_present = stage_mode != 0;
            pool.install(|| {
                let mut control = if stage_mode == 2 { staged_world(&rules) } else { world(&rules) };
                let mut private = control.clone();
                for date in [first, Date { day: 2, ..first }] {
                    let rows = prices(&control);
                    let control_stages = stages(&rules, &control, stage_present);
                    let private_stages = stages(&rules, &private, stage_present);
                    let mut a = prefix(&rules);
                    let mut b = a.clone();
                    let staged = run_noon_consumption(
                        &rules,
                        &mut control,
                        date,
                        &rows,
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        Some(&mut a),
                        control_stages,
                    )
                    .unwrap();
                    let direct = run_noon_consumption_in_transaction(
                        &rules,
                        &mut private,
                        date,
                        &rows,
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        &mut b,
                        private_stages,
                        true,
                    )
                    .unwrap();
                    assert_eq!(direct, staged);
                    assert_eq!(a, b);
                    assert_eq!(control, private);
                    assert_eq!(direct.1.kcal_eaten, 0);
                    let pending = private.supper.pending.as_ref().unwrap();
                    assert!(
                        pending
                            .places
                            .values()
                            .all(|row| row.stage.is_some() == stage_present)
                    );
                    if stage_mode == 1 {
                        assert!(pending.places.values().all(|row| row.stage == Some(contracts::StageAllowances::default())));
                    } else if stage_mode == 2 && date.day == 1 {
                        assert_ne!(
                            pending.places["zeta"].stage,
                            Some(contracts::StageAllowances::default())
                        );
                    }
                    for state in [&mut control, &mut private] {
                        state.supper.finish_noon(&rules, &state.places).unwrap();
                    }
                    let bytes = private.to_bytes().unwrap();
                    let mut reloaded = EconomyState::from_bytes(&bytes).unwrap();
                    rehydrate_market_prices(&rules, &mut reloaded).unwrap();
                    for (place, original) in reloaded.places.iter_mut().zip(&private.places) {
                        place.prices_milli.clone_from(&original.prices_milli);
                    }
                    assert_eq!(reloaded.supper, private.supper);
                    let evening = Date { hour: 18, ..date };
                    let expected =
                        run_supper(&rules, &mut control, evening, &BTreeMap::new()).unwrap();
                    let actual =
                        run_supper(&rules, &mut private, evening, &BTreeMap::new()).unwrap();
                    let resumed =
                        run_supper(&rules, &mut reloaded, evening, &BTreeMap::new()).unwrap();
                    assert_eq!(actual, expected);
                    assert_eq!(resumed, expected);
                    assert_eq!(private.to_bytes().unwrap(), control.to_bytes().unwrap());
                    assert_eq!(reloaded.to_bytes().unwrap(), control.to_bytes().unwrap());
                }
            });
        }
    }
}

fn noon_jobs<'a>(
    rules: &'a Rules,
    source: &'a EconomyState,
    rows: &'a [Vec<u64>],
) -> PlaceConsumptionInputs<'a> {
    let mut jobs = inputs(rules, source, rows);
    jobs.phase = ConsumptionPhase::Noon;
    jobs.first_noon = false;
    jobs
}

fn compare_replay(
    rules: &Rules,
    source: &EconomyState,
    prefix: &DailyConsumptionLedger,
    expected_entry: &str,
    expect_retry: bool,
) {
    let before = source.clone();
    let rows = prices(source);
    let jobs = noon_jobs(rules, source, &rows);
    let mut serial_places = source.places.clone();
    let mut serial_ledger = prefix.clone();
    let expected = jobs
        .serial(&mut serial_places, &mut serial_ledger)
        .err()
        .unwrap();
    assert_eq!(expected.entry, expected_entry);
    let mut calls = Vec::new();
    let actual = with_consumption_retry(|parallel| {
        assert_eq!(&before, source);
        calls.push(parallel);
        let mut next = source.clone();
        let mut ledger = prefix.clone();
        let result = jobs.run_private(&mut next.places, &mut ledger, parallel);
        if parallel && expect_retry {
            assert!(matches!(&result, Err(ConsumptionError::Retry)));
            assert_ne!(
                next.places, source.places,
                "speculation mutated private places"
            );
            assert_eq!(
                &ledger, prefix,
                "gather must not replace the running ledger on failure"
            );
        } else {
            assert!(matches!(&result, Err(ConsumptionError::Data(error)) if error == &expected));
            assert_eq!(next.places, serial_places);
            assert_eq!(ledger, serial_ledger);
        }
        result.map(|_| ())
    })
    .unwrap_err();
    assert_eq!(actual, expected);
    assert_eq!(&before, source);
    assert_eq!(
        calls,
        if expect_retry {
            vec![true, false]
        } else {
            vec![true]
        }
    );
}

#[test]
fn ck630_replay_local_failure_and_earlier_running_overflow() {
    let rules = fixtures::shipped();
    let herb = fixtures::good(&rules, "herbs");
    let mut state = world(&rules);
    let first = &mut state.places[0];
    first.buildings.clear();
    for pop in &mut first.pops {
        pop.employment.clear();
    }
    give_one_herb(&rules, first);
    first.pops[1].consumption.food_part_pm = 1001;
    let mut prefix = DailyConsumptionLedger::place_totals(&rules);
    for threads in [1, 8] {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                prefix.ticked[herb] = u64::MAX - 1;
                compare_replay(&rules, &state, &prefix, "food.necessities", true);
                prefix.ticked[herb] = u64::MAX;
                compare_replay(&rules, &state, &prefix, "ledger.daily.ticked", true);
            });
    }
}

#[test]
fn ck630_replay_failed_ordered_merge_and_unsafe_dimensions() {
    let rules = fixtures::shipped();
    let herb = fixtures::good(&rules, "herbs");
    let mut state = world(&rules);
    give_one_herb(&rules, &mut state.places[0]);
    give_one_herb(&rules, &mut state.places[1]);
    let mut prefix = DailyConsumptionLedger::place_totals(&rules);
    prefix.ticked[herb] = u64::MAX - 1;
    let rows = prices(&state);
    let jobs = noon_jobs(&rules, &state, &rows);
    for (index, place) in state.places.iter().enumerate() {
        let mut local = DailyConsumptionLedger::place_totals(&rules);
        jobs.consume_place(index, &mut place.clone(), &rows[index], &mut local)
            .unwrap();
        assert_eq!(local.ticked[herb], u64::from(index < 2));
    }
    for threads in [1, 8] {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                compare_replay(&rules, &state, &prefix, "ledger.daily.ticked", true);
            });
    }
    let mut unsafe_shape = state;
    unsafe_shape.places[2].pops[0]
        .consumption
        .ticking_carries
        .clear();
    let rows = prices(&unsafe_shape);
    assert!(!noon_jobs(&rules, &unsafe_shape, &rows).speculation_safe(&unsafe_shape.places));
    compare_replay(&rules, &unsafe_shape, &prefix, "ledger.daily.ticked", false);
}

#[test]
fn ck630_late_failure_does_not_replay_successful_noon() {
    let rules = fixtures::shipped();
    let source = world(&rules);
    let before = source.clone();
    let rows = prices(&source);
    let late = missing_data("ledger.demography".into(), "test late failure");
    let mut calls = Vec::new();
    let result = with_consumption_retry(|parallel| {
        calls.push(parallel);
        let mut next = source.clone();
        let mut segments = Vec::new();
        run_noon_consumption_in_transaction(
            &rules,
            &mut next,
            DATE,
            &rows,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &mut segments,
            None,
            parallel,
        )?;
        assert_ne!(next, source);
        assert!(next.supper.pending.is_some());
        assert_eq!(segments.len(), source.places.len());
        Err::<(), _>(late.clone().into())
    });
    assert_eq!(result.unwrap_err(), late);
    assert_eq!(calls, [true]);
    assert_eq!(source, before);
}

#[test]
fn run_supper_staged_matches_run_supper_and_validates_original_places() {
    let rules = fixtures::shipped();
    let date = Date {
        month: 11,
        day: 1,
        ..DATE
    };
    let evening = Date { hour: 18, ..date };
    for threads in [1, 8] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| {
            for use_stage in [false, true] {
                let mut base = if use_stage {
                    staged_world(&rules)
                } else {
                    world(&rules)
                };
                let rows = prices(&base);
                let stage_arg = stages(&rules, &base, use_stage);
                let mut segs = prefix(&rules);
                run_noon_consumption(
                    &rules,
                    &mut base,
                    date,
                    &rows,
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    Some(&mut segs),
                    stage_arg,
                )
                .unwrap();
                base.supper.finish_noon(&rules, &base.places).unwrap();

                let mut control = base.clone();
                let mut staged = base.clone();
                let expected = run_supper(&rules, &mut control, evening, &BTreeMap::new()).unwrap();
                let actual =
                    run_supper_staged(&rules, &mut staged, &base.places, evening, &BTreeMap::new())
                        .unwrap();
                assert_eq!(actual, expected);
                assert_eq!(staged.to_bytes().unwrap(), control.to_bytes().unwrap());

                // Mismatched original_places length is rejected cleanly.
                let mut bad_len = base.clone();
                let err = run_supper_staged(
                    &rules,
                    &mut bad_len,
                    &base.places[..base.places.len() - 1],
                    evening,
                    &BTreeMap::new(),
                )
                .unwrap_err();
                assert_eq!(err.entry, "supper.boundary");

                // Wrong hour returns the same error as run_supper.
                let wrong_hour = Date { hour: 17, ..date };
                let mut ctrl_err = base.clone();
                let mut staged_err = base.clone();
                let expected_err =
                    run_supper(&rules, &mut ctrl_err, wrong_hour, &BTreeMap::new()).unwrap_err();
                let actual_err = run_supper_staged(
                    &rules,
                    &mut staged_err,
                    &base.places,
                    wrong_hour,
                    &BTreeMap::new(),
                )
                .unwrap_err();
                assert_eq!(actual_err, expected_err);
            }
        });
    }
}
