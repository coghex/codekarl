//! Tests for character departure.

use super::*;

#[test]
fn monthly_reconciliation_retains_job_sexes_when_a_job_shrinks() {
    let mut state = employed_place(4, &[4]);
    let place = &mut state.places[0];
    let split = SexCounts { men: 3, women: 1 };
    place.buildings[0].employment[0]
        .sex_jobs
        .insert("peasant_labour".into(), split.clone());
    place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
    release_excess_employment(place).unwrap();
    assert_eq!(
        place.buildings[0].employment[0].sex_jobs["peasant_labour"],
        split
    );
    assert_eq!(
        place.pops[0].employment[0],
        place.buildings[0].employment[0]
    );
    place.pops[0].workers = 3;
    release_excess_employment(place).unwrap();
    let employment = &place.buildings[0].employment[0];
    assert_eq!(
        employment.sex_jobs["peasant_labour"],
        SexCounts { men: 2, women: 1 }
    );
    assert!(employment.sex_totals_valid());
    assert_eq!(&place.pops[0].employment[0], employment);
}

#[test]
fn a_dying_character_removes_the_head_its_age_names() {
    let mut state = provisional_accounting_state(5, 2);
    // A minor takes a dependent while there is one; an adult takes a worker.
    state
        .remove_character_head("owner_reserve", 0, true)
        .unwrap();
    assert_eq!(
        (
            state.places[0].pops[0].workers,
            state.places[0].pops[0].dependents
        ),
        (5, 1)
    );
    state
        .remove_character_head("owner_reserve", 0, false)
        .unwrap();
    assert_eq!(
        (
            state.places[0].pops[0].workers,
            state.places[0].pops[0].dependents
        ),
        (4, 1)
    );
    assert_eq!(state.places[0].pops[0].pending_deaths, 2);
    // A minor in a pop with one worker and no dependents takes the worker; an adult in a pop of dependents takes one.
    let mut one = provisional_accounting_state(1, 0);
    one.remove_character_head("owner_reserve", 0, true).unwrap();
    assert_eq!(
        (
            one.places[0].pops[0].workers,
            one.places[0].pops[0].dependents
        ),
        (0, 0)
    );
    let mut children = provisional_accounting_state(0, 3);
    children
        .remove_character_head("owner_reserve", 0, false)
        .unwrap();
    assert_eq!(
        (
            children.places[0].pops[0].workers,
            children.places[0].pops[0].dependents
        ),
        (0, 2)
    );
    // No head: refused, nothing changed.
    let mut empty = provisional_accounting_state(0, 0);
    assert!(
        empty
            .remove_character_head("owner_reserve", 0, false)
            .is_err()
    );
    assert_eq!(empty, provisional_accounting_state(0, 0));
    assert!(empty.remove_character_head("nowhere", 0, false).is_err());
    assert!(
        empty
            .remove_character_head("owner_reserve", 7, false)
            .is_err()
    );
    assert_eq!(empty, provisional_accounting_state(0, 0));
}

#[test]
fn an_unemployed_worker_is_removed_before_a_job_is_released() {
    // Five workers, three employed: two are unemployed and no position changes.
    let mut state = employed_place(5, &[3]);
    state
        .remove_character_head("owner_reserve", 0, false)
        .unwrap();
    assert_eq!(state.places[0].pops[0].workers, 4);
    assert_eq!(jobs(&state), [3]);
    state
        .remove_character_head("owner_reserve", 0, false)
        .unwrap();
    assert_eq!(jobs(&state), [3]);
    // All three are now employed: the next death releases a position at once.
    state
        .remove_character_head("owner_reserve", 0, false)
        .unwrap();
    assert_eq!(state.places[0].pops[0].workers, 2);
    assert_eq!(jobs(&state), [2]);
    assert_eq!(state.places[0].pops[0].employment[0].workers, 2);
    assert_eq!(state.places[0].pops[0].pending_deaths, 3);
}

#[test]
fn extinction_death_clears_claims_and_undo_restores_them() {
    let mut state = employed_place(1, &[1]);
    state.places[0].buildings[0].wage_arrears.insert(0, 42);
    state.places[0].buildings[0].wage_current.insert(0, 7);
    state.places[0].buildings[0].stock[0] = 4;
    state.places[0].buildings[0]
        .condition
        .repair_reserve
        .entry(building_condition::RepairSource::Building)
        .or_default()
        .insert(
            0,
            building_condition::RepairReserveLot::new(3400, 0, 4).unwrap(),
        );
    let before = state.clone();
    let undo = state
        .remove_character_head("owner_reserve", 0, false)
        .unwrap();
    let pop_id = state.places[0].pops[0].id;
    assert!(state.contracts.estates.contains_key(&pop_id));
    assert!(state.places[0].buildings[0].abandoned);
    assert!(
        !state.places[0].buildings[0]
            .condition
            .repair_reserve
            .contains_key(&building_condition::RepairSource::Building)
    );
    assert!(state.places[0].buildings[0].wage_arrears.is_empty());
    assert!(state.places[0].buildings[0].wage_current.is_empty());
    state.restore_character_head(&undo);
    assert_eq!(state, before);
}

#[test]
fn extinct_pop_after_a_named_death_loses_its_worked_days_and_undo_restores_them() {
    let mut state = employed_place(1, &[1, 0]);
    let place = &mut state.places[0];
    place.buildings[0].wage_arrears.insert(0, 42);
    place.buildings[1].wage_current.insert(0, 7);
    let other = ((0, 1, "peasant_labour".to_owned()), 9_000_000);
    place.trade.worked_days_millionths = BTreeMap::from([
        ((0, 0, "peasant_labour".to_owned()), 12_000_000),
        ((1, 0, "milkers".to_owned()), 3_000_000),
        ((1, 0, "peasant_labour".to_owned()), 1_500_000),
        other.clone(),
    ]);
    let before = state.clone();
    let undo = state
        .remove_character_head("owner_reserve", 0, false)
        .unwrap();
    assert!(state.places[0].buildings[0].wage_arrears.is_empty());
    assert!(state.places[0].buildings[1].wage_current.is_empty());
    assert_eq!(
        state.places[0].trade.worked_days_millionths,
        BTreeMap::from([other])
    );
    state.restore_character_head(&undo);
    assert_eq!(state, before);
}

#[test]
fn character_move_to_owner_writes_off_claim_and_undo_restores_it() {
    let (_, mut state) = daily_accounting_fixture();
    state.begin_provisional_opening();
    state.places[0].buildings[1].wage_arrears.insert(0, 42);
    let before = state.clone();
    let undo = state
        .move_character_head(("daily_fixture", 0), ("daily_fixture", 1), false)
        .unwrap();
    assert!(state.places[0].buildings[1].wage_arrears.is_empty());
    state.restore_character_move(&undo);
    assert_eq!(state, before);
}

#[test]
fn a_removed_head_is_put_back_exactly_and_an_empty_undo_changes_nothing() {
    // Unemployed and employed removals each undo to the exact state.
    for (workers, jobs) in [(5, vec![3]), (3, vec![3]), (2, vec![2])] {
        let mut state = employed_place(workers, &jobs);
        let before = state.clone();
        let undo = state
            .remove_character_head("owner_reserve", 0, false)
            .unwrap();
        assert_ne!(state, before);
        state.restore_character_head(&undo);
        assert_eq!(state, before);
    }
    let mut dependent = provisional_accounting_state(5, 2);
    let before = dependent.clone();
    let undo = dependent
        .remove_character_head("owner_reserve", 0, true)
        .unwrap();
    dependent.restore_character_head(&undo);
    assert_eq!(dependent, before);
    dependent.restore_character_head(&HeadUndo::default());
    assert_eq!(dependent, before);
}

#[test]
fn the_released_position_is_in_the_building_employing_the_most_ties_by_order() {
    let mut state = employed_place(6, &[1, 3, 2]);
    state
        .remove_character_head("owner_reserve", 0, false)
        .unwrap();
    assert_eq!(jobs(&state), [1, 2, 2]);
    // Two buildings now employ 2: the earlier one gives the position.
    state
        .remove_character_head("owner_reserve", 0, false)
        .unwrap();
    assert_eq!(jobs(&state), [1, 1, 2]);
    assert_eq!(
        state.places[0].pops[0]
            .employment
            .iter()
            .map(|e| e.workers)
            .collect::<Vec<_>>(),
        [1, 1, 2]
    );
    // Typed positions are released from the largest employment first.
    let mut employed = employed_place(3, &[2, 1]);
    employed
        .remove_character_head("owner_reserve", 0, false)
        .unwrap();
    assert_eq!(jobs(&employed), [1, 1]);
}
