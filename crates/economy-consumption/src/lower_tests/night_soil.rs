//! Tests for night soil: its rule, a day's settlement, full stores and people who move (CK-875).

use crate::dated_alms::{arrive, settle_day};
use crate::{EconomyState, PlaceState, Rules};
use ck_economy::fixtures::night_soil::LOAD;
use ck_economy::fixtures::{good as at, place as fixture_place, shipped, world};
use ck_economy::internal::consumption::ledger_ops::night_soil::{Loads, shares};
use ck_sim::Canonical;

/// Settles a day on which the first home ate this much and nobody else ate.
fn eat(rules: &Rules, place: &mut PlaceState, kcal: u64) -> Loads {
    for pop in &mut place.pops {
        pop.consumption.last_food_eaten = 0;
    }
    place.pops[0].consumption.last_food_eaten = kcal;
    settle_day(rules, place).unwrap().unwrap().1
}

#[test]
fn a_home_without_a_building_makes_a_load_of_two_days_meals_across_a_save() {
    let rules = shipped();
    let soil = at(&rules, "night_soil");
    let mut state = world(vec![fixture_place(&rules, 1)]);
    assert!(state.places[0].buildings.is_empty());
    assert_eq!(eat(&rules, &mut state.places[0], 600_000), Loads::default());
    let mut state = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    let place = &mut state.places[0];
    assert_eq!(place.pops[0].consumption.night_soil_kcal, 600_000);
    let loads = eat(&rules, place, 550_000);
    assert_eq!(loads, Loads { made: 1, lost: 0 });
    assert_eq!(place.pops[0].consumption.night_soil_kcal, 150_000);
    assert_eq!(place.pops[0].stock[soil], 1);
    assert_eq!(place.counters.current.produced[soil], 1);
    // The load is new: it has no age, and a save makes no second one.
    let key = u32::try_from(soil).unwrap();
    assert_eq!(place.pops[0].consumption.stock_spoilage.get(key), 0);
    let again = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(again.places[0].pops, state.places[0].pops);
    ck_economy::validate_food_state(&rules, &again).unwrap();

    state.places[0].pops[0].consumption.night_soil_kcal = LOAD;
    assert!(ck_economy::validate_food_state(&rules, &state).is_err());
    let mut without = rules.clone();
    without.meal_output = None;
    let place = &mut state.places[0];
    place.pops[0].consumption.night_soil_kcal = 0;
    assert_eq!(settle_day(&without, place).unwrap(), None);
}

#[test]
fn only_the_loads_that_a_full_home_refuses_go_on_and_the_rest_is_lost_once() {
    let rules = shipped();
    let soil = at(&rules, "night_soil");
    // A thousand people keep four thousand loads. The labourers take what is given away.
    for (theirs, lost) in [(3_999, 1), (4_000, 2)] {
        let mut place = fixture_place(&rules, 3);
        for (pop, units) in place.pops.iter_mut().zip([4_000, 0, theirs]) {
            pop.stock[soil] = units;
        }
        let wool = at(&rules, "wool");
        place.pops[0].stock[wool] = 7;
        // The clergy are not hungry, and so take no alms.
        place.pops[1].stock[at(&rules, "oats")] = 1_000_000;
        let loads = eat(&rules, &mut place, 2 * LOAD + 5);
        assert_eq!(loads, Loads { made: 2, lost });
        let held: Vec<_> = place.pops.iter().map(|pop| pop.stock[soil]).collect();
        assert_eq!(held, [4_000, 0, 4_000]);
        assert_eq!(place.pops[0].stock[wool], 7);
        assert_eq!(place.pops[0].consumption.night_soil_kcal, 5);
        let counters = &place.counters.current;
        assert_eq!((counters.produced[soil], counters.lost[soil]), (2, lost));
        assert_eq!(counters.losses, lost);
        assert_eq!(place.pops[0].counters.current.losses, lost);
    }
}

#[test]
fn a_remainder_is_shared_by_heads_and_joins_another() {
    let (here, there) = ((0, 0), (1, 2));
    let shared = shares(150_000, vec![(there, 2), (here, 1)]).unwrap();
    assert_eq!(shared, [(here, 50_000), (there, 100_000)]);
    // One calorie too many goes to the first of equal parts, by place and pop.
    let shared = shares(3, vec![(there, 1), (here, 1)]).unwrap();
    assert_eq!(shared, [(here, 2), (there, 1)]);
    // Nobody stays: all of it goes.
    let shared = shares(9, vec![(there, 4), (here, 0)]).unwrap();
    assert_eq!(shared, [(here, 0), (there, 9)]);

    let rules = shipped();
    let soil = at(&rules, "night_soil");
    let mut place = fixture_place(&rules, 1);
    place.pops[0].consumption.night_soil_kcal = 980_000;
    let [made, lost] = arrive(&rules, &mut place, 0, 50_000).unwrap();
    assert_eq!((made[soil], lost[soil]), (1, 0));
    assert_eq!(place.pops[0].stock[soil], 1);
    assert_eq!(place.pops[0].consumption.night_soil_kcal, 30_000);
    assert_eq!(place.counters.current.produced[soil], 1);
}
