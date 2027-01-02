//! Tests for character moves.

use super::*;
use crate::fixtures::character_moves::marriage_state;

fn heads_of(state: &EconomyState, place: usize) -> (u64, u64) {
    (
        state.places[place].pops[0].workers,
        state.places[place].pops[0].dependents,
    )
}

#[test]
fn a_married_head_moves_by_the_cohort_rule_without_counting_a_death() {
    // An adult takes a worker, a minor a dependent: each arrives in the same cohort.
    let mut state = marriage_state(5, 2, &[], 3);
    state
        .move_character_head(("from", 0), ("to", 0), false)
        .unwrap();
    assert_eq!((heads_of(&state, 0), heads_of(&state, 1)), ((4, 2), (4, 1)));
    state
        .move_character_head(("from", 0), ("to", 0), true)
        .unwrap();
    assert_eq!((heads_of(&state, 0), heads_of(&state, 1)), ((4, 1), (4, 2)));
    for place in 0..2 {
        let pop = &state.places[place].pops[0];
        assert_eq!((pop.pending_deaths, pop.pending_births), (0, 0));
    }
    // A minor in a pop with one worker and no dependents takes the worker; an adult in a pop of dependents takes one.
    let mut lone = marriage_state(1, 0, &[], 3);
    lone.move_character_head(("from", 0), ("to", 0), true)
        .unwrap();
    assert_eq!((heads_of(&lone, 0), heads_of(&lone, 1)), ((0, 0), (4, 1)));
    let mut children = marriage_state(0, 3, &[], 3);
    children
        .move_character_head(("from", 0), ("to", 0), false)
        .unwrap();
    assert_eq!(
        (heads_of(&children, 0), heads_of(&children, 1)),
        ((0, 2), (3, 2))
    );
}

#[test]
fn a_moved_worker_arrives_unemployed_and_an_employed_only_source_releases_one_position() {
    // Five workers, three employed: an unemployed one goes, no position changes, and the destination's employment is untouched.
    let mut state = marriage_state(5, 0, &[3], 3);
    let before = state.places[1].pops[0].employment.clone();
    state
        .move_character_head(("from", 0), ("to", 0), false)
        .unwrap();
    assert_eq!(jobs(&state), [3]);
    assert_eq!(state.places[1].pops[0].employment, before);
    assert_eq!(heads_of(&state, 1).0, 4);
    // Three workers, all employed: the next move releases one position in the source and the arrival is unemployed.
    let mut employed = marriage_state(3, 0, &[3], 3);
    employed
        .move_character_head(("from", 0), ("to", 0), false)
        .unwrap();
    assert_eq!(jobs(&employed), [2]);
    assert_eq!(employed.places[0].pops[0].employment[0].workers, 2);
    assert_eq!(heads_of(&employed, 0).0, 2);
    assert_eq!(heads_of(&employed, 1).0, 4);
    assert!(employed.places[1].pops[0].employment.is_empty());
}

#[test]
fn the_destination_genetics_blend_with_one_head_of_the_sources() {
    let mut state = marriage_state(5, 2, &[], 3);
    let source = state.places[0].pops[0].genetics.clone();
    let mut expected = state.places[1].pops[0].genetics.clone();
    // The destination had 3 workers and 1 dependent.
    expected.blend(4, &source, 1).unwrap();
    assert_ne!(expected, state.places[1].pops[0].genetics);
    state
        .move_character_head(("from", 0), ("to", 0), false)
        .unwrap();
    assert_eq!(state.places[1].pops[0].genetics, expected);
    // The source's own state does not change, and no stock moves.
    assert_eq!(state.places[0].pops[0].genetics, source);
    assert_eq!(state.places[0].pops[0].stock, vec![0]);
    assert_eq!(state.places[1].pops[0].stock, vec![0]);
}

#[test]
fn ck519_named_move_blends_sick_share_and_undo_restores_it() {
    let mut state = marriage_state(5, 2, &[], 3);
    state.places[0].pops[0].consumption.sick_share_millionths = 750_001;
    state.places[1].pops[0].consumption.sick_share_millionths = 250_000;
    let undo = state
        .move_character_head(("from", 0), ("to", 0), false)
        .unwrap();
    assert_eq!(
        state.places[1].pops[0].consumption.sick_share_millionths,
        350_000
    );
    assert_eq!(
        state.places[0].pops[0].consumption.sick_share_millionths,
        750_001
    );
    state.restore_character_move(&undo);
    assert_eq!(
        state.places[1].pops[0].consumption.sick_share_millionths,
        250_000
    );
}

#[test]
fn last_character_move_merges_contracts_and_undo_restores_them() {
    let mut state = marriage_state(1, 0, &[], 3);
    state.places[0].pops[0].id = 20;
    state.places[1].pops[0].id = 30;
    let mut other = state.places[1].pops[0].clone();
    other.id = 40;
    state.places[1].pops.push(other);
    state
        .contracts
        .credit
        .insert(20, contracts::Credit::new(400).unwrap());
    state
        .contracts
        .credit
        .insert(30, contracts::Credit::new(700).unwrap());
    let record = |parties| contracts::Contract {
        kind: "fixture".into(),
        parties,
        start: 0,
        number: 0,
        schedule: contracts::Schedule::new(
            Date {
                year: 768,
                month: 3,
                day: 1,
                hour: 12,
            },
            contracts::Period::Monthly,
            Some(2),
        )
        .unwrap(),
        directions: Vec::new(),
    };
    state.contracts.insert(record([20, 30])).unwrap();
    state.contracts.insert(record([20, 40])).unwrap();
    let before = state.clone();
    let undo = state
        .move_character_head(("from", 0), ("to", 0), false)
        .unwrap();
    assert!(!state.contracts.credit.contains_key(&20));
    assert_eq!(state.contracts.credit[&30].value(), 640);
    assert!(!state.contracts.records.contains_key(&1));
    assert_eq!(state.contracts.records[&2].parties, [30, 40]);
    assert!(state.contracts.estates.is_empty());
    state.restore_character_move(&undo);
    assert_eq!(state, before);
}

#[test]
fn character_move_into_empty_slot_replaces_old_credit_and_can_undo() {
    let mut state = marriage_state(2, 0, &[], 0);
    state.places[1].pops[0].dependents = 0;
    state.places[0].pops[0].id = 20;
    state.places[1].pops[0].id = 30;
    state
        .contracts
        .credit
        .insert(20, contracts::Credit::new(400).unwrap());
    state
        .contracts
        .credit
        .insert(30, contracts::Credit::new(900).unwrap());
    let before = state.clone();
    let undo = state
        .move_character_head(("from", 0), ("to", 0), false)
        .unwrap();
    assert_eq!(state.contracts.credit[&30].value(), 400);
    assert_eq!(state.contracts.credit[&20].value(), 400);
    state.restore_character_move(&undo);
    assert_eq!(state, before);
}

#[test]
fn named_move_into_held_empty_slot_is_refused_without_mutation() {
    let mut state = marriage_state(2, 0, &[], 0);
    state.places[0].pops[0].id = 20;
    state.places[1].pops[0].id = 30;
    state.places[1].pops[0].dependents = 0;
    state.contracts.estates.insert(
        30,
        contracts::EstateHold {
            pop: 30,
            place: "to".into(),
            ..contracts::EstateHold::default()
        },
    );
    let before = state.clone();
    let error = state
        .move_character_head(("from", 0), ("to", 0), false)
        .unwrap_err();
    assert!(error.problem.contains("destination estate is unsettled"));
    assert_eq!(state, before);
}

#[test]
fn a_moved_head_is_put_back_exactly_and_a_refused_move_changes_nothing() {
    for (workers, dependents, jobs, minor) in [
        (5, 2, vec![3], false),
        (3, 0, vec![3], false),
        (2, 0, vec![2], false),
        (5, 2, vec![], true),
        (1, 0, vec![], true),
        // The last of the home takes with it all that the building owes, and the worth drawn of it (CK-796).
        (1, 0, vec![1], false),
    ] {
        let mut state = marriage_state(workers, dependents, &jobs, 3);
        for building in &mut state.places[0].buildings {
            building.wage_current.insert(0, 20);
            building.workers_part.drawn.insert(0, 10);
            building.workers_part.month_days = 30;
        }
        let before = state.clone();
        let undo = state
            .move_character_head(("from", 0), ("to", 0), minor)
            .unwrap();
        assert_ne!(state, before);
        for building in &state.places[0].buildings {
            let left = building.wage_current.is_empty();
            assert_eq!(left, workers + dependents == 1);
            assert_eq!(building.workers_part.drawn.is_empty(), left);
        }
        state.restore_character_move(&undo);
        assert_eq!(state, before, "{workers} {dependents} {jobs:?} {minor}");
    }
    let mut state = marriage_state(5, 2, &[], 3);
    let before = state.clone();
    state.restore_character_move(&MoveUndo::default());
    assert_eq!(state, before);
    // Refused: one pop on both sides, a missing place or slot, a source with no head. Nothing changes.
    for (from, to) in [
        (("from", 0), ("from", 0)),
        (("nowhere", 0), ("to", 0)),
        (("from", 0), ("nowhere", 0)),
        (("from", 7), ("to", 0)),
        (("from", 0), ("to", 7)),
    ] {
        assert!(state.move_character_head(from, to, false).is_err());
        assert_eq!(state, before);
    }
    let mut empty = marriage_state(0, 0, &[], 3);
    let before = empty.clone();
    assert!(
        empty
            .move_character_head(("from", 0), ("to", 0), false)
            .is_err()
    );
    assert_eq!(empty, before);
    // A destination whose head count would overflow refuses the move.
    let mut full = marriage_state(5, 2, &[], 3);
    full.places[1].pops[0].workers = u64::MAX;
    let before = full.clone();
    assert!(
        full.move_character_head(("from", 0), ("to", 0), false)
            .is_err()
    );
    assert_eq!(full, before);
    // The total is the limit, not each cohort: a destination whose workers and dependents together already fill a u64 refuses
    // an arrival in either cohort, and a destination one short of that takes it.
    for minor in [false, true] {
        let mut split = marriage_state(5, 2, &[], 3);
        split.places[1].pops[0].workers = u64::MAX - 1;
        split.places[1].pops[0].dependents = 1;
        let before = split.clone();
        assert!(
            split
                .move_character_head(("from", 0), ("to", 0), minor)
                .is_err()
        );
        assert_eq!(split, before);
        split.places[1].pops[0].workers = u64::MAX - 2;
        split
            .move_character_head(("from", 0), ("to", 0), minor)
            .unwrap();
        let arrived = &split.places[1].pops[0];
        assert_eq!(arrived.workers + arrived.dependents, u64::MAX);
    }
}

#[test]
fn character_births_add_dependents_and_count_pending_or_change_nothing() {
    let mut state = provisional_accounting_state(5, 2);
    state.add_character_births("owner_reserve", 0, 3).unwrap();
    let pop = &state.places[0].pops[0];
    assert_eq!((pop.workers, pop.dependents, pop.pending_births), (5, 5, 3));
    state.places[0].pops[0].pending_births = u64::MAX;
    let before = state.clone();
    assert!(state.add_character_births("owner_reserve", 0, 1).is_err());
    assert_eq!(state, before);
    assert!(state.add_character_births("nowhere", 0, 1).is_err());
    assert!(state.add_character_births("owner_reserve", 3, 1).is_err());
}
