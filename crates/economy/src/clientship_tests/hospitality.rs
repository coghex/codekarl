//! Hospitality food allocation and shared building allowances.

use super::*;

fn set_pop_cells(pop: &mut crate::PopState, cells: Population) {
    pop.workers = cells.men.adults + cells.women.adults;
    pop.dependents = cells.men.infants
        + cells.men.children
        + cells.men.disabled
        + cells.men.elders
        + cells.women.infants
        + cells.women.children
        + cells.women.disabled
        + cells.women.elders;
    pop.cells = cells;
}

fn hospitality_world(rules: &Rules, clients: usize) -> EconomyState {
    let mut place = fixtures::place(rules, 2);
    while place.pops.len() < 1 + clients {
        let extra = place.pops[1].clone();
        place.pops.push(extra);
    }
    place.pops.truncate(1 + clients);
    place.id = "seat".to_owned();
    place.buildings.clear();
    for pop in &mut place.pops {
        pop.employment.clear();
        pop.stock.fill(0);
    }
    place.pops[0].id = ck_sim::pop_id(1);
    place.pops[0].kind = "noble".to_owned();
    place.pops[0].culture = "mumu".to_owned();
    set_pop_people(&mut place.pops[0], 3, 2);

    let mut contracts = ContractBook::default();
    contracts
        .credit
        .insert(place.pops[0].id, Credit::new(500).unwrap());

    let lord_id = place.pops[0].id;
    for index in 0..clients {
        let pop = &mut place.pops[1 + index];
        pop.id = ck_sim::pop_id((2 + index) as u64);
        pop.kind = "peasant".to_owned();
        pop.culture = "mumu".to_owned();
        set_pop_people(pop, 5, 5);
        contracts.credit.insert(pop.id, Credit::new(500).unwrap());
        add_base_clientship(&mut contracts, lord_id, pop.id, date(768, 3, 1));
    }

    EconomyState {
        places: vec![place],
        next_pop_serial: (2 + clients) as u64,
        contracts,
        ..EconomyState::default()
    }
}

#[test]
fn hospitality_five_people_five_cells_three_clients_and_empty_lord_store() {
    let rules = fixtures::shipped();
    assert_eq!(hospitality_groups(5, 3), vec![2, 2, 1]);

    let mut state = hospitality_world(&rules, 3);
    // 5 lord people in 5 distinct cells (1 adult man, 1 adult woman, 1 child boy, 1 elder man, 1 elder woman).
    let mut lord_cells = Population::default();
    lord_cells.men.adults = 1;
    lord_cells.women.adults = 1;
    lord_cells.men.children = 1;
    lord_cells.men.elders = 1;
    lord_cells.women.elders = 1;
    set_pop_cells(&mut state.places[0].pops[0], lord_cells);

    // Lord store is completely EMPTY; all 3 clients are stocked with oats.
    let oats = good_index(&rules, "oats");
    for c in 1..=3 {
        state.places[0].pops[c].stock[oats] = 200;
    }

    let household = crate::food_energy::household_burn(&rules, &state.places[0], 0).unwrap();
    let (_, ledger) =
        crate::run_daily_consumption_with_ledger(&rules, &mut state, date(768, 12, 1)).unwrap();

    // Request is positive even though lord store is empty, clients supply full request, lord eats in full.
    let lord = &state.places[0].pops[0];
    // CK-538 review 1: each group's intake in the ledger is rounded once from its own exact value.
    assert_eq!(
        ledger.cell_energy[&("seat".to_owned(), 0)],
        crate::food_energy::cell_energies(&household, lord.consumption.last_food_eaten).unwrap()
    );
    assert!(lord.consumption.last_food_burn > 0);
    assert!(lord.consumption.last_food_eaten > 0);
    // Each home makes night soil of what its own people ate, the lord's too, who ate his clients' food (CK-875).
    for pop in &state.places[0].pops {
        let home = &pop.consumption;
        assert!(home.last_food_eaten > 0);
        assert_eq!(home.night_soil_kcal, home.last_food_eaten);
    }
    // What was opened and not eaten makes none.
    let mut pantries = state.places[0].pops[1..].iter();
    assert!(pantries.any(|pop| pop.consumption.pantry_kcal[oats] > 0));
    // All 5 occupied cells got one summed meal.
    let cell_energy = &ledger.cell_energy[&("seat".to_owned(), 0)];
    assert_eq!(cell_energy.iter().filter(|cell| cell.is_some()).count(), 5);
    // No client lost credit.
    for c in 1..=3 {
        let id = state.places[0].pops[c].id;
        assert_eq!(state.contracts.credit[&id].value(), 500);
    }
    // Clients supplied 2/5, 2/5, 1/5 of the lord's request (above their own identical meals):
    // client 1 and 2 have equal remaining pantry/stock, and client 3 spent strictly less than client 1.
    let rem = |c: usize| {
        u128::from(state.places[0].pops[c].stock[oats]) * u128::from(rules.goods[oats].kcal)
            + u128::from(state.places[0].pops[c].consumption.pantry_kcal[oats])
    };
    assert_eq!(rem(1), rem(2));
    assert!(rem(3) > rem(1));
    let lord_eaten = u128::from(lord.consumption.last_food_eaten);
    let diff_1_vs_3 = rem(3) - rem(1);
    // Client 1 paid 2/5 and client 3 paid 1/5, so difference is 1/5 of lord_eaten (within 1 kcal rounding).
    assert!((diff_1_vs_3 * 5).abs_diff(lord_eaten) <= 5);
}

/// The figure the home keeps, which births read, is the same from its own meal and from its table for guests (CK-786).
#[test]
fn a_lords_table_reads_the_figure_a_meal_reads() {
    let rules = fixtures::shipped();
    let oats = good_index(&rules, "oats");
    let mut state = hospitality_world(&rules, 1);
    for pop in &mut state.places[0].pops {
        pop.stock[oats] = 60;
    }
    let burn = crate::food_energy::household_burn(&rules, &state.places[0], 0)
        .unwrap()
        .total;
    // A year of food comes on each first of October and nothing in the other months.
    let mut year = crate::food_energy::YearFood::default();
    year.first[9] = 365 * burn;
    let mut meals = Vec::new();
    for (month, day) in [(11, 30), (12, 2)] {
        let mut state = state.clone();
        let place = &mut state.places[0];
        place.now = GameTime::from_date(date(768, month, day)).unwrap();
        place.pops[0].consumption.food_history =
            crate::food_energy::FoodHistory::of_year(&year, month).unwrap();
        let held = u128::from(60 * rules.goods[oats].kcal);
        let ahead = crate::food_energy::FoodAhead::of(&rules, place, 0).unwrap();
        let leanest = ahead.leanest(held).unwrap();
        assert!(leanest.days < 365);
        // The meal goes by its own date, whatever the place's clock says.
        state.places[0].now = GameTime::from_date(date(768, month, day - 1)).unwrap();
        crate::run_daily_consumption(&rules, &mut state, date(768, month, day)).unwrap();
        let kept = state.places[0].pops[0].consumption.sustainability;
        assert_eq!(kept, leanest.figure(burn));
        meals.push(leanest.days);
    }
    // The end of September, seen from both days.
    assert_eq!(meals, [305, 303]);
}

#[test]
fn hospitality_nursing_mother_and_infant_computed_once_across_clients() {
    let rules = fixtures::shipped();
    // 2 lord people (1 nursing mother, 1 infant) with 2 base clients (groups 1 and 1).
    let mut state = hospitality_world(&rules, 2);
    let mut lord_cells = Population::default();
    lord_cells.women.adults = 1;
    lord_cells.men.infants = 1;
    set_pop_cells(&mut state.places[0].pops[0], lord_cells);

    let oats = good_index(&rules, "oats");
    state.places[0].pops[1].stock[oats] = 200;
    state.places[0].pops[2].stock[oats] = 200;

    // Compare against household_burn computed once for the lord household.
    let expected_burn = crate::food_energy::household_burn(&rules, &state.places[0], 0)
        .unwrap()
        .total;

    crate::run_daily_consumption(&rules, &mut state, date(768, 12, 2)).unwrap();

    // Saved burn matches the single household calculation (no extra pap requested by splitting).
    assert_eq!(
        state.places[0].pops[0].consumption.last_food_burn,
        expected_burn
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Exercises hospitality own-goods, fallback, rationing, away-lord and eat-first cases together."
)]
fn hospitality_client_uses_own_goods_partial_fallback_rationing_expedition_and_eats_first() {
    let rules = fixtures::shipped();
    let oats = good_index(&rules, "oats");
    let beef = good_index(&rules, "beef");
    let barley = good_index(&rules, "barley");

    // 1. Client holding ONLY oats feeds its share in oats even though lord holds beef & barley.
    let mut oats_only = hospitality_world(&rules, 1);
    oats_only.places[0].pops[0].stock[beef] = 5;
    oats_only.places[0].pops[0].stock[barley] = 5;
    oats_only.places[0].pops[1].stock[oats] = 200;
    let oats_key = u32::try_from(oats).unwrap();
    oats_only.places[0].pops[1]
        .consumption
        .stock_spoilage
        .set(oats_key, 1_000_000);
    let (_, ledger) =
        crate::run_daily_consumption_with_ledger(&rules, &mut oats_only, date(768, 12, 3)).unwrap();
    assert_eq!(oats_only.places[0].pops[0].stock[beef], 5);
    assert_eq!(oats_only.places[0].pops[0].stock[barley], 5);
    assert!(ledger.opened[oats] > 0);
    let client = &oats_only.places[0].pops[1];
    assert!(client.consumption.stock_spoilage.valid_for(&client.stock));
    assert!(client.consumption.stock_spoilage.get(oats_key) < 1_000_000);
    assert!(
        client
            .consumption
            .pantry_spoilage
            .valid_for(&client.consumption.pantry_kcal)
    );
    assert_eq!(ledger.opened[beef], 0);
    assert_eq!(ledger.opened[barley], 0);

    // 2. Partial client + lord fallback vs both short: credit loss is identical!
    let mut with_fallback = hospitality_world(&rules, 1);
    // Give client 0 food so it eats nothing and misses 100% of lord's share (or give tiny pantry for partial!).
    // Give client exact food for its own household + half of lord's request.
    set_pop_people(&mut with_fallback.places[0].pops[1], 1, 0);
    with_fallback.places[0].pops[1].consumption.pantry_kcal = vec![0; rules.goods.len()];
    // Put a little pantry kcal on client (just enough for client's own meal + partial lord share).
    let client_burn = u128::from(
        crate::food_energy::household_burn(&rules, &with_fallback.places[0], 1)
            .unwrap()
            .total,
    );
    // Client starts with 0.5*client_burn + 1000 kcal in pantry -> eats 0.5*client_burn first, leaves 1000 kcal for lord!
    let pantry_start = client_burn / 2 + 1000;
    with_fallback.places[0].pops[1].consumption.pantry_kcal[oats] =
        u64::try_from(pantry_start).unwrap();
    // Give lord plenty of beef so lord covers the rest.
    with_fallback.places[0].pops[0].stock[beef] = 100;

    let mut both_short = with_fallback.clone();
    // Keep same sustainability/request on lord? Give both_short a tiny amount of beef (short of full request)
    // vs empty lord store: compare shortfall credit loss when lord has enough vs when lord has 0!
    // To keep lord's requested_intake identical between the two runs, set both_short's lord stock to 0
    // and compare with a lord holding 100 beef? Note: held_kcal changes lord's requested_intake!
    // Instead, give lord in `with_fallback` and `both_short` the SAME starting `available`?
    // Give both lords 0 stock so requested = 0.5 * burn in both, EXCEPT give `with_fallback` lord food
    // in a barn vs 0? Better: set lord stock in `with_fallback` to exact fallback kcal (`0.5 * burn - 1000`, so sustainability < 0.5 -> requested STILL == 0.5 * burn!) and `both_short` to 0 (sustainability 0 -> requested STILL == 0.5 * burn!).
    with_fallback.places[0].pops[0].stock[beef] = 0;
    with_fallback.places[0].pops[0].consumption.pantry_kcal = vec![0; rules.goods.len()];
    with_fallback.places[0].pops[0].consumption.pantry_kcal[beef] = 50_000;
    both_short.places[0].pops[0].stock[beef] = 0;
    both_short.places[0].pops[0].consumption.pantry_kcal = vec![0; rules.goods.len()];
    both_short.places[0].pops[0].consumption.pantry_kcal[beef] = 500;

    crate::run_daily_consumption(&rules, &mut with_fallback, date(768, 12, 4)).unwrap();
    crate::run_daily_consumption(&rules, &mut both_short, date(768, 12, 4)).unwrap();

    let client_id = with_fallback.places[0].pops[1].id;
    let credit_fallback = with_fallback.contracts.credit[&client_id].value();
    let credit_both_short = both_short.contracts.credit[&client_id].value();
    assert!(credit_fallback < 500, "partial client loses credit");
    assert_eq!(
        credit_fallback, credit_both_short,
        "client credit loss is identical whether or not the lord covered the gap"
    );
    assert!(
        both_short.places[0].pops[0].consumption.last_food_eaten
            < with_fallback.places[0].pops[0].consumption.last_food_eaten,
        "when lord is short too, the summed meal is rationed below the request"
    );

    // 3. Client household eats first: client holding exact food for its own meal leaves 0 for lord.
    let mut eats_first = hospitality_world(&rules, 1);
    set_pop_people(&mut eats_first.places[0].pops[1], 1, 0);
    eats_first.places[0].pops[1].consumption.pantry_kcal = vec![0; rules.goods.len()];
    eats_first.places[0].pops[1].consumption.pantry_kcal[oats] =
        u64::try_from(client_burn / 2).unwrap();
    eats_first.places[0].pops[0].stock[beef] = 100;
    crate::run_daily_consumption(&rules, &mut eats_first, date(768, 12, 5)).unwrap();
    assert!(
        u128::from(eats_first.places[0].pops[1].consumption.last_food_eaten) >= client_burn / 2,
        "client ate its own meal first"
    );
    assert_eq!(
        eats_first.contracts.credit[&eats_first.places[0].pops[1].id].value(),
        450,
        "client had nothing left for lord and took full 50 pm shortfall"
    );

    // 4. Every noble away on an expedition -> nothing is owed, client food & credit untouched.
    let mut all_away = hospitality_world(&rules, 1);
    set_pop_people(&mut all_away.places[0].pops[0], 2, 0);
    all_away.places[0].pops[1].stock[oats] = 100;
    // Record 2 away adult men for pop 0 via a trade expedition group.
    all_away.places[0]
        .trade
        .expeditions
        .push(crate::Expedition {
            food: crate::food_expedition::FoodRoster::default(),
            number: 1,
            trader: 0,
            cargo: vec![0; rules.goods.len()],
            fleece: BTreeMap::new(),
            conditions: crate::herd_condition::Conditions::default(),
            supplies: vec![0; rules.goods.len()],
            loaded: vec![0; rules.goods.len()],
            daily: false,
            gone: false,
            fed: None,
            plan: crate::Plan {
                market_days: 1,
                back_load: None,
                destination: 0,
                cargo: vec![0; rules.goods.len()],
                wanted: vec![0; rules.goods.len()],
                supplies: vec![0; rules.goods.len()],
                vehicles: Vec::new(),
                people: vec![(0, 2)],
                out: Vec::new(),
                back: Vec::new(),
                planning_food: crate::food_expedition::FoodRoster::default(),
                planned_food_kcal: 0,
                arrival: None,
            },
            vehicles: Vec::new(),
            groups: vec![crate::Group {
                pop: 0,
                count: 2,
                by_building: Vec::new(),
                rows: vec![crate::away::AwayRow {
                    sex: Sex::Man,
                    count: 2,
                    building: None,
                    job: None,
                    flagged: 0,
                    disease: BTreeMap::new(),
                    plague: [2, 0, 0, 0],
                    conditions: BTreeMap::new(),
                }],
                paid: Vec::new(),
            }],
            phase: crate::Phase::Outbound,
            leg: 0,
            done: ExactRatio::ZERO,
            pace_pm: 1000,
            limiter: crate::Limiter::Walkers,
            reckoned: vec![0; rules.goods.len()],
            reckoned_cargo: vec![0; rules.goods.len()],
            reckoned_mode: crate::Mode::Land,
            left: 0,
            arrived: None,
            traded: false,
            received: vec![0; rules.goods.len()],
            received_live: vec![0; rules.goods.len()],
            received_spoilage: crate::spoilage::Ages::default(),
            sold: vec![0; rules.goods.len()],
            homeward_load: vec![0; rules.goods.len()],
            market_packed_cargo: vec![0; rules.goods.len()],
            market_packed_supplies: vec![0; rules.goods.len()],
            market_appended: vec![0; rules.goods.len()],
            market_departure_bought: vec![0; rules.goods.len()],
            market_departure_supplies: vec![0; rules.goods.len()],
            received_fleece: BTreeMap::new(),
            received_conditions: crate::herd_condition::Conditions::default(),
            cargo_spoilage: crate::spoilage::Ages::default(),
        });
    let mut no_client = all_away.clone();
    no_client.contracts.records.clear();
    crate::run_daily_consumption(&rules, &mut all_away, date(768, 12, 6)).unwrap();
    crate::run_daily_consumption(&rules, &mut no_client, date(768, 12, 6)).unwrap();
    assert_eq!(
        all_away.places[0].pops[1].stock,
        no_client.places[0].pops[1].stock
    );
    assert_eq!(
        all_away.contracts.credit[&all_away.places[0].pops[1].id].value(),
        500
    );
}

fn cross_place_hospitality(rules: &Rules) -> EconomyState {
    let oats = good_index(rules, "oats");

    let mut seat = fixtures::place(rules, 1);
    seat.id = "seat".to_owned();
    seat.buildings.clear();
    seat.pops[0].employment.clear();
    seat.pops[0].stock.fill(0);
    seat.pops[0].id = ck_sim::pop_id(1);
    seat.pops[0].kind = "noble".to_owned();
    seat.pops[0].culture = "mumu".to_owned();
    set_pop_people(&mut seat.pops[0], 2, 2);

    let mut neighbour = fixtures::place(rules, 1);
    neighbour.id = "neighbour".to_owned();
    neighbour.buildings.clear();
    neighbour.pops[0].employment.clear();
    neighbour.pops[0].stock.fill(0);
    neighbour.pops[0].id = ck_sim::pop_id(2);
    neighbour.pops[0].kind = "peasant".to_owned();
    neighbour.pops[0].culture = "mumu".to_owned();
    set_pop_people(&mut neighbour.pops[0], 5, 5);
    neighbour.pops[0].stock[oats] = 200;

    let mut contracts = ContractBook::default();
    contracts
        .credit
        .insert(ck_sim::pop_id(1), Credit::new(500).unwrap());
    contracts
        .credit
        .insert(ck_sim::pop_id(2), Credit::new(500).unwrap());
    add_base_clientship(
        &mut contracts,
        ck_sim::pop_id(1),
        ck_sim::pop_id(2),
        date(768, 3, 1),
    );

    EconomyState {
        places: vec![seat, neighbour],
        next_pop_serial: 3,
        contracts,
        ..EconomyState::default()
    }
}

#[test]
fn hospitality_cross_place_feeds_lord_from_neighbour_and_reconciles_both_places() {
    let rules = fixtures::shipped();
    let oats = good_index(&rules, "oats");
    let mut state = cross_place_hospitality(&rules);

    let (_, ledger) =
        crate::run_daily_consumption_with_ledger(&rules, &mut state, date(768, 12, 2)).unwrap();
    // Lord had 0 own stock -> requested intake is rationed to half of burn, and client in "neighbour"
    // covered every calorie of that request!
    assert!(state.places[0].pops[0].consumption.last_food_eaten > 0);
    assert_eq!(
        state.places[0].pops[0].consumption.last_food_eaten,
        state.places[0].pops[0]
            .consumption
            .last_food_burn
            .div_ceil(2)
    );
    assert!(
        state.places[1].pops[0].stock[oats] < 200,
        "client in neighbour place spent oats feeding lord in seat"
    );
    assert!(ledger.opened[oats] > 0);
    assert_eq!(state.contracts.credit[&ck_sim::pop_id(2)].value(), 500);
}

fn consumption_with_segments(
    rules: &Rules,
    state: &mut EconomyState,
    day: Date,
) -> (
    crate::DailyConsumptionLedger,
    Vec<crate::daily_ledger::Segment>,
) {
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect();
    let mut segments = Vec::new();
    let (_, ledger) = crate::run_daily_consumption_at_prices_with_stages(
        rules,
        state,
        day,
        &prices,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        Some(&mut segments),
        None,
    )
    .unwrap();
    assert_eq!(segments.len(), state.places.len());
    assert!(
        segments
            .iter()
            .all(crate::daily_ledger::Segment::reconciles)
    );
    (ledger, segments)
}

#[test]
fn ck612_hospitality_lord_ticks_non_food_goods_in_its_own_place_row() {
    let rules = fixtures::shipped();
    let oats = good_index(&rules, "oats");
    for (good, row, unit) in [
        ("herbs", "herbs", 1_000_000),
        ("beeswax", "light", 5_000_000),
    ] {
        let index = good_index(&rules, good);
        let mut state = cross_place_hospitality(&rules);
        let lord = &mut state.places[0].pops[0];
        // Four people at the noble rate, plus their carry, use exactly one unit.
        let rate = rules.ticking_rates_million[row]["noble"];
        lord.stock[index] = 1;
        lord.consumption.ticking_carries[index] = unit - 4 * rate;

        let (ledger, segments) = consumption_with_segments(&rules, &mut state, date(768, 12, 2));
        assert_eq!(state.places[0].pops[0].stock[index], 0, "{good}");
        assert_eq!(ledger.ticked[index], 1, "{good}");
        assert_eq!(segments[0].opening[index], 1, "{good}");
        assert_eq!(segments[0].left["goods ticked"][index], 1, "{good}");
        assert_eq!(segments[0].closing[index], 0, "{good}");
        assert_eq!(segments[1].left["goods ticked"][index], 0, "{good}");
        assert_eq!(
            state.places[0].counters.current.used_by_pops[index], 1,
            "{good}"
        );
        assert_eq!(
            state.places[1].counters.current.used_by_pops[index], 0,
            "{good}"
        );
        assert!(state.places[0].pops[0].consumption.last_food_eaten > 0);
        assert!(ledger.opened[oats] > 0);
        assert_eq!(segments[0].left["goods opened"][oats], 0);
        assert_eq!(segments[1].left["goods opened"][oats], ledger.opened[oats]);
    }
}

#[test]
fn ck616_parallel_hospitality_matches_serial_supplier_and_lord_rows() {
    let rules = fixtures::shipped();
    let oats = good_index(&rules, "oats");
    for (good, row, unit) in [
        ("herbs", "herbs", 1_000_000),
        ("beeswax", "light", 5_000_000),
    ] {
        let index = good_index(&rules, good);
        let mut initial = cross_place_hospitality(&rules);
        let lord = &mut initial.places[0].pops[0];
        lord.stock[index] = 1;
        lord.consumption.ticking_carries[index] =
            unit - 4 * rules.ticking_rates_million[row]["noble"];
        let prices: Vec<_> = initial
            .places
            .iter()
            .map(|place| place.prices_milli.clone())
            .collect();
        let run = |state: &mut EconomyState,
                   segments: &mut Vec<crate::daily_ledger::Segment>,
                   parallel| {
            crate::daily_consumption::run_daily_consumption_impl(
                &rules,
                state,
                date(768, 12, 2),
                &prices,
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                Some(segments),
                None,
                parallel,
            )
            .unwrap()
        };
        let mut serial = initial.clone();
        let mut expected_segments = Vec::new();
        let expected = run(&mut serial, &mut expected_segments, false);
        assert!(expected.0[0][0] > 0);
        assert!(
            expected.1.cell_energy[&("seat".into(), 0)]
                .iter()
                .any(Option::is_some)
        );
        assert_eq!(expected_segments[0].left["goods ticked"][index], 1);
        assert_eq!(expected_segments[1].left["goods ticked"][index], 0);
        assert_eq!(expected_segments[0].left["goods opened"][oats], 0);
        assert!(expected_segments[1].left["goods opened"][oats] > 0);
        assert!(serial.places[1].pops[0].stock[oats] < 200);

        for threads in [1, 8] {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap();
            let mut candidate = initial.clone();
            let mut segments = Vec::new();
            let actual = pool.install(|| run(&mut candidate, &mut segments, true));
            assert_eq!(actual, expected);
            assert_eq!(candidate, serial);
            assert_eq!(segments, expected_segments);
        }
    }
}

#[test]
fn ck612_hospitality_without_personal_ticking_goods_matches_accepted_state() {
    let rules = fixtures::shipped();
    let mut state = cross_place_hospitality(&rules);
    consumption_with_segments(&rules, &mut state, date(768, 12, 2));
    let digest = ck_sim::fnv1a(&state.to_bytes().unwrap());
    // CK-680 saves what a building has dug and may dig.
    // CK-724 adds a good, tallow, to every list kept by good.
    // CK-802 adds two more, bone and sheepskins.
    // CK-812 adds three, flax, woollen cloth and leather.
    // CK-786 saves the two parts of each month's food and the hour the place is at, here that of the meal.
    // CK-820 adds a good, soap.
    // CK-832 saves for each building what was eaten early out of it, here nothing.
    // CK-835 saves for each place how much salted meat its homes order, here nothing.
    // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
    // CK-877 saves for each building what it has begun to order, here nothing, and adds three goods, oatmeal, barley flour and husks.
    // CK-886 and CK-880 raise the mark of the saved economy. No building, job or trip stands here whose animals it would save.
    // CK-887 adds a good, hay, and the feed that lies open in each home and building, here none.
    // CK-882 raises the mark of the saved economy, and saves for each place what was taken apart. No vehicle stands here.
    assert_eq!(digest, 0x8a56_9934_4385_50fc);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Tests co-owned building 0-allowance, partial-allowance and storehouse own-account isolation together."
)]
fn hospitality_respects_coowned_building_allowance_and_storehouse_accounts() {
    let rules = fixtures::shipped();
    let oats = good_index(&rules, "oats");
    let barley = good_index(&rules, "barley");
    let oats_kcal = rules.goods[oats].kcal;
    let barley_kcal = rules.goods[barley].kcal;
    let farm_def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let farm_crop = farm_def
        .methods
        .iter()
        .position(|m| m.id == "mixed_farming")
        .unwrap();
    let mut farm_ml = vec![0; farm_def.methods.len()];
    farm_ml[farm_crop] = 1;

    // Helper: fund a pop with enough personal barley to clear `target_min_days * burn` so Pass 1
    // eats from personal stock without drawing from buildings or storehouses.
    let fund_own_pass1 = |state: &mut EconomyState, pop_idx: usize| -> u64 {
        let burn = crate::food_energy::household_burn(&rules, &state.places[0], pop_idx)
            .unwrap()
            .total;
        let target: u64 = burn * u64::from(rules.food_energy.target_min_days);
        let units = target.div_ceil(barley_kcal);
        state.places[0].pops[pop_idx].stock[barley] = units;
        units
    };

    // 1a. Direct hospitality pass: base client holds 0 personal food and 20% of a farm with 1 bushel of oats
    // (80% co-owner, client's whole-unit allowance = floor(1 * 200 / 1000) = 0).
    let mut direct = hospitality_world(&rules, 2);
    let d2_id = direct.places[0].pops[2].id;
    direct
        .contracts
        .records
        .retain(|_, record| record.parties[1] != d2_id);
    set_pop_people(&mut direct.places[0].pops[1], 1, 1);
    set_pop_people(&mut direct.places[0].pops[2], 4, 4);
    let mut farm = make_building(
        &rules,
        "farm",
        &farm_ml,
        3,
        vec![0; rules.herd_species.len()],
    );
    assert!(farm.employment[1].add_sex_job("peasant_labour", Sex::Man, 1));
    assert!(farm.employment[2].add_sex_job("peasant_labour", Sex::Man, 4));
    farm.stock[oats] = 1;
    add_building(&mut direct.places[0], farm);
    let owners = vec![vec![
        crate::resolve_owner_shares(&mut direct.places[0], 0).unwrap(),
    ]];
    let mut allowances = vec![vec![vec![0; rules.goods.len()]; 3]];
    let mut stages = vec![
        contracts::PlaceAssetStage::snapshot_for_book(&direct.places[0], &direct.contracts)
            .unwrap(),
    ];
    let locks = vec![contracts::PlaceEstateLocks::default()];
    let prices = vec![direct.places[0].prices_milli.clone()];
    let mut ledger = crate::DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..crate::DailyConsumptionLedger::default()
    };
    let mut opened_by_place = vec![vec![0; rules.goods.len()]];
    let client_id = direct.places[0].pops[1].id;
    let meal = clientship::feed_hospitality_lord(
        &rules,
        &mut direct,
        0,
        0,
        &[client_id],
        &owners,
        &mut allowances,
        &mut [crate::food_energy::last_resort::GrainRights::default()],
        &mut stages,
        &locks,
        &prices,
        0,
        12,
        &mut ledger,
        &mut opened_by_place,
    )
    .unwrap();
    assert_eq!(
        direct.places[0].buildings[0].stock[oats], 1,
        "20% co-owner with 0 whole-unit allowance must not spend co-owner's only bushel of oats"
    );
    assert_eq!(meal.realised, 0);
    assert_eq!(direct.contracts.credit[&client_id].value(), 450);

    // 1b. Full run_daily_consumption: client clears Pass 1 with personal barley, then faces a huge lord
    // in Pass 2 — client exhausts its remaining personal barley and STILL must not touch the farm's 1 bushel.
    let mut full_zero = hospitality_world(&rules, 2);
    let fz2_id = full_zero.places[0].pops[2].id;
    full_zero
        .contracts
        .records
        .retain(|_, record| record.parties[1] != fz2_id);
    set_pop_people(&mut full_zero.places[0].pops[0], 200, 200);
    set_pop_people(&mut full_zero.places[0].pops[1], 1, 1);
    set_pop_people(&mut full_zero.places[0].pops[2], 4, 4);
    let mut farm_fz = make_building(
        &rules,
        "farm",
        &farm_ml,
        3,
        vec![0; rules.herd_species.len()],
    );
    assert!(farm_fz.employment[1].add_sex_job("peasant_labour", Sex::Man, 1));
    assert!(farm_fz.employment[2].add_sex_job("peasant_labour", Sex::Man, 4));
    farm_fz.stock[oats] = 1;
    add_building(&mut full_zero.places[0], farm_fz);
    fund_own_pass1(&mut full_zero, 1);
    fund_own_pass1(&mut full_zero, 2);
    crate::run_daily_consumption(&rules, &mut full_zero, date(768, 12, 2)).unwrap();
    assert_eq!(
        full_zero.places[0].buildings[0].stock[oats], 1,
        "full daily consumption leaves co-owner's sole bushel untouched when client allowance is 0"
    );
    assert!(
        full_zero.contracts.credit[&full_zero.places[0].pops[1].id].value() < 500,
        "client suffers shortfall instead of taking co-owner's bushel"
    );

    // 2. Co-owned farm with 5 bushels of oats: client owns 40% (allowance = floor(5 * 400 / 1000) = 2).
    // Large noble household needs far more than personal barley + 2 bushels -> hospitality draws EXACTLY 2!
    let mut partial = hospitality_world(&rules, 2);
    let p2_id = partial.places[0].pops[2].id;
    partial
        .contracts
        .records
        .retain(|_, record| record.parties[1] != p2_id);
    set_pop_people(&mut partial.places[0].pops[0], 100, 100);
    set_pop_people(&mut partial.places[0].pops[1], 2, 0);
    set_pop_people(&mut partial.places[0].pops[2], 3, 0);
    let mut farm2 = make_building(
        &rules,
        "farm",
        &farm_ml,
        3,
        vec![0; rules.herd_species.len()],
    );
    assert!(farm2.employment[1].add_sex_job("peasant_labour", Sex::Man, 2));
    assert!(farm2.employment[2].add_sex_job("peasant_labour", Sex::Man, 3));
    farm2.stock[oats] = 5;
    add_building(&mut partial.places[0], farm2);
    fund_own_pass1(&mut partial, 1);
    fund_own_pass1(&mut partial, 2);

    crate::run_daily_consumption(&rules, &mut partial, date(768, 12, 2)).unwrap();
    assert_eq!(
        partial.places[0].buildings[0].stock[oats], 3,
        "40% co-owner draws exactly its 2-bushel allowance out of 5, leaving co-owner's 3 untouched"
    );
    assert!(partial.places[0].pops[0].consumption.last_food_eaten >= 2 * oats_kcal);

    // 3. Storehouse: client draws ONLY from its own storehouse account, never communal or another pop's account.
    let mut store_state = hospitality_world(&rules, 2);
    let s2_id = store_state.places[0].pops[2].id;
    store_state
        .contracts
        .records
        .retain(|_, record| record.parties[1] != s2_id);
    set_pop_people(&mut store_state.places[0].pops[0], 100, 100);
    set_pop_people(&mut store_state.places[0].pops[1], 1, 0);
    set_pop_people(&mut store_state.places[0].pops[2], 1, 0);
    let mut storehouse = make_building(
        &rules,
        "storehouse",
        &[],
        3,
        vec![0; rules.herd_species.len()],
    );
    storehouse.levels = 1;
    storehouse.units = 1;
    let mut accounts = crate::StorehouseAccounts {
        communal: vec![0; rules.goods.len()],
        pops: vec![vec![0; rules.goods.len()]; 3],
    };
    accounts.communal[oats] = 10;
    accounts.pops[1][oats] = 1;
    accounts.pops[2][oats] = 10;
    storehouse.stock[oats] = 21;
    storehouse.storehouse_accounts = Some(accounts);
    add_building(&mut store_state.places[0], storehouse);
    fund_own_pass1(&mut store_state, 1);
    fund_own_pass1(&mut store_state, 2);

    crate::run_daily_consumption(&rules, &mut store_state, date(768, 12, 2)).unwrap();
    let acc = store_state.places[0].buildings[0]
        .storehouse_accounts
        .as_ref()
        .unwrap();
    assert_eq!(
        acc.pops[1][oats], 0,
        "client spent its own storehouse account"
    );
    assert_eq!(
        acc.communal[oats], 10,
        "hospitality never touches communal storehouse stock"
    );
    assert_eq!(
        acc.pops[2][oats], 10,
        "hospitality never touches another pop's storehouse account"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Tests 1 December full-allowance and partial-allowance render-then-hospitality flows together."
)]
fn december_first_render_and_hospitality_share_one_daily_building_allowance() {
    let rules = fixtures::shipped();
    let oats = good_index(&rules, "oats");
    let barley = good_index(&rules, "barley");
    let barley_kcal = rules.goods[barley].kcal;
    let oats_res = Resource::Good(u32::try_from(oats).unwrap());
    let farm_def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let farm_crop = farm_def
        .methods
        .iter()
        .position(|m| m.id == "mixed_farming")
        .unwrap();
    let mut farm_ml = vec![0; farm_def.methods.len()];
    farm_ml[farm_crop] = 1;

    let run_case = |render_oats: u64, owned: bool| -> (u64, u16) {
        let mut state = hospitality_world(&rules, 2);
        let p2_id = state.places[0].pops[2].id;
        // Replace pop 1's bare contract with a real base_clientship whose 1 December due render is `render_oats`.
        state.contracts.records.clear();
        let start = date(768, 11, 1);
        let term = OrderedBundle::new(vec![BundleItem {
            resource: oats_res,
            value: contracts::TermItem {
                // At rate_pm = 20 (2%), base_millionths = render_oats * 50_000_000 accrues exact `render_oats`.
                base_millionths: u128::from(render_oats) * 50_000_000,
                arrears: 0,
                carry: contracts::TermCarry::default(),
            },
        }])
        .unwrap();
        state
            .contracts
            .insert(Contract {
                kind: "base_clientship".to_owned(),
                parties: [state.places[0].pops[0].id, state.places[0].pops[1].id],
                start: GameTime::from_date(start).unwrap().hours(),
                number: 0,
                schedule: Schedule::new(start, Period::Monthly, Some(84)).unwrap(),
                directions: vec![
                    Direction {
                        given_value: 0,
                        value_ahead: 0,
                        payer: 0,
                        initial: OrderedBundle::default(),
                        final_payment: OrderedBundle::default(),
                        term: OrderedBundle::default(),
                        principal: OrderedBundle::default(),
                        rate_pm: 0,
                        term_due_once: false,
                    },
                    Direction {
                        given_value: 0,
                        value_ahead: 0,
                        payer: 1,
                        initial: OrderedBundle::default(),
                        final_payment: OrderedBundle::default(),
                        term,
                        principal: OrderedBundle::default(),
                        rate_pm: 20,
                        term_due_once: false,
                    },
                ],
            })
            .unwrap();
        assert_ne!(p2_id, state.places[0].pops[1].id);

        // Large lord (400 people) so hospitality wants far more than client's remaining personal barley.
        set_pop_people(&mut state.places[0].pops[0], 200, 200);
        set_pop_people(&mut state.places[0].pops[1], 2, 0);
        set_pop_people(&mut state.places[0].pops[2], 2, 0);
        // 50/50 co-owned farm with 10 bushels of oats -> client's daily allowance is 5 bushels.
        let mut farm = make_building(
            &rules,
            "farm",
            &farm_ml,
            3,
            vec![0; rules.herd_species.len()],
        );
        assert!(farm.employment[1].add_sex_job("peasant_labour", Sex::Man, 2));
        assert!(farm.employment[2].add_sex_job("peasant_labour", Sex::Man, 2));
        farm.stock[oats] = 10;
        add_building(&mut state.places[0], farm);

        // Give both peasant pops enough personal barley to clear Pass 1 without drawing the farm.
        for pop_idx in [1, 2] {
            let burn = crate::food_energy::household_burn(&rules, &state.places[0], pop_idx)
                .unwrap()
                .total;
            let target: u64 = burn * u64::from(rules.food_energy.target_min_days);
            state.places[0].pops[pop_idx].stock[barley] = target.div_ceil(barley_kcal);
        }

        let dec1 = date(768, 12, 1);
        let now = GameTime::from_date(dec1).unwrap().hours();
        let contract_stages = if owned {
            let (updated, _, stages) =
                contracts::run_noon_stage_owned(&rules, state, dec1, &BTreeMap::new(), now)
                    .unwrap();
            state = updated;
            stages
        } else {
            contracts::run_noon_stage_traced_with_stages(
                &rules,
                &mut state,
                dec1,
                &BTreeMap::new(),
                now,
            )
            .unwrap()
            .1
        };
        assert_eq!(
            state.places[0].buildings[0].stock[oats],
            10 - render_oats,
            "1 December render debited {render_oats} oats from the co-owned farm"
        );
        let prices = vec![state.places[0].prices_milli.clone()];
        let mut segments = Vec::new();
        crate::daily_consumption::run_noon_consumption(
            &rules,
            &mut state,
            dec1,
            &prices,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            Some(&mut segments),
            contract_stages,
        )
        .unwrap();
        assert!(segments[0].reconciles());
        state.supper.finish_noon(&rules, &state.places).unwrap();
        assert_eq!(state.places[0].buildings[0].stock[oats], 10 - render_oats);
        let bytes = state.to_bytes().unwrap();
        let mut saved = EconomyState::from_bytes(&bytes).unwrap();
        crate::rehydrate_market_prices(&rules, &mut saved).unwrap();
        for (place, original) in saved.places.iter_mut().zip(&state.places) {
            place.prices_milli.clone_from(&original.prices_milli);
        }
        let supper = Date { hour: 18, ..dec1 };
        let first = crate::run_supper(&rules, &mut state, supper, &BTreeMap::new()).unwrap();
        let replay = crate::run_supper(&rules, &mut saved, supper, &BTreeMap::new()).unwrap();
        assert_eq!(first, replay);
        assert_eq!(state.to_bytes().unwrap(), saved.to_bytes().unwrap());
        assert!(first.1.iter().all(crate::daily_ledger::Segment::reconciles));
        let client_id = state.places[0].pops[1].id;
        (
            state.places[0].buildings[0].stock[oats],
            state.contracts.credit[&client_id].value(),
        )
    };

    // Full 5-bushel allowance used by render -> hospitality draws 0 additional bushels (farm stays at 5).
    let (farm_after_full, credit_after_full) = run_case(5, false);
    assert_eq!(run_case(5, true), (farm_after_full, credit_after_full));
    assert_eq!(
        farm_after_full, 5,
        "after 5-oat render exhausts daily allowance, hospitality must not touch co-owner's 5 oats"
    );
    assert!(credit_after_full < 500);

    // Partial 3-bushel render leaves 2 bushels in the allowance -> hospitality draws at most 2 (farm stays at 5).
    let (farm_after_partial, credit_after_partial) = run_case(3, false);
    assert_eq!(
        run_case(3, true),
        (farm_after_partial, credit_after_partial)
    );
    assert_eq!(
        farm_after_partial, 5,
        "after 3-oat render, hospitality draws only the remaining 2-bushel allowance, leaving 5 untouched"
    );
}

#[test]
fn ck622_remote_hospitality_uses_evening_census_and_december_dates() {
    let rules = fixtures::shipped();
    for day in [1, 10, 11] {
        let mut state = cross_place_hospitality(&rules);
        let noon = date(768, 12, day);
        let prices = state
            .places
            .iter()
            .map(|place| place.prices_milli.clone())
            .collect::<Vec<_>>();
        let (_, ledger) = crate::daily_consumption::run_noon_consumption(
            &rules,
            &mut state,
            noon,
            &prices,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            None,
            None,
        )
        .unwrap();
        assert_eq!(ledger.kcal_eaten, 0);
        assert_eq!(state.places[0].pops[0].consumption.last_food_eaten, 0);
        state.supper.finish_noon(&rules, &state.places).unwrap();
        let evening = Date { hour: 18, ..noon };
        let (meal, segments) =
            crate::run_supper(&rules, &mut state, evening, &BTreeMap::new()).unwrap();
        let lord = &state.places[0].pops[0].consumption;
        assert_eq!(lord.last_food_eaten > 0, day <= 10);
        if day <= 10 {
            assert_eq!(lord.last_food_eaten, lord.last_food_burn.div_ceil(2));
        }
        assert!(meal.kcal_eaten > 0);
        assert!(
            segments
                .iter()
                .all(crate::daily_ledger::Segment::reconciles)
        );
    }
}

/// A lord and a household of peasants own a farm by halves. His clients feed him, so the evening's pass goes past him (CK-744).
#[test]
fn ck744_a_lord_without_a_supper_of_his_own_keeps_his_share_wherever_he_stands() {
    let mut rules = fixtures::shipped();
    let oats = good_index(&rules, "oats");
    let barley = good_index(&rules, "barley");
    // Each seeks more than the farm holds, the lord too when nobody feeds him.
    rules.goods[oats].kcal = 1;
    for good in &mut rules.goods {
        good.volume_ml = 1;
        good.pop_limit_milli = 1_000_000_000;
    }
    for (lord, peasants, fed) in [(0, 2, true), (2, 0, true), (0, 2, false), (2, 0, false)] {
        let mut state = hospitality_world(&rules, 2);
        let stranger = state.places[0].pops[2].id;
        state
            .contracts
            .records
            .retain(|_, record| record.parties[1] != stranger);
        if lord == 2 {
            state.places[0].pops.swap(0, 2);
        }
        let place = &mut state.places[0];
        let farm = crate::swap_tests::add_building(&rules, place, "farm", 1);
        crate::swap_tests::own(place, farm, lord, 1);
        crate::swap_tests::own(place, farm, peasants, 1);
        place.buildings[farm].stock[oats] = 1_000;
        if fed {
            place.pops[1].stock[barley] = 10_000;
        }
        crate::run_daily_consumption(&rules, &mut state, date(768, 12, 2)).unwrap();
        let place = &state.places[0];
        let own = &place.pops[peasants];
        let opened = own.consumption.last_food_eaten + own.consumption.pantry_kcal[oats];
        assert_eq!(own.stock[oats] + opened, 500);
        // The meal his clients leave uncovered is outside the pass, and he may take all that is there.
        assert_eq!(place.buildings[farm].stock[oats], if fed { 500 } else { 0 });
    }
}

/// A lord's place, and another where his client owns a farm with a curer and `fish` pounds of fish.
fn lord_and_curer(rules: &Rules, fish: u64) -> EconomyState {
    let mut state = hospitality_world(rules, 1);
    let mut seat = state.places.remove(0);
    let mut home = seat.clone();
    let client = seat.pops.pop().unwrap();
    home.id = "strand".into();
    home.pops = vec![client];
    let farm = crate::swap_tests::add_building(rules, &mut home, "farm", 1);
    crate::swap_tests::own(&mut home, farm, 0, 2);
    let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = kind.unwrap().methods.iter();
    let curing = methods.position(|method| method.id == "fish_curing");
    let building = &mut home.buildings[farm];
    building.method_levels.fill(0);
    building.method_levels[curing.unwrap()] = 1;
    crate::tests::sync_levels(rules, building);
    for (id, units) in [("white_fish", fish), ("sea_salt", 50), ("hardwood", 20)] {
        building.stock[good_index(rules, id)] = units;
    }
    for (id, units) in [("oats", 100), ("hardwood", 400)] {
        home.pops[0].stock[good_index(rules, id)] = units;
    }
    crate::tests::prepare_test_people(&mut home);
    state.places = vec![seat, home];
    fixtures::seed_planning_cells(&mut state);
    state
}

#[test]
fn a_lord_eats_of_the_fish_that_his_clients_curer_and_helpings_left() {
    use crate::daily_consumption::{ConsumptionPhase, run_consumption_phase};
    let mut rules = fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    fixtures::enrich(&mut rules, "oats");
    let fish = good_index(&rules, "white_fish");
    // The lord eats by the client's diet, so the client eats fish too.
    let diet = BTreeMap::from([("oats".into(), 500), ("fish".into(), 500)]);
    rules.diet_profiles.insert("peasant".into(), diet);
    // A cold home takes the farm's fuel first, so this curer needs none.
    let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    let mut methods = farm.unwrap().methods.iter_mut();
    let curing = methods.find(|method| method.id == "fish_curing").unwrap();
    let fuel = crate::RecipeInput::Class("fuel".into());
    for recipe in &mut curing.recipes {
        recipe.extra_inputs.retain(|extra| extra.input != fuel);
    }
    let mut state = lord_and_curer(&rules, 2000);
    let at = |hour| Date {
        year: 768,
        month: 12,
        day: 2,
        hour,
    };
    crate::run_noon_economy(&rules, &mut state, at(12)).unwrap();
    for hour in 12..18 {
        crate::run_trade_hour(&rules, &mut state, at(hour)).unwrap();
    }
    let before = state.clone();
    let (ledger, rows) = crate::run_supper(&rules, &mut state, at(18), &BTreeMap::new()).unwrap();
    assert_eq!(rows.len(), 8);
    let opened = |row: &crate::daily_ledger::Segment, from: &str| row.left[from][fish];
    // The curer works on what the client's plate left. The lord eats after it, of what the client then has, and what is opened for him is
    // booked at the client's place.
    assert!(opened(&rows[6], "inputs opened") > 0);
    let client = (state.places[1].id.clone(), state.places[1].pops[0].id);
    let [_, lords] = &ledger.pantry_meals[&client][..] else {
        panic!("the client's meal and the lord's");
    };
    let lord = &state.places[0].pops[0];
    let eaten: u128 = lords.eaten_kcal.iter().sum();
    assert_eq!(eaten, u128::from(lord.consumption.last_food_eaten));
    let taken = |good: &str| lords.opened_units[good_index(&rules, good)];
    let fishes = (taken("white_fish"), taken("cured_fish"));
    assert!(fishes.0 + fishes.1 > 0, "{fishes:?} of {eaten} kcal");
    for (all, one) in rows[7].left["goods opened"].iter().zip(&lords.opened_units) {
        assert!(all >= one);
    }
    assert!(rows[..4].iter().all(|row| row.closing == rows[0].opening));

    let saved = &before.supper.pending.as_ref().unwrap().places;
    let prices: Vec<_> = before
        .places
        .iter()
        .map(|place| saved[&place.id].prices.clone())
        .collect();
    let mut again = before.clone();
    let mut serial = Vec::new();
    run_consumption_phase(
        &rules,
        &mut again,
        at(18),
        &prices,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        Some(&mut serial),
        None,
        false,
        ConsumptionPhase::Supper,
    )
    .unwrap();
    assert!((again, serial) == (state, rows));
}

#[test]
fn a_lord_in_winter_fills_a_gap_on_his_plate_in_proportion() {
    let mut rules = fixtures::shipped();
    let [oats, cheese, ale] = ["oats", "cow_cheese", "ale"].map(|id| good_index(&rules, id));
    let diet = [("oats", 400), ("dairy", 200), ("fish", 400)];
    let diet = diet.map(|(id, share)| (id.to_owned(), share));
    rules.diet_profiles.insert("noble".into(), diet.into());
    let mut state = hospitality_world(&rules, 1);
    // The client has little more than it eats itself.
    let place = &mut state.places[0];
    set_pop_people(&mut place.pops[1], 1, 0);
    let burn = crate::food_energy::household_burn(&rules, place, 1).unwrap();
    let mut pantry = vec![0; rules.goods.len()];
    pantry[oats] = burn.total / 2 + 1000;
    place.pops[1].consumption.pantry_kcal = pantry.clone();
    // The lord has no fish. His oats have no vitamin A, his cheese has it, and his ale would spoil.
    (pantry[oats], pantry[cheese], pantry[ale]) = (600_000, 60_000, 300);
    place.pops[0].consumption.pantry_kcal = pantry;
    let mut before = place.pops[0].clone();
    let diet = crate::food_energy::meal_diet(&rules, place, 0, &place.prices_milli, None);

    crate::run_daily_consumption(&rules, &mut state, date(768, 12, 4)).unwrap();
    let lord = &state.places[0].pops[0].consumption;
    let own: u64 = [oats, cheese, ale]
        .iter()
        .map(|&good| before.consumption.pantry_kcal[good] - lord.pantry_kcal[good])
        .sum();
    assert!(own > 0 && own < lord.last_food_eaten);
    let eaten =
        crate::food_energy::eat_kcal_with_diet(&rules, &mut before, own, diet.as_ref()).unwrap();
    assert_eq!(lord.pantry_kcal, before.consumption.pantry_kcal);
    assert_eq!(eaten[ale], 300);
    // By the rule of his own supper all of the gap would be cheese.
    assert!(
        eaten[cheese] < u128::from(own / 3),
        "{} of {own}",
        eaten[cheese]
    );
}

#[test]
fn ck895_what_the_clients_give_counts_before_the_lords_own_grain() {
    let rules = crate::food_plan::tests::marked();
    let [oats, meal] = ["oats", crate::food_plan::tests::OAT_MEAL].map(|id| good_index(&rules, id));
    let evening = |meals: u64| {
        let mut state = hospitality_world(&rules, 1);
        let place = &mut state.places[0];
        place.pops[0].stock[oats] = 5;
        // The client eats of it too, so that little or much is left for the guest.
        place.pops[1].stock[meal] = meals;
        let burn = crate::food_energy::household_burn(&rules, place, 0).unwrap();
        crate::run_daily_consumption(&rules, &mut state, date(768, 12, 4)).unwrap();
        let lord = &state.places[0].pops[0];
        let value = rules.goods[oats].food_value();
        let raw = (5 - lord.stock[oats]) * value - lord.consumption.pantry_kcal[oats];
        (raw, lord.consumption.last_food_eaten, burn.total)
    };
    // With nothing from the client the lord eats half a day of raw oats.
    let (raw, eaten, burn) = evening(0);
    assert_eq!((raw, eaten), (burn / 2, burn / 2));
    // With plenty none of it.
    let (raw, eaten, _) = evening(500);
    assert!(raw == 0 && eaten >= burn / 2, "{raw} {eaten}");
}
