//! Held and rehired crews, noon meals, and days away from home.

use super::*;

#[test]
fn a_build_hand_carries_and_restores_its_disease_membership() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    only_workers(&mut place, PEASANT, 1);
    place.pops[PEASANT].stock[wood(&rules)] = 4;
    let male = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let mut track = disease::DiseaseTrack {
        introduction_ppm: 900_000,
        cells: std::array::from_fn(|_| disease::DiseaseCell::default()),
    };
    track.cells[male] = disease::DiseaseCell::new(0, 1, 0);
    place.pops[PEASANT]
        .disease_state
        .diseases
        .insert("smallpox".into(), track);
    place.pops[PEASANT].disease_state.plague[male] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut cells =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0]]).unwrap());
    cells[male] = population::Memberships::new(1, vec![vec![0, 1]]).unwrap();
    place.pops[PEASANT].condition_states =
        Some(conditions::ConditionStates::new(vec!["cancer".into()], cells).unwrap());
    let mut state = state_of(place);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(5, 6)))
        .unwrap();
    run_trade_hour(&rules, &mut state, at(5, 6)).unwrap();
    let hands = state.places[0].trade.jobs[0].hands.as_ref().unwrap();
    assert_eq!(hands.rows.len(), 1);
    assert_eq!(hands.rows[0].disease["smallpox"], [0, 1, 0]);
    assert_eq!(hands.rows[0].conditions["cancer"], [0, 1]);
    let place = &state.places[0];
    let home = place
        .trade
        .anonymous_at_home(
            PEASANT,
            &place.pops[PEASANT].cells,
            &population::Population::default(),
        )
        .unwrap();
    assert_eq!(home.men.adults + 1, place.pops[PEASANT].cells.men.adults);
    assert_eq!(
        state.places[0].pops[PEASANT].disease_state.diseases["smallpox"].cells[male].infected,
        0
    );
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    run_trade_hour(&rules, &mut loaded, at(5, 10)).unwrap();
    let place = &loaded.places[0];
    let home = place
        .trade
        .anonymous_at_home(
            PEASANT,
            &place.pops[PEASANT].cells,
            &population::Population::default(),
        )
        .unwrap();
    assert_eq!(home, place.pops[PEASANT].cells);
    assert_eq!(
        loaded.places[0].pops[PEASANT].disease_state.diseases["smallpox"].cells[male].infected,
        1
    );
    assert_eq!(
        loaded.places[0].pops[PEASANT]
            .condition_states
            .as_ref()
            .unwrap()
            .cell(male)
            .unwrap()
            .states()
            .next()
            .unwrap(),
        [0, 1]
    );
}

#[test]
fn a_hand_is_held_for_a_build_and_another_job_waits_for_it() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    only_workers(&mut place, PEASANT, 1);
    place.pops[PEASANT].stock[wood(&rules)] = 4;
    let mut state = state_of(place);
    let now = hours(at(5, 6));
    for _ in 0..2 {
        state
            .order_build(&rules, 0, PEASANT, "hand_cart", now)
            .unwrap();
    }
    run_trade_hour(&rules, &mut state, at(5, 6)).unwrap();
    let jobs = &state.places[0].trade.jobs;
    assert!(jobs[0].hands.is_some(), "the older job starts");
    assert!(jobs[1].hands.is_none(), "the one hand at home is held");
    run_trade_hour(&rules, &mut state, at(5, 9)).unwrap();
    assert!(state.places[0].trade.jobs[1].hands.is_none());
    // The hour the first is done its hand is free and the second starts: completion comes before starts in the hour.
    run_trade_hour(&rules, &mut state, at(5, 10)).unwrap();
    assert_eq!(state.places[0].trade.vehicles.len(), 1);
    let second = state.places[0].trade.jobs[0].hands.clone().unwrap();
    assert_eq!(second.started, hours(at(5, 10)));
}
