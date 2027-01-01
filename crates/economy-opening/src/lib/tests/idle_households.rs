//! CK-745: where two households are of one kind, the next local is of the one with the most of its people idle.

use super::*;
use place_hiring::{FillInputs, Idle, fill_places, most_idle};
use population::{HireCarry, Population, Sex};

fn state_of(place: PlaceState) -> EconomyState {
    EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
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

const CAMP: (&str, &str) = ("lumber_camp", "fellers");
const FARM: (&str, &str) = ("farm", "peasant_labour");

/// The shipped rules, with no limit for the month, nobody leaving work, and `camp` and `farm` places on the first level of each for
/// either sex.
fn rules(camp: u16, farm: u16) -> Rules {
    let mut rules = shipped();
    hire_kinds(&mut rules, CAMP.0, &["peasant", "labourer"]);
    rules.hire_pm = 1000;
    rules.leave_pm = 0;
    for ((kind, job), places) in [(CAMP, camp), (FARM, farm)] {
        let building = rules.buildings.iter_mut().find(|b| b.id == kind).unwrap();
        let job = building.methods[0].jobs.iter_mut().find(|j| j.id == job);
        let job = job.unwrap();
        (job.places, job.sex_target, job.sex_max) = (places, None, None);
    }
    rules
}

/// Households of grown men, by kind.
fn households(rules: &Rules, all: &[(&str, u64)]) -> PlaceState {
    let mut place = place(rules, all.len());
    for (index, (pop, &(kind, men))) in place.pops.iter_mut().zip(all).enumerate() {
        pop.id = ck_sim::pop_id(index as u64 + 1);
        pop.kind = kind.into();
        pop.cells = Population::default();
        pop.cells.men.adults = men;
        (pop.workers, pop.dependents) = (men, 0);
    }
    place
}

/// One level of a building where each household has so many hands.
fn building(rules: &Rules, place: &mut PlaceState, what: (&str, &str), hands: &[u64]) -> usize {
    let index = add_building(rules, place, what.0, 1);
    let building = &mut place.buildings[index];
    building.method_levels[0] = 1;
    sync_levels(rules, building);
    building.wage_offers.insert(what.1.into(), 100_000);
    for (pop, &hands) in hands.iter().enumerate() {
        if hands > 0 {
            assert!(place.buildings[index].employment[pop].add_sex_job(what.1, Sex::Man, hands));
            place.pops[pop].employment[index] = place.buildings[index].employment[pop].clone();
        }
    }
    index
}

/// The hands of each household, which both records must give alike.
fn hands(place: &PlaceState, building: usize) -> Vec<u64> {
    let of = |pop: usize| &place.buildings[building].employment[pop];
    (0..place.pops.len())
        .map(|pop| {
            assert_eq!(&place.pops[pop].employment[building], of(pop));
            of(pop).workers
        })
        .collect()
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
fn ck745_the_start_fills_each_building_from_both_households() {
    let rules = rules(20, 80);
    for camp_first in [true, false] {
        let mut place = households(&rules, &[("peasant", 90), ("peasant", 10)]);
        let order = if camp_first {
            [CAMP, FARM]
        } else {
            [FARM, CAMP]
        };
        let built = order.map(|what| building(&rules, &mut place, what, &[]));
        fill_starting_employment(&rules, &mut place.pops, &mut place.buildings);
        let filled = built.map(|index| hands(&place, index));
        let expected = [vec![18, 2], vec![72, 8]];
        let [first, second] = &expected;
        let expected = if camp_first {
            [first.clone(), second.clone()]
        } else {
            [second.clone(), first.clone()]
        };
        assert_eq!(filled, expected);
    }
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

#[test]
fn ck745_hiring_gives_no_share_of_a_camp() {
    let rules = rules(20, 80);
    for (camp_hands, farm_hands, farm_shares) in [
        ([20, 0], [61, 9], [871, 129]),
        ([18, 2], [72, 8], [900, 100]),
        ([10, 10], [72, 8], [900, 100]),
    ] {
        let mut place = households(&rules, &[("peasant", 135), ("peasant", 15)]);
        let camp = building(&rules, &mut place, CAMP, &camp_hands);
        place.buildings[camp].owner_type = Some("peasant".into());
        let farm = building(&rules, &mut place, FARM, &farm_hands);
        assert_eq!(resolve_owner_shares(&mut place, camp).unwrap(), [900, 100]);
        assert_eq!(resolve_owner_shares(&mut place, farm).unwrap(), farm_shares);
    }
}
