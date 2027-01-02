//! Tests for recruitment.

use super::*;
use crate::fixtures::recruitment::monastery_movement_fixture;

#[test]
fn moved_pantry_hunger_is_not_reformed_as_a_second_stock_unit() {
    let (rules, state) = daily_accounting_fixture();
    let mut destination = state.places[0].pops[0].clone();
    destination.stock[0] = 0;
    destination.consumption.pantry_hunger_centi[0] = 90;
    assert!(receive_pantry_share(&rules, &mut destination, 0, 90).unwrap());
    assert_eq!(
        destination.stock[0], 0,
        "already-opened food cannot be credited again"
    );
    assert_eq!(destination.consumption.pantry_hunger_centi[0], 180);
}

#[test]
fn new_pop_slots_do_not_change_existing_indices() {
    let (_, mut place) = monastery_movement_fixture();
    let before = place.pops.clone();
    let index = ensure_pop(
        &mut place,
        "new-kind",
        "new-culture",
        "new-religion",
        &mut 1,
    )
    .unwrap();
    assert_eq!(index, before.len());
    assert_eq!(&place.pops[..before.len()], &before);
}

#[test]
fn movement_does_not_reuse_a_slot_with_an_unsettled_estate() {
    let (_, mut place) = monastery_movement_fixture();
    place.pops[0].id = 42;
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let kind = place.pops[0].kind.clone();
    let culture = place.pops[0].culture.clone();
    let religion = place.pops[0].religion.clone();
    let mut book = contracts::ContractBook::default();
    book.estates.insert(
        42,
        contracts::EstateHold {
            pop: 42,
            place: place.id.clone(),
            ..contracts::EstateHold::default()
        },
    );
    let old_len = place.pops.len();
    let index =
        ensure_pop_with_estates(&mut place, &kind, &culture, &religion, &mut 100, &book).unwrap();
    assert_eq!(index, old_len);
    assert_eq!(place.pops[0].id, 42);
    assert_ne!(place.pops[index].id, 42);
    place.pops[index].workers = 1;
    let next =
        ensure_pop_with_estates(&mut place, &kind, &culture, &religion, &mut 101, &book).unwrap();
    assert_eq!(next, index);
}
