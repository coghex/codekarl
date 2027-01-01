//! Trade save replay and rejection of invalid or overflowing records.

use super::*;

#[test]
fn a_game_saved_in_the_middle_of_a_build_loads_and_goes_on_as_the_unbroken_game_would() {
    let (rules, mut state) = competing_hands(14);
    run_trade_hour(&rules, &mut state, at(14, 8)).unwrap();
    fixtures::save_fixture_prices(&mut state);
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
fn an_economy_saved_before_the_vehicles_and_jobs_slice_does_not_decode() {
    let rules = herd_rules();
    let state = state_of(place(&rules, 3));
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    // The counters of vehicles and jobs end the encoding, and the place's trade state ends each place: an older encoding has neither.
    let older = &bytes[..bytes.len() - 16];
    assert!(EconomyState::decode(&mut Reader::new(older)).is_err());
    assert_eq!(
        EconomyState::decode(&mut Reader::new(&bytes))
            .unwrap()
            .to_bytes()
            .unwrap(),
        bytes
    );
}

#[test]
fn a_game_saved_before_the_noon_of_the_first_follows_the_unbroken_game_with_one_day_away() {
    let (rules, mut state) = competing_hands(1);
    run_trade_hour(&rules, &mut state, at(1, 8)).unwrap();
    fixtures::save_fixture_prices(&mut state);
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
fn a_saved_trade_state_that_names_what_does_not_exist_is_refused() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    let mut state = state_of(place);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", 0)
        .unwrap();
    validate_trade_state(&rules, &state).unwrap();
    let broken = |change: &dyn Fn(&mut EconomyState)| {
        let mut bad = state.clone();
        change(&mut bad);
        // The save decodes whatever it holds: only the validator refuses it.
        let mut bytes = Vec::new();
        bad.encode(&mut bytes).unwrap();
        let loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
        validate_trade_state(&rules, &loaded).is_err()
    };
    let kinds = u32::try_from(rules.vehicles.len()).unwrap();
    assert!(broken(&|s| s.places[0].trade.jobs[0].kind =
        JobKind::Build {
            vehicle: kinds,
            trip: None,
            parts: Vec::new(),
        }));
    assert!(broken(&|s| s.places[0].trade.jobs[0].pop = 99));
    assert!(broken(&|s| s.places[0].trade.jobs[0]
        .stock
        .pop()
        .map(drop)
        .unwrap_or_default()));
    assert!(broken(&|s| s.places[0].trade.jobs[0].number = 0));
    assert!(broken(&|s| s.trade.jobs = 0));
    assert!(broken(&|s| {
        s.places[0].trade.jobs[0].hands = Some(Hands {
            pop: 0,
            count: 1,
            by_building: vec![(99, 1)],
            rows: Vec::new(),
            started: 0,
            done: 4,
            paid: Vec::new(),
        });
    }));
    assert!(broken(&|s| {
        s.trade.vehicles = 1;
        s.places[0].trade.vehicles.push(Vehicle {
            kind: kinds,
            ..Vehicle::given(&rules, (1, 0, 0), |_| true).unwrap()
        });
    }));
    assert!(broken(&|s| {
        s.places[0].trade.days_away.insert((9, 0), 1);
    }));
}

#[test]
fn saved_counts_and_times_that_overflow_are_refused_and_never_panic_the_tick() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    let mut state = state_of(place);
    add_building(&rules, &mut state.places[0], "farm", 0);
    add_building(&rules, &mut state.places[0], "farm", 0);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", 0)
        .unwrap();
    let round_trip = |state: &EconomyState| {
        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        EconomyState::decode(&mut Reader::new(&bytes)).unwrap()
    };
    // A started job whose hands at two buildings add past the largest count.
    let mut sum = state.clone();
    sum.places[0].trade.jobs[0].hands = Some(Hands {
        pop: 0,
        count: u64::MAX,
        by_building: vec![(0, u64::MAX), (1, 1)],
        rows: Vec::new(),
        started: 0,
        done: 4,
        paid: Vec::new(),
    });
    let sum = round_trip(&sum);
    assert!(validate_trade_state(&rules, &sum).is_err());
    let mut tick = sum.clone();
    let _ = run_trade_hour(&rules, &mut tick, at(14, 12));
    // A waiting job made at an hour whose give-up deadline the clock cannot reach.
    let mut late = state.clone();
    late.places[0].trade.jobs[0].made = u64::MAX;
    let late = round_trip(&late);
    assert!(validate_trade_state(&rules, &late).is_err());
    let mut tick = late.clone();
    run_trade_hour(&rules, &mut tick, at(14, 12)).unwrap();
    let mut gone = state.clone();
    gone.places[0].trade.jobs[0].given_up = Some(u64::MAX);
    assert!(validate_trade_state(&rules, &round_trip(&gone)).is_err());
}

/// A valid saved trade state of every kind: two farms, a started build holding a hand at the first, a waiting job, a vehicle and the
/// days the started build's hand was away.
fn jobs_of(state: &mut EconomyState) -> &mut Vec<Job> {
    &mut state.places[0].trade.jobs
}

fn saved_trade_state() -> (Rules, EconomyState) {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    only_workers(&mut place, PEASANT, 1);
    let farm = farm_workers(&rules, &mut place, PEASANT, 1);
    activate_farm(&rules, &mut place, farm);
    farm_workers(&rules, &mut place, PEASANT, 0);
    place.pops[PEASANT].stock[wood(&rules)] = 4;
    tests::prepare_test_people(&mut place);
    let mut state = state_of(place);
    for _ in 0..2 {
        state
            .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(14, 8)))
            .unwrap();
    }
    run_trade_hour(&rules, &mut state, at(14, 8)).unwrap();
    state.places[0]
        .trade
        .vehicles
        .push(Vehicle::given(&rules, (1, 0, 0), |_| true).unwrap());
    state.trade.vehicles = 1;
    trade::count_days_away(&mut state.places[0]);
    validate_trade_state(&rules, &state).unwrap();
    (rules, state)
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One out-of-domain case for each saved trade field, beside the others, so a missing one is seen."
)]
fn every_saved_trade_field_is_checked_against_its_whole_domain() {
    let (rules, state) = saved_trade_state();
    let last = trade::last_hour();
    let refused = |change: &dyn Fn(&mut EconomyState)| {
        let mut bad = state.clone();
        change(&mut bad);
        let mut bytes = Vec::new();
        bad.encode(&mut bytes).unwrap();
        let loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
        validate_trade_state(&rules, &loaded).is_err()
    };
    // Counters: the next number must be issuable and above every number in use.
    assert!(refused(&|s| s.trade.vehicles = u64::MAX));
    assert!(refused(&|s| s.trade.jobs = u64::MAX));
    assert!(refused(&|s| s.trade.vehicles = 0));
    assert!(refused(&|s| s.trade.jobs = 1));
    // Numbers: unique across the economy, in range, increasing.
    assert!(refused(&|s| s.places[0]
        .trade
        .vehicles
        .push(Vehicle::given(&rules, (1, 0, 0), |_| true).unwrap())));
    assert!(refused(&|s| jobs_of(s)[1].number = jobs_of(s)[0].number));
    assert!(refused(&|s| jobs_of(s)[0].number = 0));
    // Indices and dimensions.
    let kinds = u32::try_from(rules.vehicles.len()).unwrap();
    assert!(refused(&|s| jobs_of(s)[0].kind = JobKind::Build {
        vehicle: kinds,
        trip: None,
        parts: Vec::new(),
    }));
    assert!(refused(&|s| jobs_of(s)[0].pop = 99));
    assert!(refused(&|s| s.places[0].trade.vehicles[0].kind = kinds));
    assert!(refused(&|s| s.places[0].trade.vehicles[0].pop = 99));
    // What a vehicle is made of, and its team: the kind's own, each animal at most once.
    assert!(refused(&|s| s.places[0].trade.vehicles[0].parts.clear()));
    assert!(refused(
        &|s| s.places[0].trade.vehicles[0].parts[0][0].1 += 1
    ));
    assert!(refused(&|s| s.places[0].trade.vehicles[0].animals.clear()));
    assert!(refused(&|s| s.places[0].trade.vehicles[0].animals[0] += 1));
    assert!(refused(&|s| {
        let fleece = &mut s.places[0].trade.vehicles[0].fleece;
        fleece.insert("sheep".into(), 1);
    }));
    assert!(refused(&|s| {
        jobs_of(s)[0].need_goods.pop();
    }));
    // What a build needs is what its kind is built with; a job holds no more than it needs.
    assert!(refused(&|s| jobs_of(s)[1].need_animals[0] = 1));
    assert!(refused(&|s| jobs_of(s)[1].stock[0] = 1));
    assert!(refused(&|s| {
        let JobKind::Build { parts, .. } = &mut jobs_of(s)[1].kind else {
            unreachable!();
        };
        parts.clear();
    }));
    // Hands: the build's own count, in buildings that exist, ordered, each within what the pop works there, paid in real goods.
    let with_hands = |change: &dyn Fn(&mut Hands)| {
        refused(&|s| {
            let mut h = s.places[0].trade.jobs[0].hands.clone().unwrap();
            change(&mut h);
            s.places[0].trade.jobs[0].hands = Some(h);
        })
    };
    assert!(with_hands(&|h| h.count = 2));
    assert!(with_hands(&|h| h.pop = 99));
    assert!(with_hands(&|h| h.by_building = vec![(0, u64::MAX), (1, 1)]));
    assert!(with_hands(&|h| h.by_building = vec![(99, 1)]));
    assert!(with_hands(&|h| h.by_building = vec![(1, 1), (0, 1)]));
    assert!(with_hands(&|h| h.by_building = vec![(0, 2)]));
    assert!(with_hands(&|h| h.paid = vec![(99, 1)]));
    assert!(with_hands(&|h| h.paid = vec![(0, 0)]));
    assert!(with_hands(&|h| h.done += 1));
    assert!(with_hands(&|h| h.started = 0));
    assert!(with_hands(&|h| {
        h.started = last + 1;
        h.done = last + 5;
    }));
    assert!(refused(&|s| jobs_of(s)[0].given_up = Some(0)));
    // Hours: every saved hour is in the calendar. The first hour past it is refused apart from integer overflow; a deadline made from an
    // hour inside it may fall beyond the end, where it is never reached.
    let waiting = |s: &mut EconomyState| {
        s.places[0]
            .trade
            .jobs
            .iter()
            .position(|j| j.hands.is_none())
            .unwrap()
    };
    assert!(refused(&|s| {
        let i = waiting(s);
        jobs_of(s)[i].made = last + 1;
    }));
    assert!(!refused(&|s| {
        let i = waiting(s);
        jobs_of(s)[i].made = last;
    }));
    assert!(refused(&|s| {
        let i = waiting(s);
        jobs_of(s)[i].made = u64::MAX;
    }));
    assert!(refused(&|s| {
        let i = waiting(s);
        jobs_of(s)[i].made = 0;
        jobs_of(s)[i].given_up = Some(last + 1);
    }));
    assert!(!refused(&|s| {
        let i = waiting(s);
        jobs_of(s)[i].made = 0;
        jobs_of(s)[i].given_up = Some(last);
    }));
    // Days away: a building and a pop that exist, and no more than a month of the people the pop has at work.
    assert!(refused(&|s| {
        s.places[0].trade.days_away.insert((99, 0), 1);
    }));
    assert!(refused(&|s| {
        s.places[0].trade.days_away.insert((0, 99), 1);
    }));
    assert!(refused(&|s| {
        s.places[0].trade.days_away.insert((0, 0), u64::MAX);
    }));
    assert!(refused(&|s| {
        s.places[0].trade.days_away.insert((0, 0), 0);
    }));
    assert!(refused(&|s| {
        s.places[0].trade.days_away.insert((0, 0), (31 << 32) + 1);
    }));
    // A started job holds everything it needs, and what it needs meets what its vehicle is built from.
    let started = |s: &mut EconomyState| {
        s.places[0]
            .trade
            .jobs
            .iter()
            .position(|j| j.hands.is_some())
            .unwrap()
    };
    let wood_index = wood(&rules);
    assert!(refused(&|s| {
        let i = started(s);
        jobs_of(s)[i].stock[wood_index] = 0;
    }));
    assert!(refused(&|s| {
        let i = started(s);
        jobs_of(s)[i].need_goods[wood_index] = 0;
        jobs_of(s)[i].stock[wood_index] = 0;
    }));
    assert!(refused(&|s| {
        let i = waiting(s);
        jobs_of(s)[i].need_goods[wood_index] = 1;
    }));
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
    tests::prepare_test_people(&mut state.places[0]);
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
fn a_build_ordered_in_the_last_days_of_the_calendar_can_be_saved_and_loaded() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    only_workers(&mut place, PEASANT, 1);
    farm_workers(&rules, &mut place, PEASANT, 1);
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    tests::prepare_test_people(&mut place);
    let mut state = state_of(place);
    let now = trade::last_hour() - 14;
    let date = GameTime::from_hours(now).date().unwrap();
    // The give-up deadline of a waiting job would be past the calendar; the job starts at once, so it never needs it.
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", now)
        .unwrap();
    run_trade_hour(&rules, &mut state, date).unwrap();
    assert!(state.places[0].trade.jobs[0].hands.is_some());
    fixtures::save_fixture_prices(&mut state);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    validate_trade_state(&rules, &loaded).unwrap();
    let done = GameTime::from_hours(now + 4).date().unwrap();
    for game in [&mut state, &mut loaded] {
        run_trade_hour(&rules, game, done).unwrap();
    }
    assert_eq!(state, loaded);
    assert_eq!(state.places[0].trade.vehicles.len(), 1);
    // An order for an hour outside the calendar is refused.
    assert!(
        state
            .order_build(&rules, 0, PEASANT, "hand_cart", trade::last_hour() + 1)
            .is_err()
    );
}

#[test]
fn saved_absences_that_overflow_do_not_panic_the_payday_and_a_vehicle_number_is_never_issued_twice()
{
    // Two absence records of one farm whose sum overflows: refused on load, and the payday that reads them cannot panic.
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let mut rules = Rules::load(path).unwrap();
    tests::flatten_pasture(&mut rules);
    let mut state = tests::shipped_production_fixture(&rules);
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

#[test]
fn a_build_whose_completion_falls_past_the_calendars_end_saves_and_loads_through_the_hours_left() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    only_workers(&mut place, PEASANT, 1);
    farm_workers(&rules, &mut place, PEASANT, 1);
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    tests::prepare_test_people(&mut place);
    let mut state = state_of(place);
    // 21:00 on the last day: a four-hour cart is due two hours after the calendar's last hour.
    let now = trade::last_hour() - 2;
    let date = |hour: u64| GameTime::from_hours(hour).date().unwrap();
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", now)
        .unwrap();
    run_trade_hour(&rules, &mut state, date(now)).unwrap();
    fixtures::save_fixture_prices(&mut state);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    validate_trade_state(&rules, &loaded).unwrap();
    for game in [&mut state, &mut loaded] {
        for hour in [now + 1, now + 2] {
            run_trade_hour(&rules, game, date(hour)).unwrap();
        }
    }
    assert_eq!(state, loaded);
    assert!(
        state.places[0].trade.jobs[0].hands.is_some(),
        "still under way at the last hour"
    );
}

#[test]
fn recorded_needs_beyond_what_any_recipe_could_ask_are_refused_and_never_overflow() {
    // Three goods that supply the wood category in the largest multipliers the rules allow: the rules are valid, an ordinary cart is
    // ordered and validates, and a save with impossible needs across them is refused, not panicked on.
    let mut rules = herd_rules();
    for id in ["oats", "barley", "peas_beans"] {
        let good = good(&rules, id);
        rules.goods[good].tags.push("wood".to_owned());
        rules.goods[good]
            .supplies
            .insert("wood".to_owned(), 9_000_000_000_000_000_000);
    }
    rules.validate("fixture").unwrap();
    let mut place = place(&rules, 3);
    place.pops[PEASANT].stock[wood(&rules)] = 2;
    let mut state = state_of(place);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", 0)
        .unwrap();
    validate_trade_state(&rules, &state).unwrap();
    let mut bad = state.clone();
    for id in ["oats", "barley", "peas_beans"] {
        bad.places[0].trade.jobs[0].need_goods[good(&rules, id)] = u64::MAX;
    }
    assert!(validate_trade_state(&rules, &bad).is_err());
}
