//! Ordered equivalence and error precedence for the independent household jobs.

use super::*;
use crate::{fixtures, run_supper, swap_tests};
use std::sync::Arc;

#[path = "daily_consumption_transaction_tests.rs"]
mod transaction_tests;

#[path = "perf_wave1_batch19_tests.rs"]
mod batch19_parity_tests;

const DATE: Date = Date {
    year: 768,
    month: 10,
    day: 2,
    hour: 12,
};

fn world(rules: &Rules) -> EconomyState {
    let oats = fixtures::good(rules, "oats");
    let mut places = Vec::new();
    for (index, id) in ["zeta", "alpha", "middle"].into_iter().enumerate() {
        let mut place = fixtures::place(rules, if index == 0 { 2 } else { 1 });
        place.id = id.into();
        for (slot, pop) in place.pops.iter_mut().enumerate() {
            pop.id = ck_sim::pop_id((index * 2 + slot + 1) as u64);
            pop.kind = "peasant".into();
            if index > 0 {
                pop.stock[oats] = 5 + index as u64;
            }
        }
        if index == 0 {
            let house = swap_tests::storehouse(rules, &mut place);
            let building = &mut place.buildings[house];
            building.paused_owners = BTreeMap::from([(0, 500), (1, 500)]);
            building.stock[oats] = 12;
            building.storehouse_accounts.as_mut().unwrap().communal[oats] = 12;
        }
        places.push(place);
    }
    EconomyState {
        places,
        next_pop_serial: 7,
        ..EconomyState::default()
    }
}

fn prices(state: &EconomyState) -> Vec<Vec<u64>> {
    state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect()
}

fn inputs<'a>(
    rules: &'a Rules,
    state: &'a EconomyState,
    prices: &'a [Vec<u64>],
) -> PlaceConsumptionInputs<'a> {
    // All maps are intentionally empty in these fixtures; the usual missing-place defaults apply.
    static EMPTY_HOURS: BTreeMap<String, u64> = BTreeMap::new();
    static EMPTY_LATITUDES: BTreeMap<String, i32> = BTreeMap::new();
    static EMPTY_HOSPITALITY: BTreeMap<(usize, usize), Vec<u64>> = BTreeMap::new();
    PlaceConsumptionInputs {
        phase: ConsumptionPhase::ExplicitMeal,
        pending: None,
        first_noon: false,
        rules,
        date: DATE,
        prices,
        degree_hours: &EMPTY_HOURS,
        latitudes: &EMPTY_LATITUDES,
        shelter: &EMPTY_HOURS,
        contracts: &state.contracts,
        culture_goods: &state.culture_goods,
        hospitality_lords: &EMPTY_HOSPITALITY,
        segments: true,
        foods: None,
    }
}

fn prefix(rules: &Rules) -> Vec<daily_ledger::Segment> {
    let zero = vec![0; rules.goods.len()];
    vec![daily_ledger::unchanged(daily_ledger::Phase::Contracts, zero.clone(), zero).unwrap()]
}

fn run(
    rules: &Rules,
    state: &mut EconomyState,
    segments: Option<&mut Vec<daily_ledger::Segment>>,
    parallel: bool,
) -> Result<(Vec<Vec<u16>>, DailyConsumptionLedger), DataError> {
    let prices = prices(state);
    run_daily_consumption_impl(
        rules,
        state,
        DATE,
        &prices,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        segments,
        None,
        parallel,
    )
}

#[test]
fn ck616_ordered_gather_matches_serial_households_and_direct_entry() {
    let rules = fixtures::shipped();
    let initial = world(&rules);
    let oats = fixtures::good(&rules, "oats");
    let price_rows = prices(&initial);
    let jobs = inputs(&rules, &initial, &price_rows);
    assert!(jobs.speculation_safe(&initial.places));
    let mut serial = initial.clone();
    let mut expected_segments = prefix(&rules);
    let expected = run(&rules, &mut serial, Some(&mut expected_segments), false).unwrap();
    let key = ("gaelic".to_owned(), oats);
    let mut contributing = 0;
    for (index, _) in initial.places.iter().enumerate() {
        let mut place = initial.places[index].clone();
        let mut local = DailyConsumptionLedger::place_totals(&rules);
        jobs.consume_place(index, &mut place, &price_rows[index], &mut local)
            .unwrap();
        if local.culture_used.get(&key).is_some_and(|used| *used > 0) {
            contributing += 1;
        }
    }
    assert!(contributing >= 2);
    assert!(expected.1.culture_used[&key] > 0);
    assert!(
        serial.places[0]
            .pops
            .iter()
            .all(|pop| pop.consumption.last_food_eaten > 0)
    );
    assert!(serial.places[0].buildings[0].stock[oats] < 12);
    assert_ne!(
        expected.1.cell_energy[&("alpha".into(), 0)],
        expected.1.cell_energy[&("middle".into(), 0)]
    );
    assert_eq!(&expected_segments[..1], &prefix(&rules));

    for threads in [1, 8] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let mut candidate = initial.clone();
        let mut segments = prefix(&rules);
        let actual = pool
            .install(|| run(&rules, &mut candidate, Some(&mut segments), true))
            .unwrap();
        assert_eq!(actual, expected);
        assert_eq!(candidate, serial);
        assert_eq!(segments, expected_segments);
        let mut direct = initial.clone();
        let direct_intake = pool
            .install(|| run_daily_consumption(&rules, &mut direct, DATE))
            .unwrap();
        assert_eq!(direct_intake, expected.0);
        assert_eq!(direct, serial);
    }
}

#[test]
fn ck616_local_errors_replay_in_scenario_order_and_roll_back() {
    let rules = fixtures::shipped();
    let mut initial = world(&rules);
    initial.places[1].pops[0].kind = "first-invalid".into();
    initial.places[2].pops[0].kind = "second-invalid".into();
    let mut first = initial.clone();
    let first_error = run(&rules, &mut first, None, false).unwrap_err();
    let mut second = initial.clone();
    second.places[1].pops[0].kind = "peasant".into();
    let second_error = run(&rules, &mut second, None, false).unwrap_err();
    assert!(first_error.entry.contains("first-invalid"), "{first_error}");
    assert!(
        second_error.entry.contains("second-invalid"),
        "{second_error}"
    );
    assert_ne!(first_error, second_error);

    for threads in [1, 8] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        for malformed in [false, true] {
            let mut source = initial.clone();
            if malformed {
                source.places[2].pops[0].kind = "peasant".into();
                source.places[2].pops[0].stock[fixtures::good(&rules, "herbs")] = 1;
                source.places[2].pops[0].consumption.ticking_carries.clear();
            }
            let mut candidate = source.clone();
            let mut segments = prefix(&rules);
            let error = pool
                .install(|| run(&rules, &mut candidate, Some(&mut segments), true))
                .unwrap_err();
            assert_eq!(error, first_error);
            assert_eq!(candidate, source);
            assert_eq!(segments, prefix(&rules));
        }
    }
}

fn give_one_herb(rules: &Rules, place: &mut PlaceState) {
    let herb = fixtures::good(rules, "herbs");
    place.pops[0].stock[herb] = 1;
    place.pops[0].consumption.ticking_carries[herb] = 999_999;
}

#[test]
fn ck616_replay_restores_interleaved_addition_errors() {
    let rules = fixtures::shipped();
    let herb = fixtures::good(&rules, "herbs");
    let mut initial = world(&rules);
    give_one_herb(&rules, &mut initial.places[0]);
    give_one_herb(&rules, &mut initial.places[1]);
    let price_rows = prices(&initial);

    for threads in [1, 8] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| {
            let mut later_error = initial.clone();
            // A bad kind in a co-owner can be noticed during the preceding
            // pop's supply calculation. Isolate the two meals to make the
            // second pop's malformed pantry fail only at its own meal.
            let place = &mut later_error.places[0];
            place.buildings.clear();
            for pop in &mut place.pops {
                pop.employment.clear();
            }
            place.pops[0].stock[fixtures::good(&rules, "oats")] = 500;
            place.pops[1].consumption.pantry_kcal = vec![0];

            let jobs = inputs(&rules, &later_error, &price_rows);
            assert!(jobs.speculation_safe(&later_error.places));
            let mut prefix_ledger = DailyConsumptionLedger::place_totals(&rules);
            prefix_ledger.ticked[herb] = u64::MAX;
            let mut actual = later_error.places.clone();
            let mut ledger = prefix_ledger.clone();
            let error = jobs
                .run(&mut actual, &later_error.places, &mut ledger, true)
                .err()
                .unwrap();
            let expected = jobs
                .serial(&mut later_error.places.clone(), &mut prefix_ledger.clone())
                .err()
                .unwrap();
            assert_eq!(error, expected);
            assert_eq!(error.entry, "ledger.daily.ticked");
            assert_eq!(error.problem, "daily goods total overflow");
            prefix_ledger.ticked[herb] = u64::MAX - 1;
            let later = jobs
                .run(
                    &mut later_error.places.clone(),
                    &later_error.places,
                    &mut prefix_ledger,
                    true,
                )
                .err()
                .unwrap();
            assert_eq!(later.entry, "food.noon");
            assert_eq!(prefix_ledger.ticked[herb], u64::MAX);

            // Both jobs can succeed locally, but the second contribution overflows.
            let jobs = inputs(&rules, &initial, &price_rows);
            let mut running = DailyConsumptionLedger::place_totals(&rules);
            running.ticked[herb] = u64::MAX - 1;
            for (index, place) in initial.places.iter().enumerate() {
                let mut local = DailyConsumptionLedger::place_totals(&rules);
                jobs.consume_place(index, &mut place.clone(), &price_rows[index], &mut local)
                    .unwrap();
                assert_eq!(local.ticked[herb], u64::from(index < 2));
            }
            let mut candidate = initial.places.clone();
            let mut ledger = running.clone();
            assert!(jobs.gather(&mut candidate, &mut ledger).is_none());
            assert_eq!(ledger, running);
            let error = jobs
                .run(
                    &mut initial.places.clone(),
                    &initial.places,
                    &mut ledger,
                    true,
                )
                .err()
                .unwrap();
            let expected = jobs
                .serial(&mut initial.places.clone(), &mut running)
                .err()
                .unwrap();
            assert_eq!(error, expected);
            assert_eq!(error.entry, "ledger.daily.ticked");
        });
    }
}

#[test]
fn ck616_merge_preserves_all_fields_and_ordered_keys() {
    let rules = fixtures::shipped();
    let entry = |n| DailyConsumptionLedger {
        opened: vec![n; rules.goods.len()],
        ticked: vec![n + 1; rules.goods.len()],
        butchered: vec![n + 2; rules.goods.len()],
        lost: vec![n + 3; rules.goods.len()],
        herd_slaughter: vec![n + 4; rules.herd_species.len()],
        opened_benefits_centi: [u128::from(n), 2, 3],
        ticked_benefits_centi: [4, u128::from(n), 6],
        benefits_taken_centi: [7, 8, u128::from(n)],
        kcal_eaten: u128::from(n),
        hunger_eaten_centi: u128::from(n) + 1,
        culture_used: BTreeMap::from([
            (("shared".into(), 0), u128::from(n)),
            (("zero".into(), 1), 0),
        ]),
        cell_energy: Arc::new(BTreeMap::from([(
            ("duplicate".into(), 0),
            vec![Some(crate::food_energy::CellEnergy {
                intake: i64::try_from(n).unwrap(),
                burn: 100,
            })],
        )])),
        ..DailyConsumptionLedger::default()
    };
    let mut total = entry(2);
    total.stock_before = vec![19];
    total.herds_before = vec![23];
    total.stock_after = vec![17];
    total.herds_after = vec![21];
    let mut second = entry(5);
    Arc::make_mut(&mut second.cell_energy).insert(("other".into(), 0), vec![None]);
    let cells = second.cell_energy.clone();
    total.merge_place(second).unwrap();
    assert_eq!(total.opened, vec![7; rules.goods.len()]);
    assert_eq!(total.ticked, vec![9; rules.goods.len()]);
    assert_eq!(total.butchered, vec![11; rules.goods.len()]);
    assert_eq!(total.lost, vec![13; rules.goods.len()]);
    assert_eq!(total.herd_slaughter, vec![15; rules.herd_species.len()]);
    assert_eq!(total.opened_benefits_centi, [7, 4, 6]);
    assert_eq!(total.ticked_benefits_centi, [8, 7, 12]);
    assert_eq!(total.benefits_taken_centi, [14, 16, 7]);
    assert_eq!(total.kcal_eaten, 7);
    assert_eq!(total.hunger_eaten_centi, 9);
    assert_eq!(
        total.culture_used,
        BTreeMap::from([(("shared".into(), 0), 7), (("zero".into(), 1), 0)])
    );
    assert_eq!(total.cell_energy, cells);
    assert_eq!(
        (
            total.stock_before,
            total.stock_after,
            total.herds_before,
            total.herds_after
        ),
        (vec![19], vec![17], vec![23], vec![21])
    );

    let mut limit = DailyConsumptionLedger::place_totals(&rules);
    limit.opened[0] = u64::MAX - 1;
    limit.kcal_eaten = u128::MAX - 1;
    let mut one = DailyConsumptionLedger::place_totals(&rules);
    one.opened[0] = 1;
    one.kcal_eaten = 1;
    limit.merge_place(one.clone()).unwrap();
    assert_eq!(limit.opened[0], u64::MAX);
    assert_eq!(limit.kcal_eaten, u128::MAX);
    assert!(limit.merge_place(one.clone()).is_none());
    limit.opened[0] = 0;
    assert!(limit.merge_place(one).is_none());
}

#[test]
fn ck622_noon_supper_and_reload_are_separate_transactions() {
    use ck_sim::{Canonical, GameTime};

    let rules = fixtures::shipped();
    let mut state = world(&rules);
    let noon = GameTime::from_date(DATE).unwrap().hours();
    let evening = Date { hour: 18, ..DATE };
    let oats = fixtures::good(&rules, "oats");
    let before = state.places[1].pops[0].cell_weights.clone();
    let price_rows = prices(&state);
    let (_, noon_ledger) = run_noon_consumption(
        &rules,
        &mut state,
        DATE,
        &price_rows,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        None,
        None,
    )
    .unwrap();
    state.supper.finish_noon(&rules, &state.places).unwrap();
    assert_eq!(noon_ledger.kcal_eaten, 0);
    assert_eq!(state.places[1].pops[0].cell_weights, before);
    assert_eq!(state.places[1].pops[0].consumption.food_part_pm, 1000);
    let stock = state.places[1].pops[0].stock[oats];
    state.places[1].pops[0].stock[oats] += 3;
    let mut delivered = vec![0; rules.goods.len()];
    delivered[oats] = 3;
    state
        .supper
        .interval_flow(
            "alpha",
            "expedition supplies and cargo returned",
            &delivered,
            true,
        )
        .unwrap();
    assert_eq!(state.places[1].pops[0].stock[oats], stock + 3);
    crate::validate_supper_state_at(&rules, &state, noon + 5).unwrap();
    let bytes = state.to_bytes().unwrap();
    let mut reloaded = EconomyState::from_bytes(&bytes).unwrap();
    rehydrate_market_prices(&rules, &mut reloaded).unwrap();
    for (place, original) in reloaded.places.iter_mut().zip(&state.places) {
        place.prices_milli.clone_from(&original.prices_milli);
    }
    crate::validate_supper_state_at(&rules, &reloaded, noon + 6).unwrap();
    let control = run_supper(&rules, &mut state, evening, &BTreeMap::new()).unwrap();
    let replay = run_supper(&rules, &mut reloaded, evening, &BTreeMap::new()).unwrap();
    assert_eq!(control, replay);
    assert_eq!(state.to_bytes().unwrap(), reloaded.to_bytes().unwrap());
    assert!(control.0.kcal_eaten > 0);
    assert_eq!(control.1.len(), state.places.len() * 4);
    let alpha = state.places[1].pops[0].id;
    let pantry = &control.0.pantry_meals[&("alpha".to_owned(), alpha)][0];
    let evening_opening = control.1[4].closing[oats];
    println!(
        "CK-622 alpha oats noon {stock} + 3 received = {evening_opening} at supper; whole units opened {}; pantry {} + opened kcal {} - eaten {} = {}",
        pantry.opened_units[oats],
        pantry.opening_kcal[oats],
        pantry.opened_units[oats] * rules.goods[oats].kcal,
        pantry.eaten_kcal[oats],
        pantry.closing_kcal[oats]
    );
    assert_eq!(evening_opening, stock + 3);
    assert_eq!(
        u128::from(pantry.opening_kcal[oats])
            + u128::from(pantry.opened_units[oats]) * u128::from(rules.goods[oats].kcal),
        pantry.eaten_kcal[oats] + u128::from(pantry.closing_kcal[oats])
    );

    assert!(control.1.iter().all(daily_ledger::Segment::reconciles));
    assert!(state.places[1].pops[0].consumption.last_food_eaten > 0);
    assert!(crate::validate_supper_state_at(&rules, &state, noon + 6).is_err());
    crate::validate_supper_state_at(&rules, &state, noon + 7).unwrap();
    let complete = state.to_bytes().unwrap();
    assert!(run_supper(&rules, &mut state, evening, &BTreeMap::new()).is_err());
    assert_eq!(complete, state.to_bytes().unwrap());
}

#[test]
fn ck622_missing_interval_flow_rolls_back_supper() {
    let rules = fixtures::shipped();
    let mut state = world(&rules);
    let price_rows = prices(&state);
    run_noon_consumption(
        &rules,
        &mut state,
        DATE,
        &price_rows,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        None,
        None,
    )
    .unwrap();
    state.supper.finish_noon(&rules, &state.places).unwrap();
    let oats = fixtures::good(&rules, "oats");
    state.places[2].pops[0].stock[oats] += 1;
    let before = state.clone();
    assert!(
        run_supper(
            &rules,
            &mut state,
            Date { hour: 18, ..DATE },
            &BTreeMap::new()
        )
        .is_err()
    );
    assert_eq!(state, before);
}

#[test]
fn ck622_late_meal_failure_and_one_eight_thread_replay() {
    let rules = fixtures::shipped();
    let mut state = world(&rules);
    let rows = prices(&state);
    run_noon_consumption(
        &rules,
        &mut state,
        DATE,
        &rows,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        None,
        None,
    )
    .unwrap();
    state.supper.finish_noon(&rules, &state.places).unwrap();
    let evening = Date { hour: 18, ..DATE };
    let mut broken = state.clone();
    let oats = fixtures::good(&rules, "oats");
    broken.places[2].pops[0]
        .consumption
        .pantry_spoilage
        .set(u32::try_from(oats).unwrap(), 1);
    let before = broken.clone();
    assert!(run_supper(&rules, &mut broken, evening, &BTreeMap::new()).is_err());
    assert_eq!(broken, before);
    broken.places[2].pops[0].consumption.pantry_spoilage =
        state.places[2].pops[0].consumption.pantry_spoilage.clone();
    let mut one = state;
    let mut eight = broken;
    let run = |threads, state: &mut EconomyState| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| run_supper(&rules, state, evening, &BTreeMap::new()).unwrap())
    };
    assert_eq!(run(1, &mut one), run(8, &mut eight));
    assert_eq!(one, eight);
}

#[test]
fn ck622_departure_and_return_meal_boundaries_and_noon_freshness() {
    let mut rules = fixtures::shipped();
    let fish = fixtures::good(&rules, "white_fish");
    rules.goods[fish].kcal = 1000;
    rules.goods[fish].spoil_ppm = 1_000_000;
    let good = &rules.goods[fish];
    for (left, home, meals) in [
        (9, 17, 0),
        (9, 18, 1),
        (15, 18, 1),
        (18, 18, 0),
        (18, 42, 1),
        (17, 42, 2),
    ] {
        assert_eq!(crate::food_expedition::supper_count(left, home), meals);
    }
    assert_eq!(
        crate::food_expedition::fresh_supplies_feed(good, 1, 9, 18, 1000),
        Some(false)
    );
    assert_eq!(
        crate::food_expedition::fresh_supplies_feed(good, 1, 15, 18, 1000),
        Some(true)
    );
    assert_eq!(
        crate::food_expedition::fresh_supplies_feed(good, 0, 18, 18, 1000),
        Some(true)
    );
}

#[test]
fn ck622_opening_food_fallback_is_replaced_by_actual_starvation() {
    let rules = fixtures::shipped();
    let oats = fixtures::good(&rules, "oats");
    let mut fed = world(&rules);
    fed.places = vec![fed.places[1].clone()];
    fed.places[0].pops[0].stock[oats] = 30;
    let mut starved = fed.clone();
    starved.places[0].pops[0].stock.fill(0);
    let noon = |state: &mut EconomyState, date| {
        let rows = prices(state);
        let (intake, ledger) = run_noon_consumption(
            &rules,
            state,
            date,
            &rows,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            None,
            None,
        )
        .unwrap();
        state.supper.finish_noon(&rules, &state.places).unwrap();
        assert_eq!(ledger.kcal_eaten, 0);
        intake
    };
    assert_eq!(noon(&mut fed, DATE), [[1000]]);
    assert_eq!(noon(&mut starved, DATE), [[1000]]);
    let evening = Date { hour: 18, ..DATE };
    for state in [&mut fed, &mut starved] {
        run_supper(&rules, state, evening, &BTreeMap::new()).unwrap();
    }
    let well = &fed.places[0].pops[0];
    let hungry = &starved.places[0].pops[0];
    assert!(well.consumption.last_food_eaten > 0);
    assert_eq!(hungry.consumption.last_food_eaten, 0);
    assert!(well.consumption.food_part_pm > hungry.consumption.food_part_pm);
    assert!(well.cell_weights.grams > hungry.cell_weights.grams);
    let expected = [well.cell_weights.grams, hungry.cell_weights.grams];
    let next = Date {
        day: DATE.day + 1,
        ..DATE
    };
    assert!(noon(&mut fed, next)[0][0] > noon(&mut starved, next)[0][0]);
    assert_eq!(
        [
            fed.places[0].pops[0].cell_weights.grams,
            starved.places[0].pops[0].cell_weights.grams
        ],
        expected
    );
}
