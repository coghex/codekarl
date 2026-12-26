//! Periodic and rest looks, vehicle completion and save continuity.

use super::*;

fn quiet_world(rules: &Rules) -> EconomyState {
    // Nobody wants anything the other place has, so a look makes no job and only the clock is seen.
    let mut a = place(rules, 3);
    a.id = "a".to_owned();
    let mut b = place(rules, 3);
    b.id = "b".to_owned();
    for place in [&mut a, &mut b] {
        settle_the_rest(rules, place, &[]);
    }
    world(vec![a, b])
}

#[test]
fn a_trader_looks_again_after_720_hours_and_a_pending_rest_look_after_it_clears() {
    let rules = rules();
    let mut state = quiet_world(&rules);
    let mut ways = Table::default().both("a", "b", vec![fixed(2)], vec![fixed(2)]);
    let start = hours(at(2, 0));
    all_looked(&mut state, start);
    state.places[0]
        .trade
        .looks
        .get_mut(&peasant())
        .unwrap()
        .rest = Some(start + 100);
    // Nothing is due until the rest look's hour, the 720-hour timer's being later.
    for hour in start + 1..start + 100 {
        assert_eq!(
            step(&rules, &mut state, &mut ways, hour).looks,
            0,
            "hour {hour}"
        );
    }
    let rest = step(&rules, &mut state, &mut ways, start + 100);
    assert_eq!((rest.looks, rest.by_rest, rest.by_timer), (1, 1, 0));
    assert_eq!(
        state.places[0].trade.looks[&peasant()],
        Look {
            last: start + 100,
            rest: None,
            rotation: None,
        },
        "a look sets the last look and clears the pending one"
    );
    assert_eq!(
        step(&rules, &mut state, &mut ways, start + 101).looks,
        0,
        "none the hour after"
    );
    // The others' timers fall due 720 hours after their last look.
    let mut seen = 0;
    for hour in start + 102..=start + 720 {
        let report = step(&rules, &mut state, &mut ways, hour);
        if report.looks > 0 {
            assert_eq!(hour, start + 720);
            assert_eq!(report.by_timer, 5, "the five that had not looked since");
            seen += 1;
        }
    }
    assert_eq!(seen, 1);
    // The peasant that looked at start + 100 is due at start + 820.
    assert_eq!(step(&rules, &mut state, &mut ways, start + 819).looks, 0);
    assert_eq!(step(&rules, &mut state, &mut ways, start + 820).by_timer, 1);
}

#[test]
fn a_pop_with_nobody_left_is_not_looked_at_and_keeps_its_look_record() {
    let rules = rules();
    let mut state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let now = hours(at(12, 6));
    let due = Look {
        last: now - 720,
        rest: Some(now),
        rotation: None,
    };
    // In one place the emptied slot has never looked, in the other its timer and its rest are due.
    for place in &mut state.places {
        leave_nobody(place, PEASANT);
    }
    state.places[1].trade.looks.insert(peasant(), due);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    let report = look(&rules, &mut state, &mut ways, at(12, 6));
    assert_eq!(state.places[0].trade.looks.get(&peasant()), None);
    assert_eq!(state.places[1].trade.looks[&peasant()], due);
    assert_eq!((report.looks, report.by_first), (4, 4), "the living pops'");
    for place in &state.places {
        assert!(place.trade.jobs.iter().all(|job| job.pop != peasant()));
    }
    // The opening's first looks pass the emptied slots over too, whatever the order holds.
    for place in &mut state.places {
        place.trade.looks.clear();
    }
    let order: Vec<(usize, usize)> = (0..2)
        .flat_map(|place| [PEASANT, THIRD, CLERGY].map(|pop| (place, pop)))
        .collect();
    let mut seen = LookReport::default();
    let opened = choose::run_first_looks(
        &rules,
        &mut state,
        now,
        now + 1,
        &order,
        &mut ways,
        &mut seen,
    )
    .unwrap();
    assert_eq!((seen.looks, opened.order.len()), (4, 4), "at the opening");
    assert!(opened.idle.iter().all(|&(_, slot)| slot != peasant()));
    for place in &state.places {
        assert_eq!(place.trade.looks.get(&peasant()), None);
    }
}

#[test]
fn an_early_timer_look_clears_the_rest_look_and_coincident_triggers_make_one_look() {
    let rules = rules_with(&["hand_cart"]);
    let mut state = quiet_world(&rules);
    let mut ways = Table::default().both("a", "b", vec![fixed(2)], vec![fixed(2)]);
    let now = hours(at(12, 6));
    all_looked(&mut state, now);
    // The timer and the rest fall due in the same hour: one look, counted under both.
    state.places[0].trade.looks.insert(
        peasant(),
        Look {
            last: now - 720,
            rest: Some(now),
            rotation: None,
        },
    );
    let report = step(&rules, &mut state, &mut ways, now);
    assert_eq!((report.looks, report.by_timer, report.by_rest), (1, 1, 1));
    assert_eq!(state.places[0].trade.looks[&peasant()].rest, None);
    // The timer comes first, with the rest look still seven hours away: the look clears it, so nothing is due then.
    state.places[0].trade.looks.insert(
        peasant(),
        Look {
            last: now + 1 - 720,
            rest: Some(now + 8),
            rotation: None,
        },
    );
    assert_eq!(step(&rules, &mut state, &mut ways, now + 1).by_timer, 1);
    assert_eq!(state.places[0].trade.looks[&peasant()].rest, None);
    for hour in now + 2..now + 12 {
        assert_eq!(
            step(&rules, &mut state, &mut ways, hour).looks,
            0,
            "hour {hour}"
        );
    }
}

#[test]
fn a_return_at_hour_100_gives_one_look_at_112_and_none_at_113_and_an_early_look_clears_it() {
    // A real trip, home in the hour it was expected, and the look that follows the rest.
    let mut rules = herd_rules();
    let mut state = expedition_tests::two_places(&mut rules);
    rules.expedition.looks = true;
    let mut ways = Table::default();
    let made = hours(at(10, 5));
    state
        .order_trade(
            &rules,
            0,
            PEASANT,
            expedition_tests::the_plan(&rules, 6, 5),
            made,
        )
        .unwrap();
    all_looked(&mut state, made - 1);
    let mut home_at = None;
    for hour in made..made + 200 {
        let report = step(&rules, &mut state, &mut ways, hour);
        if let Some(rest) = state.places[0].trade.looks[&peasant()].rest {
            home_at.get_or_insert((hour, rest));
        }
        if let Some((back, rest)) = home_at {
            assert_eq!(
                rest,
                back + 12,
                "the rest look is pending at the hour it unloaded plus 12"
            );
            if hour < rest {
                assert_eq!(report.looks, 0, "hour {hour}");
            } else if hour == rest {
                assert_eq!((report.looks, report.by_rest), (1, 1));
            } else if hour == rest + 1 {
                assert_eq!(report.looks, 0, "none at 113");
                return;
            }
        }
    }
    panic!("the trip never came home");
}

#[test]
fn a_look_builds_the_vehicle_a_trip_needs_when_the_year_pays_and_looks_again_when_it_is_built() {
    let mut rules = rules_with(&["hand_cart"]);
    // Food so heavy that nothing is carried on foot.
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 15_000;
        }
    }
    let mut home = home_place(&rules, "home", 40, 40);
    home.trade.vehicles.clear();
    // Two hardwood for the cart, in the peasant's store.
    home.pops[PEASANT].stock[good(&rules, "hardwood")] += 2;
    let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    let made = hours(at(10, 2));
    let report = step(&rules, &mut state, &mut ways, made);
    // The monks at dest want a cart too, to fetch barley.
    assert_eq!(report.builds, 2, "{report:?}");
    let job = &state.places[0].trade.jobs[0];
    let JobKind::Build { trip, .. } = &job.kind else {
        panic!("a build");
    };
    assert_eq!(
        trip.as_ref().unwrap().destination,
        1,
        "built for the trip to dest"
    );
    // A rest look pending when the build is done is cleared by the look that follows it (rule 16).
    state.places[0]
        .trade
        .looks
        .get_mut(&peasant())
        .unwrap()
        .rest = Some(made + 100);
    // Four hours later both vehicles are done and their traders look at once, deciding afresh.
    let mut report = LookReport::default();
    for hour in made + 1..=made + 4 {
        report = step(&rules, &mut state, &mut ways, hour);
    }
    assert_eq!(report.by_build, 2, "{report:?}");
    assert_eq!(state.places[0].trade.vehicles.len(), 1);
    assert_eq!(
        state.places[0].trade.looks[&peasant()],
        Look {
            last: made + 4,
            rest: None,
            rotation: None,
        },
        "the look at the hour it was built, which cleared the pending rest look"
    );
    assert!(
        state.places[0]
            .trade
            .jobs
            .iter()
            .any(|job| matches!(job.kind, JobKind::Trade { .. }))
            || !state.places[0].trade.expeditions.is_empty(),
        "and the trip is made now it has the cart"
    );
}

#[test]
fn nothing_looks_when_the_rules_have_looks_off_and_a_save_holds_the_clocks() {
    let mut rules = rules();
    let mut state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    rules.expedition.looks = false;
    let report = look(&rules, &mut state, &mut ways, at(10, 2));
    assert_eq!(report, LookReport::default());
    assert!(
        state
            .places
            .iter()
            .all(|place| place.trade.looks.is_empty())
    );
    assert!(ways.asked.is_empty());
    // With looks on, the clocks are in the saved state and come back whole.
    rules.expedition.looks = true;
    look(&rules, &mut state, &mut ways, at(10, 2));
    state.places[0].trade.looks.insert(
        peasant(),
        Look {
            last: 5,
            rest: Some(9),
            rotation: None,
        },
    );
    fixtures::save_fixture_prices(&mut state);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded, state);
    validate_trade_state_at(&rules, &loaded, hours(at(10, 3))).unwrap();
    // A look of a pop that does not exist, or one that has not happened yet, is refused.
    let mut bad = state.clone();
    bad.places[0].trade.looks.insert(
        99,
        Look {
            last: 5,
            rest: None,
            rotation: None,
        },
    );
    assert!(validate_trade_state_at(&rules, &bad, hours(at(10, 3))).is_err());
    let mut bad = state.clone();
    bad.places[0].trade.looks.insert(
        peasant(),
        Look {
            last: hours(at(10, 3)) + 1,
            rest: None,
            rotation: None,
        },
    );
    assert!(validate_trade_state_at(&rules, &bad, hours(at(10, 3))).is_err());
}

#[test]
fn a_game_saved_between_a_look_and_the_next_noon_goes_on_as_the_unbroken_game_would() {
    let rules = rules();
    let mut unbroken = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    let start = hours(at(10, 2));
    step(&rules, &mut unbroken, &mut ways, start);
    for hour in start + 1..start + 5 {
        step(&rules, &mut unbroken, &mut ways, hour);
    }
    fixtures::save_fixture_prices(&mut unbroken);
    let mut bytes = Vec::new();
    unbroken.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded, unbroken);
    let mut ways_loaded = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    // Through the noons, then the payday of the 1st of April and its noon, which the looks' state must go through as well.
    let april = Date {
        month: 4,
        day: 1,
        ..at(1, 12)
    };
    let payday = hours(april);
    for hour in start + 5..payday {
        step(&rules, &mut unbroken, &mut ways, hour);
        step(&rules, &mut loaded, &mut ways_loaded, hour);
        assert_eq!(loaded, unbroken, "hour {hour}");
    }
    for game in [&mut unbroken, &mut loaded] {
        run_daily_economy(&rules, game, april).unwrap();
    }
    let mut report = [LookReport::default(), LookReport::default()];
    run_trade_hour_with_looks(&rules, &mut unbroken, april, &mut ways, &mut report[0]).unwrap();
    run_trade_hour_with_looks(&rules, &mut loaded, april, &mut ways_loaded, &mut report[1])
        .unwrap();
    assert_eq!(loaded, unbroken, "the payday and its noon");
    assert_eq!(report[0], report[1]);
}
