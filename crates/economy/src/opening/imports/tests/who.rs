//! A. Who may send.

use super::common::{Table, good, handoff, ok, place, rules, state};
use crate::opening_replay::StageAHandoff;
use crate::{EconomyState, Rules};

/// A pop of 10 people with `held` of its 60 sea salt, and makers beside it at no distance.
fn salt_world(held: u64, makers: &[(&str, u64, u64)]) -> (Rules, EconomyState, StageAHandoff) {
    let rules = rules();
    let mut home = place(&rules, "home", 6, 4);
    home.pops[0].stock[good(&rules, "sea_salt")] = held;
    let mut places = vec![home];
    places.extend(makers.iter().map(|(id, _, _)| place(&rules, id, 6, 4)));
    let state = state(places);
    let made: Vec<_> = makers
        .iter()
        .map(|(id, gross, surplus)| (*id, "sea_salt", *gross, *surplus))
        .collect();
    let handoff = handoff(&rules, &state, &made);
    (rules, state, handoff)
}

fn salt(rules: &Rules, state: &EconomyState, place: usize) -> u64 {
    state.places[place].pops[0].stock[good(rules, "sea_salt")]
}

#[test]
fn a_place_that_made_none_sends_none_whatever_its_surplus() {
    let (rules, mut state, handoff) = salt_world(55, &[("maker", 0, 100)]);
    let report = ok(
        &rules,
        &mut state,
        &handoff,
        &mut Table::new(&[("home", "maker", 0)]),
    );
    assert_eq!(salt(&rules, &state, 0), 55);
    assert_eq!(report.dispatched[good(&rules, "sea_salt")], 0);
}

#[test]
fn a_place_with_a_budget_of_zero_sends_none() {
    let (rules, mut state, handoff) = salt_world(55, &[("maker", 10, 0)]);
    let report = ok(
        &rules,
        &mut state,
        &handoff,
        &mut Table::new(&[("home", "maker", 0)]),
    );
    assert_eq!(salt(&rules, &state, 0), 55);
    assert_eq!(report.dispatched[good(&rules, "sea_salt")], 0);
}

#[test]
fn a_budget_of_four_against_a_need_of_ten_sends_four_and_leaves_the_makers_stock() {
    let (rules, mut state, handoff) = salt_world(50, &[("maker", 10, 4)]);
    let salt_good = good(&rules, "sea_salt");
    state.places[1].pops[0].stock[salt_good] = 20;
    let report = ok(
        &rules,
        &mut state,
        &handoff,
        &mut Table::new(&[("home", "maker", 0)]),
    );
    assert_eq!(salt(&rules, &state, 0), 54);
    assert_eq!(report.goods[salt_good], (4, 1));
    assert_eq!(report.budget_left[1][salt_good], 0);
    assert_eq!(
        salt(&rules, &state, 1),
        20,
        "a send never touches the sender's stock"
    );
}

/// Two makers, each with its own distance, surplus and place id; the pop needs 10.
fn two_makers(first: (&str, u64, u64), second: (&str, u64, u64), hours: [u64; 2]) -> [u64; 2] {
    let (rules, mut state, handoff) = salt_world(50, &[first, second]);
    let table = &mut Table::new(&[("home", first.0, hours[0]), ("home", second.0, hours[1])]);
    let report = ok(&rules, &mut state, &handoff, table);
    let salt_good = good(&rules, "sea_salt");
    assert_eq!(salt(&rules, &state, 0), 60);
    [
        first.2 - report.budget_left[1][salt_good],
        second.2 - report.budget_left[2][salt_good],
    ]
}

#[test]
fn the_maker_whose_shipment_lands_more_wins_over_a_tiny_one_however_near() {
    assert_eq!(two_makers(("near", 9, 3), ("far", 9, 10), [0, 5]), [0, 10]);
}

#[test]
fn at_equal_landed_units_the_shorter_journey_wins() {
    assert_eq!(
        two_makers(("slow", 9, 10), ("quick", 9, 10), [5, 2]),
        [0, 10]
    );
}

#[test]
fn at_equal_journeys_the_larger_remaining_budget_wins() {
    assert_eq!(
        two_makers(("small", 9, 12), ("large", 9, 40), [3, 3]),
        [0, 10]
    );
}

#[test]
fn at_equal_everything_the_lower_place_id_wins() {
    assert_eq!(
        two_makers(("b_maker", 9, 12), ("a_maker", 9, 12), [3, 3]),
        [0, 10]
    );
}
