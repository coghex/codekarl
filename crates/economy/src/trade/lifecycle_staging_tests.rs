//! Ordered hourly staging compared with the accepted serial transaction.

use super::*;
use crate::expedition_tests::{at, hours, the_plan, two_places};
use crate::swap_tests::{PEASANT, add_building, good, herd_rules, own, place};

fn accepted_run(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    quality: Option<&BTreeMap<String, crate::FarmlandQuality>>,
) -> Result<Vec<(usize, u32)>, DataError> {
    if state
        .places
        .iter()
        .any(|place| place.prices_milli.len() != rules.goods.len())
    {
        let mut next = state.clone();
        crate::rehydrate_market_prices(rules, &mut next)?;
        let result = accepted_run(rules, &mut next, date, quality)?;
        *state = next;
        return Ok(result);
    }
    let now = GameTime::from_date(date)
        .map_err(|_| missing_data("trade.hour".to_owned(), "the date is outside the calendar"))?
        .hours();
    let mut counters = state.trade.clone();
    let mut interval = state.supper.clone();
    let mut worked = Vec::new();
    let mut built = Vec::new();
    for (index, original) in state.places.iter().enumerate() {
        if original.trade.jobs.is_empty() && original.trade.expeditions.is_empty() {
            continue;
        }
        let mut place = original.clone();
        let locks = crate::contracts::PlaceEstateLocks::snapshot(original, &state.contracts)
            .ok_or_else(|| missing_data("trade.estate".into(), "invalid estate locks"))?;
        for pop in hour_of_place(
            rules,
            &mut place,
            &mut counters,
            date,
            now,
            quality
                .and_then(|q| q.get(&original.id))
                .unwrap_or(&crate::FarmlandQuality::uniform(1000)),
            &locks,
            &mut interval,
        )? {
            built.push((index, pop));
        }
        worked.push((index, place));
    }
    state.trade = counters;
    state.supper = interval;
    for (index, place) in worked {
        state.places[index] = place;
    }
    Ok(built)
}

fn building_place(rules: &Rules) -> PlaceState {
    let mut builder = place(rules, 3);
    builder.id = "build-only".into();
    for (index, pop) in builder.pops.iter_mut().enumerate() {
        pop.workers = u64::from(index == PEASANT);
        pop.dependents = 0;
    }
    let farm = add_building(rules, &mut builder, "farm", 0);
    own(&mut builder, farm, PEASANT, 1);
    builder.buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 6000);
    builder.buildings[farm].method_levels[0] = 1;
    crate::tests::sync_levels(rules, &mut builder.buildings[farm]);
    builder.buildings[farm].levels = 1;
    builder.pops[PEASANT].stock[good(rules, "hardwood")] = 6;
    crate::tests::prepare_test_people(&mut builder);
    builder
}

fn sparse_world() -> (Rules, EconomyState) {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let mut mixed = state.places[0].clone();
    mixed.id = "mixed".into();
    mixed.trade.vehicles[0].number = 2;
    mixed.pops[PEASANT].stock[good(&rules, "hardwood")] += 2;
    state.trade.vehicles = 2;
    let mut idle = place(&rules, 3);
    idle.id = "idle".into();
    state.places.extend([building_place(&rules), idle, mixed]);
    let mut serial = 1;
    for place in &mut state.places {
        for pop in &mut place.pops {
            pop.id = ck_sim::pop_id(serial);
            serial += 1;
        }
    }
    state.next_pop_serial = serial;
    crate::fixtures::seed_planning_cells(&mut state);
    let start = at(10, 8);
    for (index, vehicle) in [(0, 1), (4, 2)] {
        let mut plan = the_plan(&rules, 18, 18);
        plan.vehicles = vec![vehicle];
        state
            .order_trade(&rules, index, PEASANT, plan, hours(start))
            .unwrap();
    }
    for index in [2, 2, 4] {
        state
            .order_build(&rules, index, PEASANT, "hand_cart", hours(start))
            .unwrap();
    }
    accepted_run(&rules, &mut state, start, None).unwrap();
    assert!(state.places[0].trade.jobs.is_empty());
    assert_eq!(state.places[0].trade.expeditions.len(), 1);
    assert!(state.places[1].trade.jobs.is_empty() && state.places[1].trade.expeditions.is_empty());
    assert_eq!(state.places[2].trade.jobs.len(), 2);
    assert!(state.places[2].trade.jobs[0].hands.is_some());
    assert!(state.places[2].trade.jobs[1].waiting());
    assert!(state.places[2].trade.expeditions.is_empty());
    assert!(state.places[3].trade.jobs.is_empty() && state.places[3].trade.expeditions.is_empty());
    assert_eq!(state.places[4].trade.expeditions.len(), 1);
    assert!(state.places[4].trade.jobs[0].hands.is_some());
    // A given-up third job still holds goods. Return them during the later
    // noon hour, when the pending supper must record that movement.
    (rules, state)
}

fn add_given_up(rules: &Rules, state: &mut EconomyState, date: Date) {
    state
        .order_build(rules, 2, PEASANT, "hand_cart", hours(date))
        .unwrap();
    let job = state.places[2].trade.jobs.last_mut().unwrap();
    assert!(job.stock.iter().any(|&units| units > 0));
    job.given_up = Some(hours(date));
}

fn pending_noon(rules: &Rules, state: &mut EconomyState, date: Date) {
    let noon = hours(date);
    state.supper.opened_at = Some(noon);
    state.supper.pending = Some(crate::supper_state::PendingSupper {
        noon,
        places: state
            .places
            .iter()
            .map(|place| {
                (
                    place.id.clone(),
                    crate::supper_state::SupperPlace {
                        prices: place.prices_milli.clone(),
                        allowances: BTreeMap::new(),
                        stage: None,
                        noon_close: Vec::new(),
                        noon_pantry: Vec::new(),
                        pantry_returned: vec![0; rules.goods.len()],
                        pantry_left: vec![0; rules.goods.len()],
                        entered: BTreeMap::new(),
                        left: BTreeMap::new(),
                    },
                )
            })
            .collect(),
    });
    for place in &mut state.places {
        crate::trade::count_days_away(place);
    }
    state.supper.finish_noon(rules, &state.places).unwrap();
}

#[test]
fn ck632_sparse_hour_and_noon_match_ordered_serial_control() {
    let (rules, initial) = sparse_world();
    let quality = BTreeMap::from([("build-only".into(), crate::FarmlandQuality::uniform(825))]);
    for threads in [1, 8] {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                let mut control = initial.clone();
                let mut actual = initial.clone();
                for hour in 9..=12 {
                    let date = at(10, hour);
                    if hour == 12 {
                        for state in [&mut control, &mut actual] {
                            add_given_up(&rules, state, date);
                            pending_noon(&rules, state, date);
                        }
                    }
                    let expected =
                        accepted_run(&rules, &mut control, date, Some(&quality)).unwrap();
                    let built = run_hour(&rules, &mut actual, date, Some(&quality)).unwrap();
                    assert_eq!(built, expected);
                    assert_eq!(actual, control);
                    if hour < 12 {
                        assert!(built.is_empty());
                    } else {
                        assert_eq!(
                            built,
                            [
                                (2, u32::try_from(PEASANT).unwrap()),
                                (4, u32::try_from(PEASANT).unwrap())
                            ]
                        );
                        assert_eq!(actual.places[2].trade.vehicles.last().unwrap().number, 3);
                        assert_eq!(actual.places[4].trade.vehicles.last().unwrap().number, 4);
                        assert!(actual.places[2].trade.jobs[0].hands.is_some());
                        assert_eq!(
                            actual.places[2]
                                .trade
                                .days_away
                                .get(&(0, u32::try_from(PEASANT).unwrap())),
                            Some(&1)
                        );
                        let pending = actual.supper.pending.as_ref().unwrap();
                        assert!(
                            pending.places["build-only"].entered["given-up job goods returned"]
                                .iter()
                                .any(|&n| n > 0)
                        );
                    }
                }
            });
    }
}

#[test]
fn ck632_zero_singleton_and_price_rehydration() {
    let (rules, initial) = sparse_world();
    let date = at(10, 9);
    for active in [false, true] {
        for rehydrate in [false, true] {
            let mut source = initial.clone();
            for (index, place) in source.places.iter_mut().enumerate() {
                if !active || index != 2 {
                    place.trade.jobs.clear();
                    place.trade.expeditions.clear();
                }
            }
            if rehydrate {
                source.places[1].prices_milli.clear();
            }
            let mut control = source.clone();
            let expected = accepted_run(&rules, &mut control, date, None).unwrap();
            for threads in [1, 8] {
                let mut actual = source.clone();
                let result = rayon::ThreadPoolBuilder::new()
                    .num_threads(threads)
                    .build()
                    .unwrap()
                    .install(|| run_hour(&rules, &mut actual, date, None))
                    .unwrap();
                assert_eq!(result, expected);
                assert_eq!(actual, control);
            }
        }
    }
}

fn later_bad_active(mut state: EconomyState) -> EconomyState {
    // Keep exactly three active places, two with builds due before the last
    // one fails its distinct estate reservation check.
    state.places[0].trade.expeditions.clear();
    let mut bad = state.places[2].clone();
    bad.id = "bad-lock".into();
    for job in &mut bad.trade.jobs {
        state.trade.jobs += 1;
        job.number = state.trade.jobs;
    }
    for pop in &mut bad.pops {
        pop.id = ck_sim::pop_id(state.next_pop_serial);
        state.next_pop_serial += 1;
    }
    let place_id = bad.id.clone();
    state.places.push(bad);
    for (pop, quantity) in [(1000, u64::MAX), (1001, 1)] {
        state.contracts.estates.insert(
            pop,
            crate::contracts::EstateHold {
                pop,
                place: place_id.clone(),
                buildings: BTreeMap::from([(
                    0,
                    BTreeMap::from([(crate::contracts::Resource::Good(0), quantity)]),
                )]),
                ..crate::contracts::EstateHold::default()
            },
        );
    }
    state
}

#[test]
fn ck632_later_vehicle_exhaustion_wins_and_rolls_back() {
    let (rules, initial) = sparse_world();
    let date = at(10, 12);
    let mut source = later_bad_active(initial);
    source.trade.vehicles = u64::MAX - 1;
    let first = &source.places[2];
    let mut work = first.clone();
    let mut counters = source.trade.clone();
    let locks = crate::contracts::PlaceEstateLocks::snapshot(first, &source.contracts).unwrap();
    let built = hour_of_place(
        &rules,
        &mut work,
        &mut counters,
        date,
        hours(date),
        &crate::FarmlandQuality::uniform(1000),
        &locks,
        &mut source.supper.clone(),
    )
    .unwrap();
    assert_eq!(built, [u32::try_from(PEASANT).unwrap()]);
    assert_eq!(counters.vehicles, u64::MAX);
    assert_ne!(work, *first);

    for (vehicles, entry) in [(u64::MAX - 1, "trade.vehicles"), (10, "trade.estate")] {
        source.trade.vehicles = vehicles;
        let mut control = source.clone();
        let expected = accepted_run(&rules, &mut control, date, None).unwrap_err();
        assert_eq!(expected.entry, entry);
        assert_eq!(control, source);
        for threads in [1, 8] {
            let mut actual = source.clone();
            let error = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap()
                .install(|| run_hour(&rules, &mut actual, date, None))
                .unwrap_err();
            assert_eq!(error, expected);
            assert_eq!(actual, source);
        }
    }
}
