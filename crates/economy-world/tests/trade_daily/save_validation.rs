use super::*;

#[test]
fn a_game_saved_in_the_middle_of_a_build_loads_and_goes_on_as_the_unbroken_game_would() {
    let (rules, mut state) = competing_hands(14);
    run_trade_hour(&rules, &mut state, at(14, 8)).unwrap();
    save_fixture_prices(&mut state);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    let mut loaded = EconomyState::decode(&mut reader).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded, state, "what a save holds is the state");
    // Both games go through the noon of the 14th (its daily step, then its hourly phase), every later noon of the month and the payday
    // of the 1st of April.
    let april = Date {
        month: 4,
        day: 1,
        ..at(14, 12)
    };
    let noons = (14..=31).map(|day| at(day, 12)).chain([april]);
    let mut apart = [0; 2];
    for date in noons {
        for (game, apart) in [&mut state, &mut loaded].into_iter().zip(&mut apart) {
            let ledger = run_daily_economy(&rules, game, date).unwrap();
            *apart += ledger.daily_consumption.unwrap().taken_apart[wood(&rules)];
        }
    }
    assert_eq!(loaded, state);
    assert_eq!(
        state.trade.vehicles, 3,
        "each of the three builds went through, one after another, on the one hand"
    );
    // The cold homes have no fuel, so each burns its cart in the end (CK-882). Of its two wood one comes back.
    assert!(state.places[0].trade.vehicles.is_empty());
    assert_eq!(apart, [3, 3]);
    assert!(
        state.places[0].trade.days_away.is_empty(),
        "the payday counted the days away and cleared them"
    );
}

#[test]
fn a_game_saved_before_the_noon_of_the_first_follows_the_unbroken_game_with_one_day_away() {
    let (rules, mut state) = competing_hands(1);
    run_trade_hour(&rules, &mut state, at(1, 8)).unwrap();
    save_fixture_prices(&mut state);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded, state);
    for game in [&mut state, &mut loaded] {
        run_noon_economy(&rules, game, at(1, 12)).unwrap();
        run_trade_hour(&rules, game, at(1, 12)).unwrap();
    }
    assert_eq!(loaded, state);
    let place = &state.places[0];
    assert_eq!(
        place
            .trade
            .jobs
            .iter()
            .map(|job| (job.number, job.hands.is_some()))
            .collect::<Vec<_>>(),
        [(2, true), (3, false)],
        "the lower number starts, the other is still gathering"
    );
    assert_eq!(place.trade.jobs[0].hands.as_ref().unwrap().paid.len(), 1);
    assert_eq!(place.trade.days_away.values().sum::<u64>(), 1);
}

#[test]
fn a_worker_who_dies_after_building_leaves_a_save_that_loads_and_pays() {
    let (rules, mut state) = saved_trade_state();
    // Both builds are done by 16:00; the peasants' one worker dies, leaving no workers and no held hands.
    run_trade_hour(&rules, &mut state, at(14, 12)).unwrap();
    run_trade_hour(&rules, &mut state, at(14, 16)).unwrap();
    assert_eq!(state.places[0].trade.vehicles.len(), 3);
    assert!(state.places[0].trade.jobs.is_empty());
    state.places[0].pops[PEASANT].workers = 0;
    for job in &mut state.places[0].pops[PEASANT].employment {
        job.workers = 0;
    }
    for building in &mut state.places[0].buildings {
        building.employment[PEASANT].workers = 0;
    }
    prepare_test_people(&mut state.places[0]);
    assert!(!state.places[0].trade.days_away.is_empty());
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    validate_trade_state(&rules, &loaded).unwrap();
    // The payday after counts the days (a worker who is gone has none to lose) and clears them.
    let april = Date {
        month: 4,
        day: 1,
        ..at(14, 12)
    };
    run_daily_economy(&rules, &mut loaded, april).unwrap();
    assert!(loaded.places[0].trade.days_away.is_empty());
}

#[test]
fn saved_absences_that_overflow_do_not_panic_the_payday_and_a_vehicle_number_is_never_issued_twice()
{
    // Two absence records of one farm whose sum overflows: refused on load, and the payday that reads them cannot panic.
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let mut rules = Rules::load(path).unwrap();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    state.places[0].price_drift_carries = vec![0; rules.goods.len()];
    state.places[0].prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    for pop in &mut state.places[0].pops {
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    }
    state.places[0].trade.days_away.insert((0, 0), u64::MAX);
    state.places[0].trade.days_away.insert((0, 1), 1);
    assert!(validate_trade_state(&rules, &state).is_err());
    let first_of_october = Date {
        year: 768,
        month: 10,
        day: 1,
        hour: 12,
    };
    let _ = run_daily_economy(&rules, &mut state, first_of_october);
    // Two builds due together with one number left: the tick fails and changes nothing, rather than issuing a number twice.
    let (rules, mut full) = saved_trade_state();
    full.places[0].trade.jobs.retain(|j| j.hands.is_some());
    let mut second = full.places[0].trade.jobs[0].clone();
    second.number = 3;
    full.trade.jobs = 3;
    second.hands.as_mut().unwrap().by_building = vec![(1, 1)];
    full.places[0].trade.jobs.push(second);
    full.trade.vehicles = u64::MAX - 1;
    full.places[0].trade.vehicles.clear();
    let before = full.clone();
    let due = GameTime::from_hours(full.places[0].trade.jobs[0].hands.as_ref().unwrap().done)
        .date()
        .unwrap();
    assert!(run_trade_hour(&rules, &mut full, due).is_err());
    assert_eq!(full, before, "nothing was committed");
}
