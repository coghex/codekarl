//! Full driver equivalence for joint and non-joint noon transactions.

use crate::daily_consumption::ConsumptionError;
use crate::step::daily_sequence::*;
use crate::{
    EconomyState, JointDailyInputs, LandCounts, ProductionLedger, Rules, contracts, culture_goods,
    daily_ledger, fixtures, place_hour, population, run_supper,
};
use ck_sim::{Canonical, Date};
use std::collections::BTreeMap;

fn two_places(rules: &Rules) -> EconomyState {
    let places = ["zeta", "alpha"]
        .into_iter()
        .enumerate()
        .map(|(index, id)| {
            let mut place = fixtures::place(rules, 1);
            place.id = id.into();
            place.pops[0].id = ck_sim::pop_id(index as u64 + 1);
            place.pops[0].stock[fixtures::good(rules, "oats")] = 40;
            fixtures::prepare_test_people(&mut place);
            let cells = place
                .pops
                .iter()
                .map(|pop| pop.cells.clone())
                .collect::<Vec<_>>();
            let diseases = crate::disease::seed_place(
                &rules.diseases.disease,
                &cells,
                &mut ck_sim::Stream::new(0, "disease.place", ck_sim::GameTime::from_hours(0)),
                false,
            )
            .unwrap();
            for (pop, disease) in place.pops.iter_mut().zip(diseases) {
                pop.disease_state = disease;
            }
            place
        })
        .collect();
    EconomyState {
        places,
        next_pop_serial: 3,
        ..EconomyState::default()
    }
}

fn attempt(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    joint: bool,
    parallel: bool,
) -> ProductionLedger {
    let empty = BTreeMap::new();
    let neighbours = state
        .places
        .iter()
        .map(|place| (place.id.clone(), Vec::new()))
        .collect();
    let shelter = state
        .places
        .iter()
        .map(|place| (place.id.clone(), 0))
        .collect();
    let land = state
        .places
        .iter()
        .map(|place| (place.id.clone(), LandCounts::default()))
        .collect();
    let named = state
        .places
        .iter()
        .map(|place| {
            (
                place.id.clone(),
                vec![population::Population::default(); place.pops.len()],
            )
        })
        .collect();
    let input = JointDailyInputs {
        named: &named,
        quality: &empty,
        shelter: &shelter,
        recruitment: &neighbours,
        disease_neighbours: &neighbours,
        disease_sea_neighbours: &neighbours,
        land: &land,
        trade: &neighbours,
        degree_hours: &shelter,
        latitudes: &BTreeMap::new(),
        seed: 42,
        marriage_law: false,
        grazing: crate::grazing::GrazingAccess::all_open(),
    };
    if parallel {
        run_daily_economy_impl(
            rules,
            state,
            date,
            input.quality,
            input.shelter,
            input.recruitment,
            &BTreeMap::new(),
            input.land,
            input.trade,
            input.degree_hours,
            input.latitudes,
            joint.then_some(&input),
        )
        .unwrap()
    } else {
        run_daily_economy_attempt(
            rules,
            state,
            date,
            input.quality,
            input.shelter,
            input.recruitment,
            input.land,
            input.trade,
            input.degree_hours,
            input.latitudes,
            joint.then_some(&input),
            false,
        )
        .unwrap()
    }
}

fn complete_day(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    joint: bool,
) -> (crate::DailyConsumptionLedger, Vec<daily_ledger::Segment>) {
    let noon = ck_sim::GameTime::from_date(date).unwrap().hours();
    let mut supper = None;
    for hour in 0..24 {
        let when = ck_sim::GameTime::from_hours(noon + hour);
        let date = when.date().unwrap();
        if date.hour == 18 {
            supper = Some(run_supper(rules, state, date, &BTreeMap::new()).unwrap());
        }
        crate::run_trade_hour(rules, state, date).unwrap();
        if joint {
            let named = state
                .places
                .iter()
                .map(|place| {
                    (
                        place.id.clone(),
                        vec![population::Population::default(); place.pops.len()],
                    )
                })
                .collect();
            let temperature = state
                .places
                .iter()
                .map(|place| (place.id.clone(), 140))
                .collect();
            place_hour::apply(
                rules,
                state,
                &place_hour::Inputs {
                    quality: &BTreeMap::new(),
                    named: &named,
                    temperature: &temperature,
                    seed: 42,
                    when,
                },
            )
            .unwrap();
        }
    }
    supper.unwrap()
}

#[test]
fn ck630_joint_and_non_joint_payday_and_following_noon() {
    let rules = fixtures::shipped();
    for joint in [false, true] {
        let mut control = two_places(&rules);
        let mut one = control.clone();
        let mut eight = control.clone();
        let pool1 = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .unwrap();
        let pool8 = rayon::ThreadPoolBuilder::new()
            .num_threads(8)
            .build()
            .unwrap();
        for day in [1, 2] {
            let date = Date {
                year: 768,
                month: 11,
                day,
                hour: 12,
            };
            let expected = pool1.install(|| attempt(&rules, &mut control, date, joint, false));
            let actual1 = pool1.install(|| attempt(&rules, &mut one, date, joint, true));
            let actual8 = pool8.install(|| attempt(&rules, &mut eight, date, joint, true));
            assert_eq!(actual1, expected);
            assert_eq!(actual8, expected);
            assert_eq!(one, control);
            assert_eq!(eight, control);
            assert!(fixtures::has_pending_supper(&one));
            assert_eq!(actual1.daily_consumption.as_ref().unwrap().kcal_eaten, 0);
            let expected = pool1.install(|| complete_day(&rules, &mut control, date, joint));
            assert_eq!(
                pool1.install(|| complete_day(&rules, &mut one, date, joint)),
                expected
            );
            assert_eq!(
                pool8.install(|| complete_day(&rules, &mut eight, date, joint)),
                expected
            );
            assert_eq!(one.to_bytes().unwrap(), control.to_bytes().unwrap());
            assert_eq!(eight.to_bytes().unwrap(), control.to_bytes().unwrap());
        }
    }
}

fn populated_staging_world(rules: &Rules) -> EconomyState {
    let mut state = two_places(rules);
    fixtures::seed_supper_state(&mut state, Some(12), Some(18), Some(36));
    state.contracts.estates.insert(
        99,
        contracts::EstateHold {
            pop: 99,
            place: "zeta".into(),
            personal: BTreeMap::from([(0, 7)]),
            ..contracts::EstateHold::default()
        },
    );
    state.culture_goods.insert(
        "culture".into(),
        vec![culture_goods::CultureGood {
            known: true,
            factor_pm: 731,
            used_year: 742,
            wanted_year: 753,
            arrival: None,
            comparison: None,
            skipped_year: Some(767),
        }],
    );
    state.culture_samples.insert(
        "culture".into(),
        culture_goods::CultureSample {
            people: 347,
            year: 768,
            month: 10,
        },
    );
    state.trade.vehicles = 17;
    state.trade.jobs = 19;
    state.trade.expeditions = 23;
    state.waters.seed = 37;
    state.next_pop_serial = 61;
    state.provisional_opening = true;
    for (place, value) in state.places.iter_mut().zip([43, 47]) {
        place.prices_milli[0] = value;
        place.month_opening_prices_milli = vec![value + 10];
        place.price_drift_carries = vec![-17];
        place.last_market_orders = Some(crate::DailyMarketOrders {
            buy_units: vec![u128::from(value)],
            sell_units: vec![8],
            ..crate::DailyMarketOrders::default()
        });
        place.counters.closed = true;
        place.dh_month_now = value + 100;
    }
    state
}

#[test]
fn ck633_staging_matches_derived_clone_and_is_independent() {
    let rules = fixtures::shipped();
    for threads in [1, 8] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        for count in 0..=2 {
            let mut source = populated_staging_world(&rules);
            source.places.truncate(count);
            let expected = source.clone();
            let mut staged = pool.install(|| stage_daily_state(&source));
            assert_eq!(staged, expected);
            assert!(staged.provisional_opening);
            assert_eq!(
                staged
                    .places
                    .iter()
                    .map(|place| place.id.as_str())
                    .collect::<Vec<_>>(),
                ["zeta", "alpha"][..count]
            );
            fixtures::clear_pending_supper(&mut staged);
            staged.contracts.estates.clear();
            staged.culture_goods.clear();
            staged.culture_samples.clear();
            staged.trade.vehicles += 1;
            staged.waters.seed += 1;
            staged.next_pop_serial += 1;
            staged.provisional_opening = false;
            for place in &mut staged.places {
                place.prices_milli[0] += 1;
                place.last_market_orders = None;
                place.pops[0].stock[0] += 1;
            }
            assert_ne!(staged, expected);
            assert_eq!(source, expected);
        }
    }
}

#[test]
fn ck633_commit_matches_ordinary_replacement_across_place_counts() {
    let rules = fixtures::shipped();
    for threads in [1, 8] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        for old_count in 0..=2 {
            for new_count in 0..=2 {
                let mut original = populated_staging_world(&rules);
                original.places.truncate(old_count);
                let mut replacement = populated_staging_world(&rules);
                replacement.places.truncate(new_count);
                replacement.next_pop_serial += 1;
                replacement.provisional_opening = false;
                fixtures::clear_pending_supper(&mut replacement);
                replacement.trade.jobs += 1;
                replacement.places.reverse();
                let mut control = original.clone();
                drop(std::mem::replace(&mut control, replacement.clone()));
                pool.install(|| commit_daily_state(&mut original, replacement));
                assert_eq!(original, control);
            }
        }
    }
}

fn failing_attempt(
    rules: &Rules,
    source: &mut EconomyState,
    parallel: bool,
) -> Result<ProductionLedger, ConsumptionError> {
    run_daily_economy_attempt(
        rules,
        source,
        Date {
            year: 768,
            month: 11,
            day: 2,
            hour: 12,
        },
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        None,
        parallel,
    )
}

#[test]
fn ck633_after_staging_error_keeps_caller_and_replay_starts_fresh() {
    let rules = fixtures::shipped();
    for threads in [1, 8] {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                let mut source = two_places(&rules);
                source.places[1].pops[0].stock.clear();
                let before = source.clone();
                let serial = failing_attempt(&rules, &mut source, false)
                    .unwrap_err()
                    .data();
                assert_eq!(source, before);
                let mut calls = Vec::new();
                let actual = with_consumption_retry(|parallel| {
                    calls.push(parallel);
                    assert_eq!(source, before);
                    failing_attempt(&rules, &mut source, parallel)
                })
                .unwrap_err();
                assert_eq!(actual, serial);
                assert_eq!(calls, [true]);
                assert_eq!(source, before);

                let mut source = two_places(&rules);
                fixtures::set_supper_last_completed(
                    &mut source,
                    Some(
                        ck_sim::GameTime::from_date(Date {
                            year: 768,
                            month: 11,
                            day: 1,
                            hour: 18,
                        })
                        .unwrap()
                        .hours(),
                    ),
                );
                source.places[1].pops[0].consumption.food_part_pm = 1001;
                let before = source.clone();
                let serial = failing_attempt(&rules, &mut source, false)
                    .unwrap_err()
                    .data();
                assert_eq!(serial.entry, "food.necessities");
                assert_eq!(source, before);
                let mut calls = Vec::new();
                let actual = with_consumption_retry(|parallel| {
                    calls.push(parallel);
                    assert_eq!(source, before);
                    let result = failing_attempt(&rules, &mut source, parallel);
                    assert_eq!(source, before);
                    if parallel {
                        assert!(matches!(&result, Err(ConsumptionError::Retry)));
                    }
                    result
                })
                .unwrap_err();
                assert_eq!(actual, serial);
                assert_eq!(calls, [true, false]);
                assert_eq!(source, before);
            });
    }
}
