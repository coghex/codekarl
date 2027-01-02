//! Tests for inland diet.

use ck_economy::fixtures::inland::inland_place;
use ck_economy::fixtures::{direct_diet_fixture, good_at, inland_pop, prepare_test_people};
use ck_economy::{
    EconomyState, OpeningPeasantReservations, SupperState, TradeCounters, Waters, contracts,
};
use ck_economy_world::run_daily_consumption;
use ck_sim::Date;
use std::collections::BTreeMap;

#[test]
fn eating_does_not_depend_on_the_fish_share() {
    let rules = direct_diet_fixture();
    let oats = good_at(&rules, "oats");
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![inland_place(
            &rules,
            vec![inland_pop(&rules, "peasant", 100, &[("oats", 1000)])],
            Vec::new(),
        )],
        trade: TradeCounters::default(),
    };
    prepare_test_people(&mut state.places[0]);
    let mut other_rules = rules.clone();
    let profile = other_rules.diet_profiles.get_mut("peasant").unwrap();
    let fish_share = profile.insert("white_fish".into(), 1).unwrap();
    *profile.get_mut("oats").unwrap() += fish_share - 1;
    let mut other = state.clone();
    let date = Date {
        year: 768,
        month: 1,
        day: 2,
        hour: 12,
    };
    let intake = run_daily_consumption(&rules, &mut state, date).unwrap();
    let other_intake = run_daily_consumption(&other_rules, &mut other, date).unwrap();
    assert!(state.places[0].pops[0].stock[oats] < 1000);
    assert_eq!(
        state.places[0].pops[0].stock[oats],
        other.places[0].pops[0].stock[oats]
    );
    assert_eq!(intake, other_intake);
    assert_eq!(
        state.places[0].pops[0].consumption.food_part_pm,
        other.places[0].pops[0].consumption.food_part_pm
    );
}
