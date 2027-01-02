//! CK-745: where two households are of one kind, the month hires from the one with the most of its people idle.

use super::*;
use crate::{
    PlaceState,
    fixtures::households::{CAMP, FARM, building, hands, households, rules},
    local_employment::{Idle, most_idle},
    place_hiring::{FillInputs, fill_places},
    population::HireCarry,
    *,
};

fn state_of(place: PlaceState) -> EconomyState {
    EconomyState {
        supper: SupperState::default(),
        contracts: ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![place],
        trade: TradeCounters::default(),
    }
}

/// The month's hiring as the game runs it.
fn month(rules: &Rules, place: PlaceState, named: Vec<Population>) -> PlaceState {
    let named = BTreeMap::from([(place.id.clone(), named)]);
    let mut state = state_of(place);
    let input = FillInputs {
        named: &named,
        nearby: &BTreeMap::new(),
        degree_hours: &BTreeMap::new(),
        placement: None,
    };
    fill_places(rules, &mut state, &input).unwrap();
    state.places.remove(0)
}

fn nobody(place: &PlaceState) -> Vec<Population> {
    vec![Population::default(); place.pops.len()]
}

#[test]
fn ck745_a_month_hires_from_the_household_with_more_idle() {
    // A tie, so the first; then the second; then the first until they tie again.
    for (places, expected) in [(1, [1, 0]), (2, [1, 1]), (10, [9, 1])] {
        let rules = rules(places, 80);
        let mut place = households(&rules, &[("peasant", 90), ("peasant", 10)]);
        building(&rules, &mut place, FARM, &[72, 8]);
        let camp = building(&rules, &mut place, CAMP, &[]);
        let named = nobody(&place);
        let place = month(&rules, place, named);
        assert_eq!(hands(&place, camp), expected);
        let mut carry = HireCarry::default();
        for _ in 0..places {
            assert!(carry.hired(0, Sex::Man));
        }
        assert_eq!(place.buildings[camp].hire_carries[CAMP.1], carry);
    }
    let rules = rules(6, 85);
    let mut place = households(&rules, &[("peasant", 90), ("peasant", 10)]);
    building(&rules, &mut place, FARM, &[85, 0]);
    let camp = building(&rules, &mut place, CAMP, &[]);
    let named = nobody(&place);
    assert_eq!(hands(&month(&rules, place, named), camp), [0, 6]);
}

#[test]
fn ck745_named_people_are_not_counted_among_the_idle_or_the_rest() {
    let rules = rules(1, 11);
    let mut place = households(&rules, &[("peasant", 10), ("peasant", 20)]);
    building(&rules, &mut place, FARM, &[6, 5]);
    let camp = building(&rules, &mut place, CAMP, &[]);
    let mut named = nobody(&place);
    named[1].men.adults = 10;
    // Four of ten are idle in the first, five of ten in the second beside its ten named men.
    assert_eq!(hands(&month(&rules, place, named), camp), [0, 1]);
}

#[test]
fn ck745_the_order_of_kinds_stays() {
    let rules = rules(3, 19);
    let mut place = households(&rules, &[("labourer", 5), ("peasant", 10), ("peasant", 10)]);
    building(&rules, &mut place, FARM, &[0, 10, 9]);
    let camp = building(&rules, &mut place, CAMP, &[]);
    let named = nobody(&place);
    assert_eq!(hands(&month(&rules, place, named), camp), [2, 0, 1]);

    // A keeper's job names no kind: the first household with anybody free sets it.
    let row = |pop, kind, free, adults| Idle {
        pop,
        kind,
        free,
        adults,
    };
    let asked = [
        row(0, "clergy", 0, 9),
        row(1, "peasant", 1, 10),
        row(2, "clergy", 9, 9),
        row(3, "peasant", 2, 10),
        row(4, "peasant", 1, 5),
    ];
    assert_eq!(most_idle(asked.into_iter()), Some(3));
}
