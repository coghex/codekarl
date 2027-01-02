//! The real decision to replay a noon, on throwaway work of its private steps.

use std::collections::BTreeMap;

use crate::daily_consumption::run_noon_consumption_in_transaction;
use crate::fixtures;
use crate::fixtures::has_pending_supper;
use crate::fixtures::noon_places::{DATE, empty_ledger, give_one_herb, prices, world};
use crate::internal::missing_data;
use crate::step::daily_sequence::with_consumption_retry;
use crate::{DailyConsumptionLedger, EconomyState, Rules};

fn compare_replay(
    rules: &Rules,
    source: &EconomyState,
    prefix: &DailyConsumptionLedger,
    expected_entry: &str,
    expect_retry: bool,
) {
    let before = source.clone();
    let rows = prices(source);
    let jobs =
        crate::daily_consumption::noon_replay_probe::NoonReplayProbe::new(rules, source, &rows);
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
            assert!(matches!(&result, Err(crate::daily_consumption::ConsumptionError::Retry)));
            assert_ne!(
                next.places, source.places,
                "speculation mutated private places"
            );
            assert_eq!(
                &ledger, prefix,
                "gather must not replace the running ledger on failure"
            );
        } else {
            assert!(matches!(&result, Err(crate::daily_consumption::ConsumptionError::Data(error)) if error == &expected));
            assert_eq!(next.places, serial_places);
            assert_eq!(ledger, serial_ledger);
        }
        result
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
    let mut prefix = empty_ledger(&rules);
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
    let mut prefix = empty_ledger(&rules);
    prefix.ticked[herb] = u64::MAX - 1;
    let rows = prices(&state);
    let jobs =
        crate::daily_consumption::noon_replay_probe::NoonReplayProbe::new(&rules, &state, &rows);
    for (index, place) in state.places.iter().enumerate() {
        let mut local = empty_ledger(&rules);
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
    assert!(
        !crate::daily_consumption::noon_replay_probe::NoonReplayProbe::new(
            &rules,
            &unsafe_shape,
            &rows
        )
        .speculation_safe(&unsafe_shape.places)
    );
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
        assert!(has_pending_supper(&next));
        assert_eq!(segments.len(), source.places.len());
        Err::<(), _>(late.clone().into())
    });
    assert_eq!(result.unwrap_err(), late);
    assert_eq!(calls, [true]);
    assert_eq!(source, before);
}
