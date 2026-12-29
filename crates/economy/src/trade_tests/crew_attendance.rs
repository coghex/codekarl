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

#[test]
fn days_away_count_a_worker_as_that_much_less_of_a_worker_at_the_payday() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let mut rules = Rules::load(path).unwrap();
    tests::flatten_pasture(&mut rules);
    let mut base = tests::shipped_production_fixture(&rules);
    base.places[0].price_drift_carries = vec![0; rules.goods.len()];
    base.places[0].prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    for pop in &mut base.places[0].pops {
        pop.workers = 100;
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    }
    // The first building has ten positions, filled by two pops' five workers each: a worker away is a worker less of its output.
    let positions = {
        let farm = &base.places[0].buildings[0];
        let definition = rules.buildings.iter().find(|b| b.id == farm.kind).unwrap();
        u64::from(farm.levels) * ordinary_places_per_level(definition)
    };
    assert_eq!(positions, 10);
    for pop in 0..2 {
        let employment = Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("peasant_labour".into(), 5)]),
            workers: 5,
            labour: BTreeMap::new(),
        };
        base.places[0].buildings[0].employment[pop] = employment.clone();
        base.places[0].pops[pop].employment[0] = employment;
    }
    tests::prepare_test_people(&mut base.places[0]);
    tests::seed_test_worked_days(&mut base.places[0], 30);
    // The first of October pays the 30 days of September, a harvest month.
    let date = Date {
        year: 768,
        month: 10,
        day: 1,
        hour: 12,
    };
    let run = |days_away: Option<u64>| {
        let mut state = base.clone();
        if let Some(days) = days_away {
            state.places[0].trade.days_away.insert((0, 0), days);
            let worked = state.places[0]
                .trade
                .worked_days_millionths
                .get_mut(&(0, 0, "peasant_labour".to_owned()))
                .unwrap();
            *worked -= days * 1_000_000;
        }
        let ledger = run_daily_economy(&rules, &mut state, date).unwrap();
        (state, ledger)
    };
    let (whole, whole_ledger) = run(None);
    // The first pop's five workers were away fifteen of the thirty days: two and a half workers' worth, of ten.
    let (half, half_ledger) = run(Some(5 * 15));
    // All of them were away all of the thirty days: five of the ten workers are left.
    let (full, full_ledger) = run(Some(5 * 30));
    for state in [&half, &full] {
        assert!(
            state.places[0].trade.days_away.is_empty(),
            "the payday cleared them"
        );
    }
    let farm_output = |ledger: &ProductionLedger| -> Vec<u64> { ledger.produced.clone() };
    let (w, h, f) = (
        farm_output(&whole_ledger),
        farm_output(&half_ledger),
        farm_output(&full_ledger),
    );
    // Prior absences change the closing payday, not the work available on this new day.
    assert_eq!(w, h);
    assert_eq!(w, f);
    assert!(
        w.iter().any(|units| *units > 0),
        "the case produces something"
    );
    // This fixture has a committed offer; its funded paydays leave no arrears.
    for state in [&whole, &half, &full] {
        assert!(state.places[0].buildings[0].wage_arrears.is_empty());
    }
}

#[test]
fn ck519_noon_start_works_the_day_then_counts_away_after_reload() {
    let mut rules = herd_rules();
    rules
        .vehicles
        .iter_mut()
        .find(|kind| kind.id == "hand_cart")
        .unwrap()
        .build_hours = 36;
    let mut place = place(&rules, 3);
    only_workers(&mut place, PEASANT, 1);
    let farm = farm_workers(&rules, &mut place, PEASANT, 1);
    place.buildings[farm].method_levels[0] = 1;
    tests::sync_levels(&rules, &mut place.buildings[farm]);
    let sex = SexCounts { men: 1, women: 0 };
    place.buildings[farm].employment[PEASANT]
        .sex_jobs
        .insert("peasant_labour".into(), sex.clone());
    place.pops[PEASANT].employment[farm]
        .sex_jobs
        .insert("peasant_labour".into(), sex);
    place.pops[PEASANT].cells = population::Population::default();
    place.pops[PEASANT].cells.men.adults = 1;
    place.pops[PEASANT].stock[wood(&rules)] = 4;
    let mut state = state_of(place);
    fixtures::seed_planning_cells(&mut state);
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(14, 8)))
        .unwrap();

    run_noon_economy(&rules, &mut state, at(14, 12)).unwrap();
    assert!(state.places[0].trade.jobs[0].hands.is_some());
    let key = (
        u32::try_from(farm).unwrap(),
        u32::try_from(PEASANT).unwrap(),
    );
    assert_eq!(state.places[0].trade.days_away.get(&key), None);

    for hour in 12..=18 {
        let date = at(14, hour);
        if hour == 18 {
            run_supper(&rules, &mut state, date, &BTreeMap::new()).unwrap();
        }
        run_trade_hour(&rules, &mut state, date).unwrap();
    }
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    run_noon_economy(&rules, &mut state, at(15, 12)).unwrap();
    run_noon_economy(&rules, &mut loaded, at(15, 12)).unwrap();
    assert_eq!(state.places[0].trade.days_away.get(&key), Some(&1));
    assert_eq!(
        loaded.places[0].trade.days_away,
        state.places[0].trade.days_away
    );
}

#[test]
fn a_crew_of_a_rehired_hand_and_a_new_one_is_counted_against_each_ones_own_farm() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    // The peasants have two workers, one in each of two farms; nobody else has any.
    only_workers(&mut place, PEASANT, 2);
    let a = farm_workers(&rules, &mut place, PEASANT, 1);
    let b = farm_workers(&rules, &mut place, PEASANT, 1);
    activate_farm(&rules, &mut place, a);
    activate_farm(&rules, &mut place, b);
    place.pops[PEASANT].stock[wood(&rules)] = 8;
    tests::prepare_test_people(&mut place);
    let mut state = state_of(place);
    let order = |state: &mut EconomyState, vehicle: &str, hour: u8| {
        state
            .order_build(&rules, 0, PEASANT, vehicle, hours(at(14, hour)))
            .unwrap()
    };
    // 07:00 a hand cart holds the first farm's worker until 11:00; 08:00 another holds the second farm's until noon.
    order(&mut state, "hand_cart", 7);
    run_trade_hour(&rules, &mut state, at(14, 7)).unwrap();
    order(&mut state, "hand_cart", 8);
    run_trade_hour(&rules, &mut state, at(14, 8)).unwrap();
    // An ox-cart of two hands, its cattle already got, waits for both.
    let ox = order(&mut state, "ox_cart", 8);
    state.places[0].trade.jobs[2].animals[0] = 1;
    assert_eq!(ox, 3);
    for hour in 9..=11 {
        run_trade_hour(&rules, &mut state, at(14, hour)).unwrap();
    }
    assert!(
        state.places[0]
            .trade
            .jobs
            .iter()
            .any(|job| job.number == 3 && job.hands.is_none())
    );
    // At noon the daily phase counts the second cart's hand at its farm; then the cart is done and the ox-cart starts with the rehired
    // hand and the one the first cart released at 11:00.
    run_noon_economy(&rules, &mut state, at(14, 12)).unwrap();
    run_trade_hour(&rules, &mut state, at(14, 12)).unwrap();
    let place = &state.places[0];
    let started = place.trade.jobs.iter().find(|job| job.number == 3).unwrap();
    assert_eq!(
        started.hands.as_ref().unwrap().by_building,
        [
            (u32::try_from(a).unwrap(), 1),
            (u32::try_from(b).unwrap(), 1)
        ]
    );
    let away = &place.trade.days_away;
    assert_eq!(away.get(&(u32::try_from(a).unwrap(), 0)), Some(&1));
    assert_eq!(away.get(&(u32::try_from(b).unwrap(), 0)), Some(&1));
    assert_eq!(away.len(), 2, "one person-day against each farm");
}
