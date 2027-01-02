//! CK-762: a home that holds more fuel than its place's bar sells what is above it to homes that hold less than the bar.

use ck_economy_market::internal::testing::{NoonOutcome, NoonVisit};

use crate::Rules;
use crate::TradeOrders as _;
use crate::common::tick;
use crate::fixtures::expeditions::{at, hours, the_plan};
use crate::fixtures::fuel_homes::{Homes, fuel_rules, held};
use crate::fixtures::{PEASANT, good, herd_rules};
use ck_economy_consumption::fixtures::expeditions::two_places;
use ck_economy_consumption::fixtures::fuel_homes::homes;

/// A merchant with oats who wants ten loads of hardwood and has five.
pub(super) fn merchant(rules: &Rules) -> NoonVisit {
    let mut travel = herd_rules();
    let mut state = two_places(&mut travel);
    state
        .order_trade(
            &travel,
            0,
            PEASANT,
            the_plan(&travel, 6, 5),
            hours(at(10, 5)),
        )
        .unwrap();
    for hour in 5..=11 {
        tick(&travel, &mut state, at(10, hour));
    }
    let trip = state.places[0].trade.expeditions[0].clone();
    let mut visit = NoonVisit::new(rules, &state.places[0], 0, trip).unwrap();
    visit.cargo_mut().fill(0);
    visit.cargo_mut()[good(rules, "oats")] = 1000;
    visit.trip_mut().plan.wanted.fill(0);
    visit.trip_mut().plan.wanted[good(rules, "hardwood")] = 10;
    visit.trip_mut().received[good(rules, "hardwood")] = 5;
    visit
}

#[test]
fn ck762_a_merchant_gets_none_from_under_the_year() {
    let rules = fuel_rules();
    let wood = good(&rules, "hardwood");
    let run = |list: Homes<'_>, poor: Option<usize>, opening| {
        let mut place = homes(&rules, list);
        if let Some(poor) = poor {
            place.pops[poor].stock[good(&rules, "oats")] -= 1_000_000;
        }
        let visitors = vec![merchant(&rules)];
        let done = NoonOutcome::of(&rules, vec![place], vec![vec![false]], visitors, opening);
        let visitor = done.visit(0);
        (
            held(&rules, &done.places()[0], "hardwood"),
            visitor.received()[wood],
        )
    };
    let month = [(10, 130), (2, 0), (1, 0)];
    assert_eq!(run(&month, Some(1), false), (vec![122, 0, 8], 0));
    assert_eq!(run(&month, Some(1), true), (vec![130, 0, 0], 0), "opening");
    // The home under the bar outbids the merchant for the surplus of five and takes eleven more.
    assert_eq!(run(&[(10, 1005), (2, 0)], None, false), (vec![989, 16], 0));
    // Where it cannot pay, the merchant has the surplus.
    let sold = run(&[(10, 1005), (2, 0)], Some(1), false);
    assert_eq!(sold, (vec![1000, 0], 5));
}
