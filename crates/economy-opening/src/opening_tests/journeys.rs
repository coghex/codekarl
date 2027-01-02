//! Initial trips, departures, look timing and save continuity.

use super::*;
use ck_economy_consumption::fixtures::settle_the_rest;

#[test]
fn ck477_departures_use_live_noons_and_never_precede_tick_zero() {
    // A one-hour trip first moves at 241; arrival at 01:00 catches noon at 252.
    let market = opening::opening_departure(241, 1).unwrap();
    assert_eq!(market, 252);
    // The one-hour return moves in the departure noon itself, reaching home at 252.
    let round = market + 12 - 240;
    assert_eq!(opening::sampled_departure(240, 400, round), 231);
    assert_eq!(opening::opening_departure(11, 1), Some(12));
    assert_eq!(opening::opening_departure(12, 1), Some(36));
    assert_eq!(opening::opening_departure(11, 2), Some(36));
    assert_eq!(opening::opening_departure(11, 0), None);
    assert_eq!(opening::sampled_departure(0, 999, 100_000), 0);
    assert_eq!(opening::sampled_departure(10, 999, 100_000), 0);
}

/// Orders the trip of `fixtures::expeditions::the_plan` for the peasant at hour `at` and starts it there, as a look would.
fn start_trip(rules: &Rules, state: &mut EconomyState, out: u64, back: u64, now: u64) {
    let plan = expeditions::the_plan(rules, out, back);
    state.order_trade(rules, 0, PEASANT, plan, now).unwrap();
    start_new_job(rules, state, 0, now).unwrap();
}

/// What a state's trade holds that the opening and the unbroken game must agree on.
fn trade_of(state: &EconomyState) -> Vec<u8> {
    let mut bytes = Vec::new();
    for place in &state.places {
        place.trade.encode(&mut bytes).unwrap();
        for pop in &place.pops {
            bytes.extend(pop.stock.iter().flat_map(|units| units.to_le_bytes()));
        }
    }
    bytes
}

#[test]
fn a_trip_put_part_way_out_is_where_the_unbroken_game_would_have_it_at_draws_0_and_999_and_for_a_short_trip()
 {
    let start = hours(at(10, 6));
    // The hour the opening looked in: the hour before the first tick.
    let now = start - 1;
    // Trips of 60 and of 1 outbound hours, over every draw that matters; the first tick is a morning and the span crosses a noon.
    for (out, back) in [(60_u64, 30_u64), (1, 4), (30, 10)] {
        for draw in [0_u64, 1, 250, 500, 999] {
            let mut rules = herd_rules();
            let mut opened = ck_economy_consumption::fixtures::expeditions::two_places(&mut rules);
            start_trip(&rules, &mut opened, out, back, now);
            let moved = advance_opening(&rules, &mut opened.places[0], 1, draw, now)
                .unwrap_or_else(|error| panic!("{out} {draw}: {error}"));
            // The unbroken game: the same trip ordered `moved` hours earlier and ticked through to the hour before the first tick.
            let mut unbroken =
                ck_economy_consumption::fixtures::expeditions::two_places(&mut rules);
            let departed = now - moved;
            start_trip(&rules, &mut unbroken, out, back, departed);
            for hour in departed + 1..=now {
                if hour % 24 == 12 {
                    for trip in &mut unbroken.places[0].trade.expeditions {
                        spoilage::spoil_expedition(&rules, trip).unwrap();
                    }
                }
                clock::tick(&rules, &mut unbroken, date_of(hour));
            }
            assert_eq!(
                trade_of(&opened),
                trade_of(&unbroken),
                "trip of {out} outbound hours at draw {draw} ({moved} hours along)"
            );
            let expedition = expeditions::trip_expedition(&opened);
            assert_eq!(expedition.left, departed);
            if out <= 1 {
                assert_eq!(moved, 0, "a trip of an hour or less starts at 0");
            }
            assert_eq!(expedition.phase, Phase::Outbound, "never at its arrival");
        }
    }
}

#[test]
fn the_first_look_of_a_pop_with_no_job_is_a_last_look_within_the_timer_and_its_next_look_is_in_the_first_30_days()
 {
    let mut rules = rules_with(&["ox_cart"]);
    rules.expedition.looks = true;
    // Nobody has anything to trade for: no trader makes a job.
    let mut state = world(vec![
        empty_home(&rules, "home"),
        empty_home(&rules, "other"),
    ]);
    let handoff = no_imports(&rules, &mut state);
    for item in &mut state.places {
        settle_the_rest(&rules, item, &[]);
    }
    let mut net = Net::default().both("home", "other", 6);
    let report = run_opening(
        &rules,
        &mut state,
        &handoff,
        None,
        start(),
        11,
        &mut net,
        &mut (),
    )
    .unwrap();
    assert_eq!(report.looks.jobs, 0);
    assert_eq!(report.last_looks, 6);
    let mut spread = BTreeSet::new();
    for place in &state.places {
        for look in place.trade.looks.values() {
            assert!(look.last <= start() && look.last > start() - 720);
            assert_eq!(look.rest, None);
            spread.insert(look.last);
        }
    }
    assert!(
        spread.len() > 1,
        "the last looks are spread, not all at one hour"
    );
    // Each is next due 720 hours after its last, within the first 30 days.
    for place in &state.places {
        for look in place.trade.looks.values() {
            let due = look.last + 720;
            assert!(due > start() && due <= start() + 720);
        }
    }
}

/// One game hour as the scheduler runs it with looks on: at noon the economy's daily step first, then the trade hour and the looks.
fn step(rules: &Rules, state: &mut EconomyState, net: &mut Net, hour: u64) {
    let date = date_of(hour);
    if date.hour == 12 {
        let prices: Vec<Vec<u64>> = state
            .places
            .iter()
            .map(|p| p.prices_milli.clone())
            .collect();
        for (place, opening) in state.places.iter_mut().zip(&prices) {
            take_waiting(rules, place, opening).unwrap();
        }
        run_noon_exchange(rules, state, &prices, &BTreeMap::new(), hour).unwrap();
        for place in &mut state.places {
            start_ready(rules, place, &mut state.trade, hour, true).unwrap();
            count_days_away(place);
        }
    }
    if date.hour == 18 {
        for place in &mut state.places {
            feed(rules, place, hour).unwrap();
        }
    }
    run_trade_hour_with_looks(rules, state, date, net, &mut ()).unwrap();
}

#[test]
fn ck477_waiting_and_homeward_openings_resume_identically_after_save() {
    let mut rules = rules_with(&["ox_cart"]);
    rules.expedition.looks = true;
    // This witness needs a large durable trade to reach both historical stages.
    for profile in rules.diet_profiles.values_mut() {
        for entry in ["fish", "white_fish"] {
            if let Some(share) = profile.remove(entry) {
                *profile.entry("cured_fish".into()).or_default() += share;
            }
        }
    }
    // Six hours after noon leaves room for a 12-hour homeward journey to be in flight.
    let first_tick = hours(at(10, 18));
    let mut covered = [false; 2];
    for seed in 0..200 {
        let mut state = world(vec![
            ck_economy_consumption::fixtures::home_place_for_good(
                &rules,
                "home",
                "cured_fish",
                4000,
                4000,
            ),
            ck_economy_consumption::fixtures::dest_place_for_good(
                &rules,
                "dest",
                "cured_fish",
                8000,
                1500,
            ),
        ]);
        let handoff = no_imports(&rules, &mut state);
        let mut network = Net::default().both("home", "dest", 12);
        run_opening(
            &rules,
            &mut state,
            &handoff,
            None,
            first_tick,
            seed,
            &mut network,
            &mut (),
        )
        .unwrap();
        for (index, phase) in [Phase::Waiting, Phase::Homeward].iter().enumerate() {
            if covered[index]
                || !state
                    .places
                    .iter()
                    .flat_map(|p| &p.trade.expeditions)
                    .any(|e| e.phase == *phase)
            {
                continue;
            }
            validate_trade_state_at(&rules, &state, first_tick).unwrap();
            fixtures::save_fixture_prices(&mut state);
            let mut loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
            rehydrate_market_prices(&rules, &mut loaded).unwrap();
            let mut uninterrupted = state.clone();
            let mut first_net = Net::default().both("home", "dest", 12);
            let mut second_net = Net::default().both("home", "dest", 12);
            step(&rules, &mut uninterrupted, &mut first_net, first_tick);
            step(&rules, &mut loaded, &mut second_net, first_tick);
            assert_eq!(
                uninterrupted.to_bytes().unwrap(),
                loaded.to_bytes().unwrap()
            );
            covered[index] = true;
        }
        if covered.into_iter().all(|found| found) {
            break;
        }
    }
    assert_eq!(
        covered,
        [true, true],
        "both opening stages must be exercised"
    );
}

#[test]
fn a_save_before_the_first_tick_advanced_past_the_first_noon_equals_the_unbroken_game_and_every_good_and_hand_counts_once()
 {
    let mut rules = keeping_trade_rules(&["ox_cart"]);
    rules.expedition.looks = true;
    let mut state = trade_world(&rules, true);
    let handoff = no_imports(&rules, &mut state);
    let totals = |state: &EconomyState| {
        let mut goods = vec![0_u64; rules.goods.len()];
        for place in &state.places {
            for pop in &place.pops {
                for (total, units) in goods.iter_mut().zip(&pop.stock) {
                    *total += units;
                }
            }
            for job in &place.trade.jobs {
                for (total, units) in goods.iter_mut().zip(&job.stock) {
                    *total += units;
                }
            }
            for expedition in &place.trade.expeditions {
                for (good, total) in goods.iter_mut().enumerate() {
                    *total += expedition.cargo[good] + expedition.supplies[good];
                }
            }
        }
        goods
    };
    let before = totals(&state);
    let mut net = Net::default().both("home", "dest", 12);
    let report = run_opening(
        &rules,
        &mut state,
        &handoff,
        None,
        start(),
        5,
        &mut net,
        &mut (),
    )
    .unwrap();
    assert!(report.looks.jobs >= 1);
    // Nothing is made or lost by the opening but what it gave and what the hours already travelled ate and wore: goods that are neither
    // food nor wear are counted exactly once, in the stores, a gathering job's stock or an expedition.
    let after = totals(&state);
    for (index, item) in rules.goods.iter().enumerate() {
        let eaten_or_worn = item.kcal > 0 || item.id == "hardwood" || item.id == "hides";
        if !eaten_or_worn {
            assert_eq!(
                after[index],
                before[index] + report.goods[index].0,
                "{} is counted once",
                item.id
            );
        }
    }
    // Hands: nobody is held twice, and no pop holds more than its workers.
    for place in &state.places {
        for pop in 0..place.pops.len() {
            assert!(place.trade.held(pop) <= place.pops[pop].workers);
        }
    }
    validate_trade_state_at(&rules, &state, start()).unwrap();
    // A save before the first tick loads to the same opening and, advanced past the first noon, is the unbroken game.
    fixtures::save_fixture_prices(&mut state);
    let saved = state.to_bytes().unwrap();
    let mut loaded = EconomyState::from_bytes(&saved).unwrap();
    assert_eq!(loaded.to_bytes().unwrap(), saved);
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    validate_trade_state_at(&rules, &loaded, start()).unwrap();
    let mut net_a = Net::default().both("home", "dest", 30);
    let mut net_b = Net::default().both("home", "dest", 30);
    for hour in start()..start() + 30 {
        step(&rules, &mut state, &mut net_a, hour);
        step(&rules, &mut loaded, &mut net_b, hour);
    }
    assert_eq!(state.to_bytes().unwrap(), loaded.to_bytes().unwrap());
}

#[test]
fn ck477_early_scenario_starts_keep_looks_inside_the_calendar() {
    let mut rules = rules_with(&[]);
    rules.expedition.looks = true;
    for hour in [0, 1, 100, rules.expedition.look_hours] {
        let mut state = world(vec![
            empty_home(&rules, "home"),
            empty_home(&rules, "other"),
        ]);
        let handoff = no_imports(&rules, &mut state);
        let mut net = Net::default().both("home", "other", 6);
        run_opening(
            &rules,
            &mut state,
            &handoff,
            None,
            hour,
            11,
            &mut net,
            &mut (),
        )
        .unwrap();
        assert!(
            state
                .places
                .iter()
                .flat_map(|p| p.trade.looks.values())
                .all(|look| look.last <= hour)
        );
        validate_trade_state_at(&rules, &state, hour).unwrap();
    }
}
