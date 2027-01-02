//! The accepted interleaved serial walk is the oracle for the new dispatch.

use super::*;
use crate::fixtures::death_hours::{
    adults, due_death, elders, inputs_for, place_with_people, rules, when,
};
use crate::{
    Employment, PlaceState, SexCounts, conditions, deaths, fixtures, place_death_plan,
    population::{Memberships, Sex},
    trade_data::{Hands, Job, JobKind},
};
use ck_sim::{Canonical, exact_ratio::ExactRatio};

fn serial_apply(
    rules: &Rules,
    economy: &mut EconomyState,
    inputs: &Inputs<'_>,
) -> Result<(), DataError> {
    enum Staged {
        Events(Box<PlaceState>),
        Quiet(Vec<QuietPop>),
    }
    let date = inputs.when.date().map_err(|_| fail())?;
    let mut staged = Vec::with_capacity(economy.places.len());
    let mut contracts = economy.contracts.clone();
    for place in &economy.places {
        let named = inputs.named.get(&place.id).ok_or_else(fail)?;
        let temperature = *inputs.temperature.get(&place.id).ok_or_else(fail)?;
        let quiet_work =
            crate::place_accidents::quiet(rules, place, named, inputs.seed, inputs.when)?;
        let quiet = if quiet_work {
            quiet_populations(rules, place, named, temperature)?
        } else {
            None
        };
        if let Some(pops) = quiet {
            staged.push(Staged::Quiet(pops));
        } else {
            let mut next = place.clone();
            prepare_place_counters(&mut next, date);
            crate::place_accidents::hour_in_place(
                rules,
                &mut next,
                named,
                inputs.seed,
                inputs.when,
                Some(&mut contracts),
            )?;
            crate::place_deliveries::hour_in_place(rules, &mut next, named, Some(&mut contracts))?;
            place_death_plan::hour_at_temperature_in_place(
                rules,
                &mut next,
                named,
                temperature,
                Some(&mut contracts),
            )?;
            staged.push(Staged::Events(Box::new(next)));
        }
    }
    for (place, changes) in economy.places.iter_mut().zip(staged) {
        match changes {
            Staged::Events(next) => *place = *next,
            Staged::Quiet(pops) => {
                prepare_place_counters(place, date);
                let cold_index = rules
                    .causes
                    .cause
                    .iter()
                    .position(|c| c.id == "cold")
                    .ok_or_else(place_death_plan::fail)?;
                for (pop, change) in place.pops.iter_mut().zip(pops) {
                    pop.delivery_plan = change.delivery;
                    pop.cold_state = change.cold;
                    for (cell, update) in pop.death_plans.cells.iter_mut().zip(change.death_updates)
                    {
                        let (carry, cold_credit, next_hour) =
                            update.ok_or_else(place_death_plan::fail)?;
                        cell.as_mut()
                            .ok_or_else(place_death_plan::fail)?
                            .apply_preview(cold_index, carry, cold_credit, next_hour);
                    }
                }
            }
        }
    }
    economy.contracts = contracts;
    Ok(())
}

fn due_delivery(rules: &Rules) -> (PlaceState, Population) {
    let named = adults(Sex::Woman, 1);
    let mut place = place_with_people(rules, "child", 4, adults(Sex::Woman, 2), &named);
    place.pops[0].delivery_plan.plan_day(24_000_000);
    (place, named)
}

fn accident_with_away_worker(rules: &Rules) -> PlaceState {
    let mut place = place_with_people(rules, "work", 5, adults(Sex::Man, 2), &adults(Sex::Man, 1));
    let building = crate::swap_tests::add_building(rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let employment = Employment {
        workers: 2,
        jobs: BTreeMap::from([("peasant_labour".into(), 2)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { men: 2, women: 0 })]),
        labour: BTreeMap::new(),
    };
    place.buildings[building].employment[0] = employment.clone();
    place.pops[0].employment[building] = employment;
    place.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: vec![],
        need_animals: vec![],
        stock: vec![],
        animals: vec![],
        fleece: BTreeMap::new(),
        conditions: crate::herd_condition::Conditions::default(),
        hands: Some(Hands {
            pop: 0,
            count: 1,
            by_building: vec![],
            rows: vec![crate::away::AwayRow {
                building: Some(u32::try_from(building).unwrap()),
                job: Some("peasant_labour".into()),
                sex: Sex::Man,
                count: 1,
                flagged: 0,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [1, 0, 0, 0],
            }],
            started: 0,
            done: 1,
            paid: vec![],
        }),
        given_up: None,
    });
    place
}

fn compare(
    rules: &Rules,
    original: &EconomyState,
    inputs: &Inputs<'_>,
) -> (Result<(), DataError>, EconomyState) {
    let mut serial = original.clone();
    let expected = serial_apply(rules, &mut serial, inputs);
    for threads in [1, 8] {
        let mut actual = original.clone();
        let result = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| apply(rules, &mut actual, inputs));
        assert_eq!(result, expected);
        assert_eq!(actual, serial);
        if result.is_err() {
            assert_eq!(&actual, original);
        }
    }
    if expected.is_err() {
        assert_eq!(&serial, original);
    }
    (expected, serial)
}

#[test]
fn ck635_interleaved_events_and_quiet_places_match_serial_in_both_work_windows() {
    let rules = rules();
    let mut quiet = place_with_people(&rules, "zeta", 1, elders(2), &elders(2));
    quiet.pops[0].demography.prepare_month(768, 2);
    quiet.pops[0].counters.current.deaths = 2;
    quiet.counters.current.deaths = 2;
    let duplicate = place_with_people(&rules, "zeta", 3, elders(9), &elders(9));
    let (delivery, mothers) = due_delivery(&rules);
    let places = vec![
        quiet,
        due_death(&rules, "alpha", 2),
        duplicate,
        delivery,
        accident_with_away_worker(&rules),
        due_death(&rules, "middle", 6),
        fixtures::place(&rules, 0),
    ];
    let (mut named, temperatures) = inputs_for(&places);
    named.insert("child".into(), vec![mothers]);
    let source = EconomyState {
        places,
        next_pop_serial: 7,
        ..EconomyState::default()
    };
    for hour in [5, 12] {
        let inputs = Inputs {
            quality: &BTreeMap::new(),
            named: &named,
            temperature: &temperatures,
            seed: 42,
            when: when(hour),
        };
        assert_eq!(
            crate::place_accidents::quiet(
                &rules,
                &source.places[4],
                &named["work"],
                42,
                when(hour)
            )
            .unwrap(),
            hour == 5
        );
        let (result, settled) = compare(&rules, &source, &inputs);
        result.unwrap();
        assert_eq!(settled.places[0].pops[0].counters.last.deaths, 2);
        assert!(settled.places[0].pops[0].cold_state.cold_day > ExactRatio::ZERO);
        assert_eq!(settled.places[0].pops[0].cells.men.elders, 2);
        assert_eq!(settled.places[2].pops[0].cells.men.elders, 9);
        assert!(settled.contracts.estates.contains_key(&ck_sim::pop_id(2)));
        assert!(settled.contracts.estates.contains_key(&ck_sim::pop_id(6)));
        assert_eq!(settled.places[1].pops[0].dependents, 0);
        assert_eq!(settled.places[5].pops[0].dependents, 0);
        assert_eq!(
            settled.places[3].pops[0].demography.current.births.women
                + settled.places[3].pops[0].demography.current.births.men,
            1
        );
        assert_eq!(
            settled.places[4].pops[0].cells.men.adults,
            if hour == 5 { 2 } else { 1 }
        );
        assert_eq!(
            settled.places[4].trade.jobs[0]
                .hands
                .as_ref()
                .unwrap()
                .count,
            1
        );
    }
}

#[test]
fn ck635_earlier_event_failure_beats_later_preparation_and_rolls_back() {
    let rules = rules();
    let after_event = due_death(&rules, "first", 1);
    let mut bad_event = due_death(&rules, "second", 2);
    bad_event.pops[0].death_plans.cells[9] = None;
    let missing = place_with_people(&rules, "third", 3, elders(2), &elders(2));
    for reverse in [false, true] {
        let mut places = vec![after_event.clone(), bad_event.clone(), missing.clone()];
        if reverse {
            places.reverse();
        }
        let (named, mut temperatures) = inputs_for(&places);
        temperatures.remove("third");
        let source = EconomyState {
            places,
            next_pop_serial: 4,
            ..EconomyState::default()
        };
        let inputs = Inputs {
            quality: &BTreeMap::new(),
            named: &named,
            temperature: &temperatures,
            seed: 42,
            when: when(12),
        };
        let (result, _) = compare(&rules, &source, &inputs);
        assert_eq!(
            result.unwrap_err().entry,
            if reverse {
                "demography.hour"
            } else {
                "deaths.plan"
            }
        );
    }
    let places = vec![after_event, missing];
    let (mut named, temperatures) = inputs_for(&places);
    named.get_mut("third").unwrap().clear();
    let source = EconomyState {
        places,
        next_pop_serial: 4,
        ..EconomyState::default()
    };
    let inputs = Inputs {
        quality: &BTreeMap::new(),
        named: &named,
        temperature: &temperatures,
        seed: 42,
        when: when(12),
    };
    let (result, _) = compare(&rules, &source, &inputs);
    assert!(result.is_err());
}

#[test]
fn ck635_empty_and_singleton_worlds_match_serial() {
    let rules = rules();
    for places in [vec![], vec![due_death(&rules, "only", 1)]] {
        let (named, temperatures) = inputs_for(&places);
        let source = EconomyState {
            places,
            next_pop_serial: 2,
            ..EconomyState::default()
        };
        let inputs = Inputs {
            quality: &BTreeMap::new(),
            named: &named,
            temperature: &temperatures,
            seed: 42,
            when: when(12),
        };
        compare(&rules, &source, &inputs).0.unwrap();
    }
}

/// Independent non-quiet oracle calling the full per-place phases directly (never `quiet_populations`).
fn full_non_quiet_apply(
    rules: &Rules,
    economy: &mut EconomyState,
    inputs: &Inputs<'_>,
) -> Result<(), DataError> {
    let date = inputs.when.date().map_err(|_| fail())?;
    let mut next_places = Vec::with_capacity(economy.places.len());
    let mut contracts = economy.contracts.clone();
    let mut supper = None;
    for place in &economy.places {
        let named = inputs.named.get(&place.id).ok_or_else(fail)?;
        let temperature = *inputs.temperature.get(&place.id).ok_or_else(fail)?;
        let mut next = place.clone();
        prepare_place_counters(&mut next, date);
        crate::place_accidents::hour_in_place(
            rules,
            &mut next,
            named,
            inputs.seed,
            inputs.when,
            Some(&mut contracts),
        )?;
        crate::place_deliveries::hour_in_place(rules, &mut next, named, Some(&mut contracts))?;
        place_death_plan::hour_at_temperature_in_place(
            rules,
            &mut next,
            named,
            temperature,
            Some(&mut contracts),
        )?;
        if let Some(joined) = estate_job_goods(rules, place, &next)? {
            supper
                .get_or_insert_with(|| economy.supper.clone())
                .interval_flow(&place.id, "given-up job goods returned", &joined, true)?;
        }
        next_places.push(next);
    }
    economy.places = next_places;
    economy.contracts = contracts;
    if let Some(supper) = supper {
        economy.supper = supper;
    }
    Ok(())
}

#[test]
fn quiet_path_matches_full_non_quiet_oracle_for_cold_and_ineligible_due() {
    let rules = rules();

    // 1. Nonzero cold on a quiet hour: verify quiet path runs, records cold in death_plans,
    // and matches `full_non_quiet_apply` in state and canonical bytes.
    let quiet_cold_place = place_with_people(&rules, "frost", 10, elders(10), &elders(10));
    let state = fixtures::world(vec![quiet_cold_place]);
    let (named, mut temperature) = inputs_for(&state.places);
    temperature.insert("frost".into(), -100);
    assert!(
        quiet_populations(&rules, &state.places[0], &named["frost"], -100)
            .unwrap()
            .is_some(),
        "nonzero cold below threshold must take the quiet preview path"
    );
    let cold_inputs = Inputs {
        quality: &BTreeMap::new(),
        named: &named,
        temperature: &temperature,
        seed: 42,
        when: when(13),
    };
    let mut expected = state.clone();
    full_non_quiet_apply(&rules, &mut expected, &cold_inputs).unwrap();
    let mut actual = state.clone();
    apply(&rules, &mut actual, &cold_inputs).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(actual.to_bytes().unwrap(), expected.to_bytes().unwrap());
    // Compare against a warm hour (`140` tenths) to prove cold actually changed the saved plan.
    let mut warm_temp = temperature.clone();
    warm_temp.insert("frost".into(), 140);
    let mut warm = state;
    apply(
        &rules,
        &mut warm,
        &Inputs {
            quality: &BTreeMap::new(),
            named: &named,
            temperature: &warm_temp,
            seed: 42,
            when: when(13),
        },
    )
    .unwrap();
    assert_ne!(
        actual.places[0].pops[0].death_plans.cells[8], warm.places[0].pops[0].death_plans.cells[8],
        "nonzero cold must change the saved death plan carry and cold credit"
    );

    // 2. Due carry (`>= 1_000_000`) with zero eligible victims for the due cause: must fall back
    // to `Prepared::Events` and still advance deferred credits identically to the full path.
    let mut due_ineligible = place_with_people(&rules, "no-victim", 11, elders(1), &elders(1));
    let smallpox = rules
        .causes
        .cause
        .iter()
        .position(|c| c.id == "smallpox")
        .unwrap();
    let mut exp_vec = vec![ExactRatio::ZERO; rules.causes.cause.len()];
    exp_vec[smallpox] = ExactRatio::from(30_000_000);
    due_ineligible.pops[0].death_plans.cells[8] = Some(
        deaths::DayPlan::new(
            deaths::Ledger::new(rules.causes.cause.len()),
            exp_vec,
            &rules.causes,
        )
        .unwrap(),
    );
    let state = fixtures::world(vec![due_ineligible]);
    let (named, mut temperature) = inputs_for(&state.places);
    // Warm temperature (`140` tenths) ensures cold adds zero credit, so only ineligible `smallpox`
    // pushes carry `>= 1_000_000` and no death can occur.
    temperature.insert("no-victim".into(), 140);
    assert!(
        quiet_populations(
            &rules,
            &state.places[0],
            &named["no-victim"],
            temperature["no-victim"]
        )
        .unwrap()
        .is_none(),
        "due carry with nobody eligible must fall back to full event path"
    );
    let inputs = Inputs {
        quality: &BTreeMap::new(),
        named: &named,
        temperature: &temperature,
        seed: 42,
        when: when(13),
    };
    let mut expected = state.clone();
    full_non_quiet_apply(&rules, &mut expected, &inputs).unwrap();
    let mut actual = state;
    apply(&rules, &mut actual, &inputs).unwrap();
    assert_eq!(actual.places[0].pops[0].cells.men.elders, 1);
    assert_eq!(actual.places[0].counters.current.deaths, 0);
    assert_eq!(actual, expected);
    assert_eq!(actual.to_bytes().unwrap(), expected.to_bytes().unwrap());
}

#[test]
fn quiet_path_matches_full_non_quiet_oracle_for_malformed_disease_and_condition_pools() {
    let rules = rules();
    // Malformed disease (plague & smallpox) and condition pools on an otherwise-quiet hour
    // after a valid quiet place: must return the exact `deaths.plan` error and roll back cleanly.
    for kind in 0..3 {
        let ok_place = place_with_people(&rules, "ok-quiet", 12, elders(4), &elders(4));
        let mut bad_place = place_with_people(&rules, "bad-pool", 13, elders(4), &elders(4));
        match kind {
            0 => bad_place.pops[0].disease_state.plague[8].susceptible += 1,
            1 => {
                bad_place.pops[0]
                    .disease_state
                    .diseases
                    .get_mut("smallpox")
                    .unwrap()
                    .cells[8]
                    .susceptible += 1;
            }
            _ => {
                let mut members = std::array::from_fn(|cell| {
                    let n = if cell == 8 { 4 } else { 0 };
                    Memberships::new(n, vec![vec![n, 0, 0, 0]]).unwrap()
                });
                members[8] = Memberships::new(5, vec![vec![5, 0, 0, 0]]).unwrap();
                bad_place.pops[0].condition_states = Some(
                    conditions::ConditionStates::new(vec!["pku_mark".into()], members).unwrap(),
                );
            }
        }
        let state = fixtures::world(vec![ok_place, bad_place]);
        let (named, temperature) = inputs_for(&state.places);
        let inputs = Inputs {
            quality: &BTreeMap::new(),
            named: &named,
            temperature: &temperature,
            seed: 42,
            when: when(13),
        };
        let mut expected = state.clone();
        let expected_err = full_non_quiet_apply(&rules, &mut expected, &inputs).unwrap_err();
        assert_eq!(expected_err.entry, "deaths.plan");
        let mut actual = state.clone();
        let actual_err = apply(&rules, &mut actual, &inputs).unwrap_err();
        assert_eq!(actual_err, expected_err);
        assert_eq!(
            actual, state,
            "failed quiet hour must leave EconomyState untouched"
        );
    }
}
