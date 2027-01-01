//! Save reachability, capacity and arithmetic checks, death-pool exclusions, and oracle bounds.

use super::*;

type Edit = Box<dyn Fn(&mut EconomyState)>;

/// A state in the middle of a trip, and the edits a reachable game never makes to it.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One line for each edit a reachable game never makes, so each is visible beside the others."
)]
fn a_saved_expedition_that_no_reachable_game_could_hold_is_refused_and_a_reachable_one_is_not() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    state
        .order_trade(
            &rules,
            0,
            PEASANT,
            the_plan(&rules, 30, 5),
            hours(at(10, 5)),
        )
        .unwrap();
    for hour in 5..=9 {
        tick(&rules, &mut state, at(10, hour));
    }
    validate_trade_state(&rules, &state).unwrap();
    let oats = good(&rules, "oats");
    let goods_count = rules.goods.len();
    let edits: Vec<(&str, Edit)> = vec![
        (
            "a leg past the end",
            Box::new(|s| s.places[0].trade.expeditions[0].leg = 2),
        ),
        (
            "a whole leg done",
            Box::new(|s| s.places[0].trade.expeditions[0].done = ratio(1, 1)),
        ),
        (
            "waiting before it arrived",
            Box::new(|s| s.places[0].trade.expeditions[0].phase = Phase::Waiting),
        ),
        (
            "homeward untraded",
            Box::new(|s| s.places[0].trade.expeditions[0].phase = Phase::Homeward),
        ),
        (
            "an arrival on the way out",
            Box::new(|s| s.places[0].trade.expeditions[0].arrived = Some(1)),
        ),
        (
            "no pace",
            Box::new(|s| s.places[0].trade.expeditions[0].pace_pm = 0),
        ),
        (
            "more people than the plan",
            Box::new(|s| s.places[0].trade.expeditions[0].groups[0].count = 3),
        ),
        (
            "no people",
            Box::new(|s| s.places[0].trade.expeditions[0].plan.people.clear()),
        ),
        (
            "a crowd",
            Box::new(|s| {
                s.places[0].trade.expeditions[0].plan.people[0].1 = 5000;
                s.places[0].trade.expeditions[0].groups[0].count = 5000;
            }),
        ),
        (
            "the home as its destination",
            Box::new(|s| s.places[0].trade.expeditions[0].plan.destination = 0),
        ),
        (
            "a destination outside the economy",
            Box::new(|s| s.places[0].trade.expeditions[0].plan.destination = 9),
        ),
        (
            "a vehicle not its plan's",
            Box::new(|s| s.places[0].trade.expeditions[0].vehicles[0].number = 7),
        ),
        (
            "a vehicle free while away",
            Box::new(|s| s.places[0].trade.vehicles[0].free = true),
        ),
        (
            "a number not issued",
            Box::new(|s| s.places[0].trade.expeditions[0].number = 9),
        ),
        (
            "a number never issued",
            Box::new(|s| s.trade.expeditions = 0),
        ),
        (
            "goods that do not match the rules",
            Box::new(|s| {
                s.places[0].trade.expeditions[0].cargo.pop();
            }),
        ),
        (
            "more supplies than it took",
            Box::new(move |s| s.places[0].trade.expeditions[0].supplies[oats] = 99),
        ),
        (
            "cargo changed on the way out",
            Box::new(move |s| s.places[0].trade.expeditions[0].cargo[oats] = 1),
        ),
        (
            "a wage for the trader's own people",
            Box::new(|s| s.places[0].trade.expeditions[0].groups[0].paid = vec![(0, 1)]),
        ),
        (
            "a building that does not exist",
            Box::new(|s| s.places[0].trade.expeditions[0].groups[0].by_building = vec![(99, 1)]),
        ),
        (
            "a pantry larger than a day's food",
            Box::new(move |s| {
                s.places[0].trade.expeditions[0].food.pantry_kcal = vec![0; goods_count];
                s.places[0].trade.expeditions[0].food.pantry_kcal[oats] = u64::MAX;
            }),
        ),
        (
            "a food roster missing a traveller",
            Box::new(|s| {
                s.places[0].trade.expeditions[0].food.cells[0].men += 1;
            }),
        ),
        (
            "a pace limiter that does not exist",
            Box::new(|s| s.places[0].trade.expeditions[0].limiter = Limiter::Species(99)),
        ),
        (
            "a worn-out vehicle",
            Box::new(|s| {
                s.places[0].trade.expeditions[0].vehicles[0].worn_hours = ratio(10_000, 1);
            }),
        ),
    ];
    for (name, edit) in &edits {
        let mut bad = state.clone();
        edit(&mut bad);
        assert!(
            validate_trade_state(&rules, &bad).is_err(),
            "{name} is accepted"
        );
    }
    // A held job with something to need, and a trade job that needs what its plan does not take, are refused too.
    let mut bad = state.clone();
    bad.trade.jobs = 1;
    bad.places[0].trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Held {
            origin: vec![0; rules.herd_species.len()],
        },
        made: 5,
        need_goods: vec![1; rules.goods.len()],
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        conditions: herd_condition::Conditions::default(),
        hands: None,
        given_up: Some(5),
    });
    assert!(validate_trade_state(&rules, &bad).is_err());
    let mut jobbed = two_places(&mut rules);
    jobbed
        .order_trade(&rules, 0, PEASANT, the_plan(&rules, 30, 5), 100)
        .unwrap();
    validate_trade_state(&rules, &jobbed).unwrap();
    jobbed.places[0].trade.jobs[0].need_goods[oats] += 1;
    assert!(validate_trade_state(&rules, &jobbed).is_err());
}

// ---- Review 1 (CK-432): the probes of the reviewer and the cases the findings call for ----

#[test]
fn a_plan_whose_cargo_and_supplies_overflow_together_is_declined_before_anything_changes() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let oats = good(&rules, "oats");
    let mut plan = the_plan(&rules, 30, 5);
    plan.cargo.fill(0);
    plan.supplies.fill(0);
    plan.cargo[oats] = u64::MAX;
    plan.supplies[oats] = 1;
    let before = state.clone();
    assert!(state.order_trade(&rules, 0, PEASANT, plan, 100).is_err());
    assert_eq!(state, before);
}

#[test]
fn a_decoded_trade_job_whose_cargo_and_supplies_overflow_together_is_refused_not_a_panic() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let oats = good(&rules, "oats");
    state
        .order_trade(&rules, 0, PEASANT, the_plan(&rules, 30, 5), 100)
        .unwrap();
    let JobKind::Trade { plan } = &mut state.places[0].trade.jobs[0].kind else {
        unreachable!()
    };
    plan.cargo.fill(0);
    plan.supplies.fill(0);
    plan.cargo[oats] = u64::MAX;
    plan.supplies[oats] = 1;
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    assert!(validate_trade_state(&rules, &decoded).is_err());
}

#[test]
fn driven_animals_and_stock_counts_are_counted_with_checked_arithmetic() {
    let mut rules = herd_rules();
    let state = two_places(&mut rules);
    let sheep = good(&rules, "sheep");
    let mut cargo = vec![0; rules.goods.len()];
    cargo[sheep] = u64::MAX;
    let none = vec![0; rules.goods.len()];
    // Two kinds of animal whose heads add past 64 bits are refused, not wrapped.
    let mut both = cargo.clone();
    both[good(&rules, "pigs")] = 2;
    assert!(assign_leg(&rules, &[], 5, &both, &none, Mode::Land).is_none());
    // A given-up trade job holds no more than it gathered and the slaughter of what it held could have added; a held job only what a
    // slaughtered head yields.
    let mut bad = state.clone();
    bad.order_trade(&rules, 0, PEASANT, the_plan(&rules, 30, 5), 100)
        .unwrap();
    bad.places[0].trade.jobs[0].given_up = Some(200);
    bad.places[0].trade.vehicles[0].free = true;
    validate_trade_state(&rules, &bad).unwrap();
    bad.places[0].trade.jobs[0].stock[good(&rules, "hides")] = 5;
    assert!(
        validate_trade_state(&rules, &bad).is_err(),
        "stock that nothing gathered or slaughtered"
    );
}

#[test]
fn a_held_job_after_slaughter_with_a_full_store_keeps_its_yield_saves_and_reloads_and_the_yield_reaches_the_trader_once()
 {
    let mut rules = herd_rules();
    let mut state = cattle_trip(&mut rules, false);
    run_trip(&rules, &mut state);
    let beef = good(&rules, "beef");
    let people = state.places[0].pops[PEASANT].workers + state.places[0].pops[PEASANT].dependents;
    let (cap, _) = pop_store_limits(&rules, people, beef).unwrap();
    state.places[0].pops[PEASANT].stock[beef] = cap;
    let slaughter = hours(at(10, 16)) + rules.held_animal_hours;
    run_trade_hour(&rules, &mut state, date_of(slaughter)).unwrap();
    let held = &state.places[0].trade.jobs[0];
    assert!(matches!(held.kind, JobKind::Held { .. }));
    assert_eq!(
        (held.stock[beef], held.animals.iter().sum::<u64>()),
        (220, 0)
    );
    // The pending-yield state saves and reloads.
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    validate_trade_state(&rules, &decoded).unwrap();
    // Stock a slaughtered head could not have yielded is invented.
    let mut invented = state.clone();
    invented.places[0].trade.jobs[0].stock[good(&rules, "oats")] = 1;
    assert!(validate_trade_state(&rules, &invented).is_err());
    // Freeing room lets the yield reach the trader once, and the held job then ends.
    state.places[0].pops[PEASANT].stock[beef] = 0;
    run_trade_hour(&rules, &mut state, date_of(slaughter + 1)).unwrap();
    assert_eq!(state.places[0].pops[PEASANT].stock[beef], 220, "it arrived");
    assert!(
        state.places[0].trade.jobs.is_empty(),
        "and the held job ended"
    );
    run_trade_hour(&rules, &mut state, date_of(slaughter + 2)).unwrap();
    assert_eq!(state.places[0].pops[PEASANT].stock[beef], 220, "once");
}

#[test]
fn a_pace_the_simulation_cannot_produce_and_a_position_it_cannot_reach_are_refused() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    state
        .order_trade(
            &rules,
            0,
            PEASANT,
            the_plan(&rules, 30, 5),
            hours(at(10, 5)),
        )
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    validate_trade_state(&rules, &state).unwrap();
    let mut corrupt = state.clone();
    corrupt.places[0].trade.expeditions[0].pace_pm = u32::MAX;
    let mut bytes = Vec::new();
    corrupt.encode(&mut bytes).unwrap();
    let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    assert!(validate_trade_state(&rules, &decoded).is_err());
    // Slower than the full load gives, and a limiter it does not have.
    let mut slow = state.clone();
    slow.places[0].trade.expeditions[0].pace_pm = 1;
    assert!(validate_trade_state(&rules, &slow).is_err());
    let mut limiter = state.clone();
    limiter.places[0].trade.expeditions[0].limiter = Limiter::Vehicle(kind(&rules, "currach"));
    assert!(validate_trade_state(&rules, &limiter).is_err());
    // Standing at the end of a way that still has legs, while moving.
    let mut stuck = state.clone();
    stuck.places[0].trade.expeditions[0].leg = 1;
    assert!(validate_trade_state(&rules, &stuck).is_err());
    // A trip that began after the clock the state was saved at, and an arrival before the departure.
    let saved = hours(at(10, 5));
    validate_trade_state_at(&rules, &state, saved).unwrap();
    assert!(validate_trade_state_at(&rules, &state, saved - 1).is_err());
    // A pace the load could have given stays valid through the next noon and as the supplies fall.
    for hour in 6..=14 {
        tick(&rules, &mut state, at(10, hour));
        validate_trade_state_at(&rules, &state, hours(at(10, hour)) + 1).unwrap();
    }
}

#[test]
fn workers_who_return_at_noon_and_leave_again_in_the_same_hour_are_charged_one_noon() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let farm = add_building(&rules, &mut state.places[0], "farm", 1);
    state.places[0].buildings[farm].method_levels[0] = 1;
    let home = &mut state.places[0];
    home.pops[PEASANT].workers = 2;
    home.pops[PEASANT].dependents = 0;
    home.pops[PEASANT].cells = population::Population::default();
    home.pops[PEASANT].cells.men.adults = 2;
    home.pops[PEASANT].disease_state = disease::DiseaseStates::default();
    home.pops[PEASANT].employment[farm].workers = 2;
    home.buildings[farm].employment[PEASANT].workers = 2;
    home.buildings[farm].employment[PEASANT]
        .jobs
        .insert("peasant_labour".into(), 2);
    home.pops[PEASANT].employment[farm]
        .jobs
        .insert("peasant_labour".into(), 2);
    let split = SexCounts { men: 2, women: 0 };
    home.buildings[farm].employment[PEASANT]
        .sex_jobs
        .insert("peasant_labour".into(), split.clone());
    home.pops[PEASANT].employment[farm]
        .sex_jobs
        .insert("peasant_labour".into(), split);
    fixtures::seed_planning_cells(&mut state);
    let second_cart = add_vehicle(&mut state, &rules, "ox_cart");
    let mut next = first_noon_plan(&rules, 6, 1);
    next.vehicles = vec![second_cart];
    next.cargo.fill(0);
    next.supplies.fill(0);
    next.wanted.fill(0);
    state
        .order_trade(
            &rules,
            0,
            PEASANT,
            first_noon_plan(&rules, 6, 1),
            hours(at(10, 5)),
        )
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    state
        .order_trade(&rules, 0, PEASANT, next, hours(at(10, 6)))
        .unwrap();
    for hour in 6..=12 {
        tick(&rules, &mut state, at(10, hour));
    }
    assert_eq!(trip_expedition(&state).number, 2);
    assert_eq!(trip_expedition(&state).left, hours(at(10, 12)));
    let key = (
        u32::try_from(farm).unwrap(),
        u32::try_from(PEASANT).unwrap(),
    );
    assert_eq!(
        state.places[0].trade.days_away[&key], 2,
        "two people, one noon each"
    );
}

#[test]
fn workers_away_on_an_expedition_are_excluded_from_hourly_death_pools() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    state.places[0].pops[PEASANT].workers = 2;
    state.places[0].pops[PEASANT].dependents = 0;
    state.places[0].pops[PEASANT].cells = population::Population::default();
    state.places[0].pops[PEASANT].cells.men.adults = 2;
    let pop = &mut state.places[0].pops[PEASANT];
    pop.disease_state.plague = std::array::from_fn(|_| disease::PlagueCell::default()).into();
    pop.disease_state.plague[4] = disease::PlagueCell::new(2, 0, 0, 0);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[4] = disease::DiseaseCell::new(2, 0, 0);
    pop.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    state
        .order_trade(
            &rules,
            0,
            PEASANT,
            the_plan(&rules, 30, 5),
            hours(at(10, 5)),
        )
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    assert_eq!(state.places[0].trade.away(PEASANT), 2);
    let named = population::Population::default();
    let place = &state.places[0];
    let home = place
        .trade
        .anonymous_at_home(PEASANT, &place.pops[PEASANT].cells, &named)
        .unwrap_or_else(|| {
            panic!(
                "cells={:?}; trade={:?}",
                place.pops[PEASANT].cells, place.trade
            )
        });
    assert_eq!(
        home.workers(),
        0,
        "home={home:?}; pop={:?}",
        place.pops[PEASANT].cells
    );
    let eligible = place_death_plan::eligible_counts(
        &rules,
        &state.places[0],
        PEASANT,
        &named,
        population::Sex::Man,
        population::Stage::Adult,
    )
    .unwrap();
    assert!(eligible.iter().all(|&count| count == 0));
    assert_eq!(
        state.places[0].pops[PEASANT].workers, 2,
        "the away workers remain in their pop"
    );
    assert_eq!(state.places[0].trade.away(PEASANT), 2);
}

#[test]
fn partly_away_workers_reduce_the_movement_allowance() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    state.places[0].pops[PEASANT].workers = 40;
    let mut plan = the_plan(&rules, 30, 5);
    plan.people = vec![(u32::try_from(PEASANT).unwrap(), 20)];
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    let place = &state.places[0];
    assert_eq!(place.trade.away(PEASANT), 20);
    assert_eq!(
        leave_allowance(place.pops[PEASANT].workers, place.trade.away(PEASANT), 50).unwrap(),
        1
    );
}

#[test]
fn ck486_leave_carry_counts_only_workers_at_home_on_an_expedition() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let pop = &mut state.places[0].pops[PEASANT];
    pop.workers = 20;
    pop.dependents = 0;
    pop.cells = population::Population::default();
    pop.cells.men.adults = 20;
    pop.disease_state.plague = std::array::from_fn(|_| disease::PlagueCell::default()).into();
    pop.disease_state.plague[4] = disease::PlagueCell::new(20, 0, 0, 0);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[4] = disease::DiseaseCell::new(20, 0, 0);
    pop.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    let mut plan = the_plan(&rules, 30, 5);
    plan.people = vec![(u32::try_from(PEASANT).unwrap(), 10)];
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    assert_eq!(state.places[0].trade.away(PEASANT), 10);
    let named = state
        .places
        .iter()
        .map(|place| {
            (
                place.id.clone(),
                vec![population::Population::default(); place.pops.len()],
            )
        })
        .collect();
    let nearby = BTreeMap::new();
    let degree_hours = BTreeMap::new();
    place_hiring::fill_places(
        &rules,
        &mut state,
        &place_hiring::FillInputs {
            named: &named,
            nearby: &nearby,
            degree_hours: &degree_hours,
            placement: None,
        },
    )
    .unwrap();
    assert_eq!(state.places[0].pops[PEASANT].leave_carry, 500);
}

#[test]
fn a_boat_only_plan_with_an_interior_delay_only_transfer_starts_and_a_leg_path_is_bounded_and_saved()
 {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let barge = add_vehicle(&mut state, &rules, "simple_barge");
    let water = |hours: u64| fixed_leg(Mode::Water, hours);
    // A transfer with no ground approach beside water legs is on the water, as the route builder makes it, so a barge that cannot be
    // carried needs no land carriers for it.
    let mut plan = the_plan(&rules, 1, 1);
    plan.vehicles = vec![barge];
    plan.people = vec![(u32::try_from(PEASANT).unwrap(), 3)];
    plan.out = vec![water(2), water(1), water(2)];
    plan.back = vec![water(2), water(1), water(2)];
    plan.cargo = vec![0; rules.goods.len()];
    plan.cargo[good(&rules, "barley")] = 2;
    plan.supplies = vec![0; rules.goods.len()];
    plan.supplies[good(&rules, "oats")] = 1;
    plan.wanted = vec![0; rules.goods.len()];
    state
        .order_trade(&rules, 0, PEASANT, plan.clone(), hours(at(10, 5)))
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    assert_eq!(
        trip_expedition(&state).phase,
        Phase::Outbound,
        "the boat-only plan started"
    );
    // The same plan with that transfer on land cannot be made: the barge is not carried across ground.
    let mut rules2 = herd_rules();
    let mut state2 = two_places(&mut rules2);
    let barge2 = add_vehicle(&mut state2, &rules2, "simple_barge");
    plan.vehicles = vec![barge2];
    plan.out[1] = fixed_leg(Mode::Land, 1);
    state2
        .order_trade(&rules2, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    tick(&rules2, &mut state2, at(10, 5));
    assert!(
        state2.places[0].trade.expeditions.is_empty(),
        "a land transfer needs a land carrier"
    );

    // A leg's frozen path is saved with it, interpolated by fraction of the way, and bounded.
    let leg = Leg {
        tide: None,
        mode: Mode::Land,
        terms: vec![Term {
            work: ratio(3, 1),
            speed: Speed::Plain(3),
        }],
        fixed: ratio(1, 1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: vec![[0, 0], [10, 20], [30, 20]],
    };
    assert_eq!(leg.position(&ratio(0, 1)), Some((ratio(0, 1), ratio(0, 1))));
    assert_eq!(
        leg.position(&ratio(1, 4)),
        Some((ratio(5, 1), ratio(10, 1)))
    );
    assert_eq!(
        leg.position(&ratio(3, 4)),
        Some((ratio(20, 1), ratio(20, 1)))
    );
    assert_eq!(
        leg.position(&ratio(1, 1)),
        Some((ratio(30, 1), ratio(20, 1)))
    );
    assert_eq!(fixed_leg(Mode::Land, 1).position(&ratio(1, 2)), None);
    let mut bytes = Vec::new();
    leg.encode(&mut bytes).unwrap();
    assert_eq!(Leg::decode(&mut Reader::new(&bytes)).unwrap(), leg);
    let mut too_long = the_plan(&rules, 1, 1);
    too_long.out[0].path = vec![[0, 0]; MOST_LEG_PATH + 1];
    let mut fresh = two_places(&mut rules);
    assert!(fresh.order_trade(&rules, 0, PEASANT, too_long, 1).is_err());
}

// ---- Review 2 (CK-432): the reviewer's probes ----
#[test]
fn a_homeward_save_after_the_supplies_were_eaten_before_the_exchange_reloads() {
    let mut rules = herd_rules();
    let (barley, fish, oats) = (
        good(&rules, "barley"),
        good(&rules, "white_fish"),
        good(&rules, "oats"),
    );
    rules.goods[barley].weight_g = 33_000;
    rules.goods[fish].weight_g = 200_000;
    rules.goods[oats].kcal = 100;
    let mut state = two_places(&mut rules);
    let mut plan = the_plan(&rules, 7, 5);
    plan.wanted[fish] = 1;
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..24 {
        tick(&rules, &mut state, at(10, hour));
    }
    assert_eq!(trip_expedition(&state).phase, Phase::Waiting);
    assert_eq!(trip_expedition(&state).supplies[oats], 0);
    for hour in 0..=12 {
        tick(&rules, &mut state, at(11, hour));
    }
    let trip = trip_expedition(&state);
    assert_eq!(trip.phase, Phase::Homeward);
    assert!(trip.traded, "the noon exchange has completed");
    assert_eq!(
        (trip.cargo[barley], trip.cargo[fish], trip.supplies[oats]),
        (10, 0, 0)
    );
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    validate_trade_state_at(&rules, &decoded, hours(at(11, 12)) + 1).unwrap();
}

#[test]
fn a_held_job_cannot_reload_more_yield_than_its_heads_could_make() {
    let mut rules = herd_rules();
    let mut state = cattle_trip(&mut rules, false);
    run_trip(&rules, &mut state);
    let beef = good(&rules, "beef");
    let home = &mut state.places[0];
    let people = home.pops[PEASANT].workers + home.pops[PEASANT].dependents;
    let (cap, _) = pop_store_limits(&rules, people, beef).unwrap();
    home.pops[PEASANT].stock[beef] = cap;
    let now = hours(at(10, 16)) + rules.held_animal_hours;
    run_trade_hour(&rules, &mut state, date_of(now)).unwrap();
    assert_eq!(state.places[0].trade.jobs[0].stock[beef], 220);
    // The clock after the hour's systems ran is one hour on (review 3).
    validate_trade_state_at(&rules, &state, now + 1).unwrap();
    state.places[0].trade.jobs[0].stock[beef] = u64::MAX;
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    assert!(validate_trade_state_at(&rules, &decoded, now + 1).is_err());
}

#[test]
fn first_fit_finds_a_valid_run_far_below_the_cap_by_the_exhaustive_oracle() {
    // Carrier order, with each room in (space, weight). Only the first good varies.
    let mut rules = herd_rules();
    let fleet = vehicles(&rules, &["hand_cart", "ox_cart", "covered_wagon"]);
    for (vehicle, (space, weight)) in fleet.iter().zip([(300, 1300), (1000, 1400), (200, 1800)]) {
        let kind = &mut rules.vehicles[vehicle.kind as usize];
        kind.carries_ml = space;
        kind.carries_g = weight;
        kind.water = Some("barge".to_owned());
    }
    // The variable animal is indivisible cargo on water and is assigned before the goods.
    rules
        .expedition
        .animals
        .iter_mut()
        .find(|row| row.animal == "cattle")
        .unwrap()
        .aboard_ml = 2;
    let ids = ["cattle", "oats", "white_fish", "barley"];
    let indexes = ids.map(|id| good(&rules, id));
    for (index, (space, weight)) in
        indexes
            .into_iter()
            .zip([(2, 5), (100, 900), (100, 500), (100, 100)])
    {
        rules.goods[index].volume_ml = space;
        rules.goods[index].weight_g = weight;
    }
    let mut cargo = vec![0; rules.goods.len()];
    cargo[indexes[1]] = 2;
    cargo[indexes[2]] = 1;
    cargo[indexes[3]] = 3;
    let supplies = vec![0; rules.goods.len()];
    let fits = |amount: u128| {
        let mut trial = cargo.clone();
        trial[indexes[0]] = u64::try_from(amount).unwrap();
        assign_leg(&rules, &fleet, 3, &trial, &supplies, Mode::Water).is_some()
    };
    let exhaustive = (0..=335).rev().find(|amount| fits(*amount)).unwrap();
    assert_eq!(exhaustive, 270);
    assert_eq!(swap::max_fitting(335, &fits), exhaustive);
}

#[test]
fn a_pace_one_unit_above_the_dispatch_load_gives_is_refused() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let now = hours(at(10, 5));
    state
        .order_trade(&rules, 0, PEASANT, the_plan(&rules, 30, 5), now)
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    validate_trade_state_at(&rules, &state, now).unwrap();
    let expedition = &mut state.places[0].trade.expeditions[0];
    assert_eq!(expedition.left, now);
    assert_eq!(expedition.supplies, expedition.plan.supplies);
    assert!(expedition.pace_pm < 799);
    expedition.pace_pm += 1;
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let decoded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    assert!(validate_trade_state_at(&rules, &decoded, now).is_err());
}
