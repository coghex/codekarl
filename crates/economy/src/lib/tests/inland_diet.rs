//! Tests for inland diet.

use super::*;
use crate::fixtures::inland::inland_place;

#[test]
fn inland_pops_keep_the_profile_share_of_every_other_food() {
    let rules = direct_diet_fixture();
    let oats = good_at(&rules, "oats");
    assert_eq!(
        normalized_diet_shares(&rules, &rules.diet_profiles["peasant"]).unwrap()[oats],
        400
    );
    assert_eq!(
        normalized_diet_shares(&rules, &rules.diet_profiles["clergy"]).unwrap()[oats],
        350
    );
    // 100 peasants at 2,400 kcal for 240 days, 40% oats, rounded up to units.
    assert_eq!(
        food_target_units(&rules, "peasant", 100, oats, 240),
        Ok(568)
    );
}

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

#[test]
fn the_start_up_projection_sees_the_whole_diet_at_a_place_with_no_sea() {
    let rules = direct_diet_fixture();
    let pop = inland_pop(&rules, "peasant", 100, &[]);
    assert_eq!(
        projected_buy_units(&rules, std::slice::from_ref(&pop), "oats"),
        Ok(863)
    );
    assert_eq!(
        projected_buy_units(&rules, std::slice::from_ref(&pop), "white_fish"),
        // CK-518 r27 §4.1 changes fish from 1,320 to 370 kcal/lb.
        Ok(7102)
    );
}
