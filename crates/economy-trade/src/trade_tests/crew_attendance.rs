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

fn assert_build_noon_feeds_both(
    rules: &Rules,
    state: &EconomyState,
    during_build: &food_energy::HouseholdBurn,
) {
    // At noon both the resident and the held build hand eat from the same household.
    let mut noon = state.places[0].clone();
    let oats = good(rules, "oats");
    noon.pops[PEASANT].stock[oats] = 1;
    let owners = (0..noon.buildings.len())
        .map(|index| resolve_owner_shares(&mut noon, index).unwrap())
        .collect::<Vec<_>>();
    let burn = during_build.total;
    let held = food_energy::held_kcal(rules, &noon, PEASANT, &owners).unwrap();
    let expected = (u128::from(burn) * 365).saturating_sub(held);
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        butchered: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; rules.herd_species.len()],
        ..DailyConsumptionLedger::default()
    };
    let mut allowances = vec![vec![0; rules.goods.len()]; noon.pops.len()];
    let meal = food_energy::feed_noon(
        rules,
        &mut noon,
        PEASANT,
        &owners,
        &mut allowances,
        &food_energy::FoodAhead::year(expected),
        530_000,
        1,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(meal.burn, burn);
    assert!(
        meal.realised + 1 >= burn,
        "burn {burn}, requested {}, eaten {}",
        meal.requested,
        meal.realised
    );
    assert!(noon.pops[PEASANT].consumption.food_part_pm >= 999);
}

#[test]
fn a_worker_away_keeps_the_job_when_home_workers_quit_for_low_pay() {
    let mut rules = herd_rules();
    rules
        .pop_types
        .iter_mut()
        .find(|pop| pop.id == "peasant")
        .unwrap()
        .min_wage_pm = 1000;
    let mut place = place(&rules, 3);
    only_workers(&mut place, PEASANT, 2);
    place.pops[PEASANT].dependents = 0;
    place.pops[PEASANT].cells = population::Population::default();
    place.pops[PEASANT].cells.men.adults = 2;
    let farm = farm_workers(&rules, &mut place, PEASANT, 2);
    place.buildings[farm].levels = 1;
    place.buildings[farm].method_levels[0] = 1;
    place.buildings[farm].employment[PEASANT]
        .sex_jobs
        .insert("peasant_labour".into(), SexCounts { men: 2, women: 0 });
    place.pops[PEASANT].employment[farm] = place.buildings[farm].employment[PEASANT].clone();
    place.pops[PEASANT].stock[wood(&rules)] = 4;
    place.pops[PEASANT].consumption.necessities_pm = 1000;
    let male = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let mut track = disease::DiseaseTrack {
        introduction_ppm: 0,
        cells: std::array::from_fn(|_| disease::DiseaseCell::default()),
    };
    track.cells[male] = disease::DiseaseCell::new(2, 0, 0);
    place.pops[PEASANT]
        .disease_state
        .diseases
        .insert("smallpox".into(), track);
    place.pops[PEASANT].disease_state.plague[male] = disease::PlagueCell::new(2, 0, 0, 0);
    let before_build = food_energy::household_burn(&rules, &place, PEASANT).unwrap();
    let mut state = state_of(place);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(5, 6)))
        .unwrap();
    run_trade_hour(&rules, &mut state, at(5, 6)).unwrap();
    let during_build = food_energy::household_burn(&rules, &state.places[0], PEASANT).unwrap();
    assert_eq!(during_build, before_build);
    assert_build_noon_feeds_both(&rules, &state, &during_build);
    state.places[0].buildings[farm].method_levels[0] = 0;
    let paused = food_energy::household_burn(&rules, &state.places[0], PEASANT).unwrap();
    let male = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    assert!(paused.cells[male].burn < during_build.cells[male].burn);
    state.places[0].buildings[farm].method_levels[0] = 1;
    assert_eq!(
        food_energy::household_burn(&rules, &state.places[0], PEASANT).unwrap(),
        during_build
    );
    assert_eq!(
        state.places[0].trade.jobs[0].hands.as_ref().unwrap().rows[0].building,
        Some(u32::try_from(farm).unwrap())
    );
    assert_eq!(
        select_provisional_release(&rules, &state.places[0], PEASANT, population::Sex::Man)
            .unwrap(),
        Some((farm, "peasant_labour".into(), population::Sex::Man))
    );
    state.places[0].buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 0);
    // Another household has inherited the farm: an owner's workers would stay (CK-700).
    state.places[0].buildings[farm].heir = Some(u32::try_from(CLERGY).unwrap());
    fill_monthly_hiring(&rules, &mut state.places[0]).unwrap();
    let employment = &state.places[0].buildings[farm].employment[PEASANT];
    assert_eq!(employment.workers, 1);
    assert_eq!(
        employment.sex_jobs["peasant_labour"],
        SexCounts { men: 1, women: 0 }
    );
    assert_eq!(state.places[0].pops[PEASANT].employment[farm], *employment);
    assert!(
        select_provisional_release(&rules, &state.places[0], PEASANT, population::Sex::Man)
            .unwrap()
            .is_none()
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
