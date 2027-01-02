//! Opening trips, market history and first live hours.

use super::*;
use ck_economy_trade::TradeOrders as _;

use crate::{feed, run_trade_hour, run_trade_hour_with_looks, start_new_job, take_waiting};

use crate::fixtures::{PEASANT, herd_rules};

#[test]
fn ck477_synthetic_presence_does_not_escape_the_opening_market() {
    let mut rules = herd_rules();
    let mut state = ck_economy_consumption::fixtures::expeditions::two_places(&mut rules);
    let market = &mut state.places[1].market;
    market.enter(0, 1000);
    market.0.get_mut(&0).unwrap().present_today = true;
    let saved = opening_presence(&state);
    let market = &mut state.places[1].market;
    market.0.get_mut(&0).unwrap().present_today = false;
    market.enter(1, 2000);
    market.0.get_mut(&1).unwrap().present_today = true;
    restore_opening_presence(&mut state, saved);
    assert!(state.places[1].market.0[&0].present_today);
    assert!(!state.places[1].market.0[&1].present_today);
    assert_eq!(state.places[1].market.0[&1].price_milli, 2000);
}

#[test]
fn ck477_placed_trip_at_tick_zero_has_no_history_or_attendance() {
    let mut rules = herd_rules();
    let mut state = ck_economy_consumption::fixtures::expeditions::two_places(&mut rules);
    let plan = crate::fixtures::expeditions::the_plan(&rules, 1, 1);
    state.order_trade(&rules, 0, PEASANT, plan, 0).unwrap();
    start_new_job(&rules, &mut state, 0, 0).unwrap();
    let mut report = FirstLooks {
        started: vec![(0, 1, 0)],
        ..FirstLooks::default()
    };
    let visitors = place_outbound_histories(&rules, &mut state, 0, 91, &mut report).unwrap();
    let trip = &state.places[0].trade.expeditions[0];
    assert_eq!(trip.left, 0);
    assert_eq!(trip.phase, Phase::Outbound);
    assert_eq!(report.started[0].2, 0);
    assert!(visitors.is_empty());
    assert!(state.places[0].trade.days_away.is_empty());
    assert!(state.places[0].trade.worked_days_millionths.is_empty());
    crate::validate_trade_state_at(&rules, &state, 0).unwrap();
}

#[test]
fn ck477_zero_offset_waits_for_the_next_hour_and_loads_at_both_clocks() {
    use ck_sim::Canonical;

    for start in [0, 240, 252] {
        let mut rules = herd_rules();
        let mut state = ck_economy_consumption::fixtures::expeditions::two_places(&mut rules);
        let plan = crate::fixtures::expeditions::the_plan(&rules, 10, 10);
        state.order_trade(&rules, 0, PEASANT, plan, start).unwrap();
        start_new_job(&rules, &mut state, 0, start).unwrap();
        let slot = u32::try_from(PEASANT).unwrap();
        let seed = (0..100_000)
            .find(|seed| draw(*seed, "home", slot, "opening-start", &[], 1000) == 0)
            .unwrap();
        let mut report = FirstLooks {
            started: vec![(0, 1, 0)],
            ..FirstLooks::default()
        };
        place_outbound_histories(&rules, &mut state, start, seed, &mut report).unwrap();
        let initial = state.places[0].trade.expeditions[0].clone();
        assert_eq!(initial.left, start);
        for now in start..start + 2 {
            let date = ck_sim::GameTime::from_hours(now).date().unwrap();
            if date.hour == 18 {
                feed(&rules, &mut state.places[0], now).unwrap();
                assert!(state.places[0].trade.expeditions[0].fed.is_none());
            }
            run_trade_hour(&rules, &mut state, date).unwrap();
            crate::validate_trade_state_at(&rules, &state, now + 1).unwrap();
            let bytes = state.to_bytes().unwrap();
            let loaded = EconomyState::from_bytes(&bytes).unwrap();
            crate::validate_trade_state_at(&rules, &loaded, now + 1).unwrap();
            assert_eq!(loaded.to_bytes().unwrap(), bytes);
            if now == start {
                assert_eq!(state.places[0].trade.expeditions[0].done, initial.done);
            } else {
                assert_ne!(state.places[0].trade.expeditions[0].done, initial.done);
            }
        }
    }
}

#[test]
fn ck477_departure_at_first_noon_uses_the_real_market() {
    let start = 252;
    let mut rules = herd_rules();
    let mut state = ck_economy_consumption::fixtures::expeditions::two_places(&mut rules);
    let plan = crate::fixtures::expeditions::the_plan(&rules, 1, 5);
    state
        .order_trade(&rules, 0, PEASANT, plan, start - 1)
        .unwrap();
    start_new_job(&rules, &mut state, 0, start - 1).unwrap();
    let trip = &state.places[0].trade.expeditions[0];
    let (_, _, home) =
        expedition::plan_ticks(&rules, &trip.vehicles, trip.people(), &trip.plan, start + 1)
            .unwrap();
    let round = home + rules.expedition.rest_hours - start;
    let slot = u32::try_from(PEASANT).unwrap();
    let seed = (0..100_000)
        .find(|seed| {
            let f = draw(*seed, "home", slot, "opening-start", &[], 1000);
            sampled_departure(start, f, round) == start - 4
        })
        .unwrap();
    let mut report = FirstLooks {
        started: vec![(0, 1, 0)],
        ..FirstLooks::default()
    };
    let visits = place_outbound_histories(&rules, &mut state, start, seed, &mut report).unwrap();
    assert!(
        visits.is_empty(),
        "a departure at S is not a historical market"
    );
    let trip = &state.places[0].trade.expeditions[0];
    assert_eq!(trip.phase, Phase::Waiting);
    assert_eq!(
        opening_departure(trip.arrived.unwrap(), trip.plan.market_days),
        Some(start)
    );
    assert!(!trip.traded);
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect();
    for (place, opening) in state.places.iter_mut().zip(&prices) {
        take_waiting(&rules, place, opening).unwrap();
    }
    let outcome =
        crate::run_noon_market_traced(&rules, &mut state, &prices, &BTreeMap::new(), start, None)
            .unwrap();
    assert!(
        outcome.trace.iter().any(|fill| matches!(
            fill.buyer,
            crate::ParticipantKind::Caravan {
                expedition_number: 1,
                ..
            }
        ) || matches!(
            fill.seller,
            crate::ParticipantKind::Caravan {
                expedition_number: 1,
                ..
            }
        )),
        "the first real noon included the placed caravan"
    );
}

#[test]
fn ck477_return_due_at_start_unloads_on_the_first_live_hour() {
    let start = 240;
    let mut rules = herd_rules();
    let mut state = ck_economy_consumption::fixtures::expeditions::two_places(&mut rules);
    let plan = crate::fixtures::expeditions::the_plan(&rules, 1, 13);
    state
        .order_trade(&rules, 0, PEASANT, plan, start - 1)
        .unwrap();
    start_new_job(&rules, &mut state, 0, start - 1).unwrap();
    let trip = &state.places[0].trade.expeditions[0];
    let (_, _, home) =
        expedition::plan_ticks(&rules, &trip.vehicles, trip.people(), &trip.plan, start + 1)
            .unwrap();
    let round = home + rules.expedition.rest_hours - start;
    let slot = u32::try_from(PEASANT).unwrap();
    let seed = (0..100_000)
        .find(|seed| {
            let f = draw(*seed, "home", slot, "opening-start", &[], 1000);
            sampled_departure(start, f, round) == 220
        })
        .unwrap();
    let mut report = FirstLooks {
        started: vec![(0, 1, 0)],
        ..FirstLooks::default()
    };
    let visits = place_outbound_histories(&rules, &mut state, start, seed, &mut report).unwrap();
    assert_eq!(visits.len(), 1);
    assert_eq!(visits[0].departure, 228);
    let network = crate::opening_tests::Net::default();
    play_opening_market(&rules, &mut state, start, &network, &visits).unwrap();
    assert_eq!(state.places[0].trade.expeditions[0].phase, Phase::Homeward);
    let before = state.places[0].pops[PEASANT].stock.clone();
    run_trade_hour(
        &rules,
        &mut state,
        ck_sim::GameTime::from_hours(start).date().unwrap(),
    )
    .unwrap();
    assert!(state.places[0].trade.expeditions.is_empty());
    assert_ne!(
        state.places[0].pops[PEASANT].stock, before,
        "the returned cargo was unloaded"
    );
    assert_eq!(
        state.places[0].trade.looks[&slot].rest,
        Some(start + rules.expedition.rest_hours)
    );
}

#[test]
fn ck477_historical_return_with_expired_rest_looks_in_first_live_hour() {
    let start = 240;
    let mut rules = herd_rules();
    rules.expedition.looks = true;
    rules.expedition.rest_hours = 4;
    let mut state = ck_economy_consumption::fixtures::expeditions::two_places(&mut rules);
    let plan = crate::fixtures::expeditions::the_plan(&rules, 1, 1);
    state
        .order_trade(&rules, 0, PEASANT, plan, start - 1)
        .unwrap();
    start_new_job(&rules, &mut state, 0, start - 1).unwrap();
    let trip = &state.places[0].trade.expeditions[0];
    let (_, _, home) =
        expedition::plan_ticks(&rules, &trip.vehicles, trip.people(), &trip.plan, start + 1)
            .unwrap();
    let round = home + rules.expedition.rest_hours - start;
    let slot = u32::try_from(PEASANT).unwrap();
    let seed = (0..100_000)
        .find(|seed| {
            let f = draw(*seed, "home", slot, "opening-start", &[], 1000);
            sampled_departure(start, f, round) == 225
        })
        .unwrap();
    let mut first = FirstLooks {
        started: vec![(0, 1, 0)],
        ..FirstLooks::default()
    };
    let visitors = place_outbound_histories(&rules, &mut state, start, seed, &mut first).unwrap();
    assert_eq!(visitors[0].departure, 228);
    let mut network = crate::opening_tests::Net::default();
    play_opening_market(&rules, &mut state, start, &network, &visitors).unwrap();
    assert!(state.places[0].trade.expeditions.is_empty());
    assert_eq!(state.places[0].trade.looks[&slot].rest, Some(start));
    let mut report = crate::LookReport::default();
    run_trade_hour_with_looks(
        &rules,
        &mut state,
        ck_sim::GameTime::from_hours(start).date().unwrap(),
        &mut network,
        &mut report,
    )
    .unwrap();
    assert!(
        report.by_rest > 0,
        "the expired historical rest triggers a real look"
    );
    assert_eq!(state.places[0].trade.looks[&slot].last, start);
    assert_eq!(state.places[0].trade.looks[&slot].rest, None);
}

#[test]
fn ck477_history_stages_only_a_departure_before_the_first_tick() {
    for (low, high, should_stage) in [(180, 220, false), (880, 920, true)] {
        let mut rules = herd_rules();
        let mut state = ck_economy_consumption::fixtures::expeditions::two_places(&mut rules);
        let plan = crate::fixtures::expeditions::the_plan(&rules, 1, 1);
        state.order_trade(&rules, 0, PEASANT, plan, 239).unwrap();
        start_new_job(&rules, &mut state, 0, 239).unwrap();
        let slot = u32::try_from(PEASANT).unwrap();
        let seed = (0..10_000)
            .find(|seed| {
                (low..high).contains(&draw(*seed, "home", slot, "opening-start", &[], 1000))
            })
            .unwrap();
        let mut report = FirstLooks {
            started: vec![(0, 1, 0)],
            ..FirstLooks::default()
        };
        let visits = place_outbound_histories(&rules, &mut state, 240, seed, &mut report).unwrap();
        assert_eq!(!visits.is_empty(), should_stage);
        let trip = &state.places[0].trade.expeditions[0];
        assert_eq!(trip.phase, Phase::Waiting);
        assert!(!trip.traded);
        assert!(state.places[0].trade.days_away.is_empty());
        assert!(state.places[0].trade.worked_days_millionths.is_empty());
        if should_stage {
            assert_eq!(visits[0].departure, 228);
        } else {
            crate::validate_trade_state_at(&rules, &state, 240).unwrap();
        }
    }
}

#[test]
fn ck477_reviewers_one_hour_trip_leaves_at_tick_231() {
    let mut rules = herd_rules();
    let mut state = ck_economy_consumption::fixtures::expeditions::two_places(&mut rules);
    let plan = crate::fixtures::expeditions::the_plan(&rules, 1, 1);
    state.order_trade(&rules, 0, PEASANT, plan, 239).unwrap();
    start_new_job(&rules, &mut state, 0, 239).unwrap();
    let slot = u32::try_from(PEASANT).unwrap();
    let seed = (0..100_000)
        .find(|seed| draw(*seed, "home", slot, "opening-start", &[], 1000) == 400)
        .unwrap();
    let mut report = FirstLooks {
        started: vec![(0, 1, 0)],
        ..FirstLooks::default()
    };
    let visitors = place_outbound_histories(&rules, &mut state, 240, seed, &mut report).unwrap();
    let trip = &state.places[0].trade.expeditions[0];
    assert_eq!(trip.left, 231);
    assert_eq!(trip.arrived, Some(232));
    assert_eq!(trip.phase, Phase::Waiting);
    assert!(!trip.traded);
    assert!(visitors.is_empty());
    crate::validate_trade_state_at(&rules, &state, 240).unwrap();
}

#[test]
fn ck477_a_history_crossing_a_month_records_no_prestart_days_away() {
    let mut rules = herd_rules();
    let mut state = ck_economy_consumption::fixtures::expeditions::two_places(&mut rules);
    let start = crate::fixtures::expeditions::hours(crate::fixtures::expeditions::at(10, 6));
    let plan = crate::fixtures::expeditions::the_plan(&rules, 1000, 1);
    state
        .order_trade(&rules, 0, PEASANT, plan, start - 1)
        .unwrap();
    start_new_job(&rules, &mut state, 0, start - 1).unwrap();
    let slot = u32::try_from(PEASANT).unwrap();
    let seed = (0..10_000)
        .find(|seed| draw(*seed, "home", slot, "opening-start", &[], 1000) >= 950)
        .unwrap();
    let mut report = FirstLooks {
        started: vec![(0, 1, 0)],
        ..FirstLooks::default()
    };
    let visitors = place_outbound_histories(&rules, &mut state, start, seed, &mut report).unwrap();
    assert!(visitors.is_empty());
    let trip = &state.places[0].trade.expeditions[0];
    let left = ck_sim::GameTime::from_hours(trip.left).date().unwrap();
    assert_ne!(left.month, 3, "the sampled history crosses 1 March");
    assert_eq!(trip.phase, Phase::Outbound);
    assert!(state.places[0].trade.days_away.is_empty());
    assert!(state.places[0].trade.worked_days_millionths.is_empty());
    crate::validate_trade_state_at(&rules, &state, start).unwrap();
}
