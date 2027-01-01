//! Tests for market prices.

use super::*;

#[test]
fn ck462_daily_market_drops_a_missing_good_on_its_365th_day() {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 1);
    place.buildings.clear();
    place.pops[0].employment.clear();
    place.pops[0].stock.fill(0);
    let wine = fixtures::good(&rules, "wine");
    let key = u32::try_from(wine).unwrap();
    place.market.enter(key, rules.goods[wine].base_price * 1000);
    place.market.0.get_mut(&key).unwrap().absent_days = 364;
    let culture = place.pops[0].culture.clone();
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let entries = culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    let mut state = fixtures::world(vec![place]);
    state.culture_goods.insert(culture, entries);
    state = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 2,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(state.places[0].market.price(key), None);
    assert_eq!(
        state.places[0].prices_milli[wine],
        rules.goods[wine].base_price * 1000
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Constructs a full waiting-caravan fixture to verify away-cohort preservation through noon staging."
)]
fn daily_price_step_preserves_away_caravan_cohort_during_noon_staging() {
    let rules = fixtures::rules();
    let oats = fixtures::good(&rules, "oats");
    let date = Date {
        year: 768,
        month: 10,
        day: 2,
        hour: 12,
    };
    let now = ck_sim::GameTime::from_date(date).unwrap().hours();

    let mut home = fixtures::place(&rules, 1);
    home.id = "home".into();
    home.now = ck_sim::GameTime::from_hours(now);
    // Keep 3 adult men in the household and send 2 away on a waiting caravan (1 present vs 3 total).
    home.pops[0].cells = population::Population::default();
    home.pops[0].cells.men.adults = 3;
    home.pops[0].workers = 3;
    home.pops[0].dependents = 0;
    let away = 2_u64;
    home.pops[0].stock.fill(0);
    home.pops[0].consumption.pantry_kcal.fill(0);
    home.pops[0].consumption.hearth_milli = 100_000_000;
    home.pops[0].clothing_state.balance_tenths = 100_000_000;
    // Stock oats sufficient for 1 present adult (with surplus) but short for 3 adults.
    home.pops[0].stock[oats] = 400;
    home.buildings.clear();

    let mut dest = fixtures::place(&rules, 1);
    dest.id = "dest".into();
    dest.now = ck_sim::GameTime::from_hours(now);
    dest.buildings.clear();

    let mut plan = expedition_tests::the_plan(&rules, 4, 100);
    plan.vehicles.clear();
    plan.cargo.fill(0);
    plan.wanted.fill(0);
    plan.people = vec![(0, away)];
    plan.supplies.fill(0);
    let away_row = away::AwayRow {
        building: None,
        job: None,
        sex: population::Sex::Man,
        count: away,
        flagged: 0,
        disease: BTreeMap::new(),
        conditions: BTreeMap::new(),
        plague: [0, 0, 0, 0],
    };
    home.trade.expeditions.push(Expedition {
        conditions: herd_condition::Conditions::default(),
        received_conditions: herd_condition::Conditions::default(),
        number: 1,
        trader: 0,
        food: plan.planning_food.clone(),
        cargo: vec![0; rules.goods.len()],
        supplies: plan.supplies.clone(),
        plan,
        groups: vec![Group {
            pop: 0,
            count: away,
            by_building: Vec::new(),
            rows: vec![away_row],
            paid: Vec::new(),
        }],
        vehicles: Vec::new(),
        fleece: BTreeMap::new(),
        gone: false,
        fed: None,
        phase: Phase::Waiting,
        traded: false,
        received: vec![0; rules.goods.len()],
        received_live: vec![0; rules.goods.len()],
        received_spoilage: spoilage::Ages::default(),
        sold: vec![0; rules.goods.len()],
        homeward_load: vec![0; rules.goods.len()],
        market_packed_cargo: vec![0; rules.goods.len()],
        market_packed_supplies: vec![0; rules.goods.len()],
        market_appended: vec![0; rules.goods.len()],
        market_departure_bought: vec![0; rules.goods.len()],
        market_departure_supplies: vec![0; rules.goods.len()],
        received_fleece: BTreeMap::new(),
        cargo_spoilage: spoilage::Ages::default(),
        leg: 0,
        done: ck_sim::exact_ratio::ExactRatio::default(),
        pace_pm: 1000,
        limiter: Limiter::Walkers,
        reckoned: Vec::new(),
        reckoned_cargo: Vec::new(),
        reckoned_mode: Mode::Land,
        left: 0,
        arrived: Some(now - 1),
        daily: false,
        loaded: vec![0; rules.goods.len()],
    });

    // Compare expected orders (with adult men away) vs buggy orders (all residents counted home).
    let (expected_orders, expected_pops) =
        daily_market_orders_with_pop_orders(&rules, &home, &home, None, None).unwrap();
    let mut all_present = home.clone();
    all_present.trade.expeditions.clear();
    let (wrong_orders, _) =
        daily_market_orders_with_pop_orders(&rules, &all_present, &all_present, None, None)
            .unwrap();
    assert_ne!(
        (
            expected_orders.buy_units[oats],
            expected_orders.sell_units[oats]
        ),
        (wrong_orders.buy_units[oats], wrong_orders.sell_units[oats]),
        "fixture must distinguish away-cohort orders from full-cohort orders"
    );

    let mut expected_place = home.clone();
    apply_daily_price_step(
        &rules,
        &mut expected_place,
        false,
        expected_orders.clone(),
        expected_pops,
    )
    .unwrap();

    let mut state = fixtures::world(vec![home, dest]);
    state.trade.expeditions = 1;
    run_daily_economy(&rules, &mut state, date).unwrap();

    let actual_orders = state.places[0]
        .last_market_orders
        .as_ref()
        .expect("daily price step saved market orders");
    assert_eq!(
        actual_orders.buy_units[oats],
        expected_orders.buy_units[oats]
    );
    assert_eq!(
        actual_orders.sell_units[oats],
        expected_orders.sell_units[oats]
    );
    assert_eq!(
        state.places[0].prices_milli[oats],
        expected_place.prices_milli[oats]
    );
    assert!(!has_staged_away(&state.places[0]));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Verifies day-1 single price step, closing payday settlement, arrears, offers, and retained non-owner employment."
)]
fn day_one_price_movement_keeps_payday_settlement_offers_and_hiring_consistent() {
    let mut rules = shipped_rules();
    let oats = fixtures::good(&rules, "oats");
    let monastery_def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "monastery")
        .unwrap();
    // Low labour share with ample year-round revenue makes commit_wage_offers_for_days pin the
    // committed offer to the exact minimum-wage floor (`floor = min_wage`, `share < floor < cap`).
    monastery_def.labour_share_pm = 1;
    let garden_idx = monastery_def
        .methods
        .iter()
        .position(|method| method.id == "monastic_garden")
        .unwrap();
    let garden = &mut monastery_def.methods[garden_idx];
    garden.grows = false;
    garden.gear_annual_milli.clear();
    garden.jobs[0].places = 2;
    garden.annual_output = BTreeMap::from([("white_fish".into(), 2_000)]);
    garden.made_by = BTreeMap::from([("white_fish".into(), "monks".into())]);
    garden.score_share_pm = BTreeMap::from([("white_fish".into(), 1_000)]);
    if let Some(forms) = rules.building_costs.get_mut("monastery") {
        for cost in forms.values_mut() {
            *cost = BuildingCost {
                work_days: 1,
                ..BuildingCost::default()
            };
        }
    }
    rules.invalidate_derived_caches();

    let date = Date {
        year: 768,
        month: 10,
        day: 1,
        hour: 12,
    };
    let now = ck_sim::GameTime::from_date(date).unwrap().hours();

    let mut place = fixtures::place(&rules, 3);
    place.now = ck_sim::GameTime::from_hours(now);
    for (index, item) in rules.goods.iter().enumerate() {
        place.prices_milli[index] = item.base_price * 4_000;
    }
    let opening_oats = rules.goods[oats].base_price * 500;
    place.prices_milli[oats] = opening_oats;
    place.price_drift_carries.fill(0);
    let owner_pop = 1_usize; // clergy owns the monastery
    let worker_pop = 2_usize; // labourer is a hired non-owner worker
    let wool = fixtures::good(&rules, "wool");
    for (idx, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(idx + 1).unwrap();
        pop.stock.fill(0);
        // Non-food surplus funds large oats buy orders so day-1 price drifts upward.
        pop.stock[wool] = 50_000;
        pop.consumption.pantry_kcal.fill(0);
        pop.consumption.hearth_milli = 100_000_000;
        pop.clothing_state.balance_tenths = 100_000_000;
    }
    let monastery = swap_tests::add_building(&rules, &mut place, "monastery", 1);
    place.buildings[monastery].method_levels[garden_idx] = 1;
    place.buildings[monastery].level_records.push(level(
        0,
        u32::try_from(garden_idx).unwrap(),
        None,
        13,
    ));
    place.buildings[monastery].stock.fill(0);
    place.buildings[monastery].stock[oats] = 20;
    assert!(
        place.buildings[monastery].employment[owner_pop].add_sex_job(
            "monks",
            population::Sex::Man,
            1
        )
    );
    place.pops[owner_pop].employment[monastery] =
        place.buildings[monastery].employment[owner_pop].clone();
    assert!(
        place.buildings[monastery].employment[worker_pop].add_sex_job(
            "monks",
            population::Sex::Man,
            1
        )
    );
    place.pops[worker_pop].employment[monastery] =
        place.buildings[monastery].employment[worker_pop].clone();
    prepare_test_people(&mut place);

    // Calibrate monastic_garden annual oats output so an opening-price offer clears min_opening
    // but would fall below min_moved (firing worker_pop if offers and hiring disagreed on price).
    let opening_prices = place.prices_milli.clone();
    let min_opening = ck_economy_world::wages::pop_minimum_wage(
        &rules,
        &opening_prices,
        &place.pops[worker_pop],
        &place.pops[worker_pop].kind,
    )
    .unwrap();
    let mut probe = fixtures::world(vec![place.clone()]);
    update_daily_prices_at(&rules, &mut probe, now, &BTreeMap::new()).unwrap();
    let moved_prices = probe.places[0].prices_milli.clone();
    let moved_oats = moved_prices[oats];
    assert!(
        moved_oats > opening_oats,
        "day-1 demand must move oats price upward"
    );
    let min_moved = ck_economy_world::wages::pop_minimum_wage(
        &rules,
        &moved_prices,
        &place.pops[worker_pop],
        &place.pops[worker_pop].kind,
    )
    .unwrap();
    assert!(
        min_moved > min_opening,
        "price move must raise minimum-wage eligibility threshold"
    );

    // Confirm an opening-price offer lands at min_opening < min_moved (which would fire worker_pop
    // if offers used opening prices while afternoon monthly hiring checked moved prices).
    let mut opening_check = place.clone();
    let quality = FarmlandQuality::uniform(rules.fertility_reference_pm);
    wage_offers::commit_wage_offers_for_days(
        &rules,
        &mut opening_check,
        None,
        date.month,
        31,
        &quality,
    )
    .unwrap();
    let offer_at_opening = opening_check.buildings[monastery].wage_offers["monks"];
    assert_eq!(offer_at_opening, min_opening);
    assert!(offer_at_opening < min_moved);

    // Choose a claim that settles 2 whole units at opening_oats but only 1 whole unit at moved_oats.
    let claim = 2 * opening_oats + (moved_oats - opening_oats) / 2;
    assert_eq!(claim / opening_oats, 2);
    assert_eq!(claim / moved_oats, 1);
    let worker_key = u32::try_from(worker_pop).unwrap();
    place.buildings[monastery]
        .wage_arrears
        .insert(worker_key, claim);
    place.buildings[monastery]
        .wage_offers
        .insert("monks".into(), min_opening);

    let mut state = fixtures::world(vec![place]);
    let ledger = run_daily_economy(&rules, &mut state, date).unwrap();
    let after = &state.places[0];
    let after_building = &after.buildings[monastery];

    // 1. Price stepped once on day 1 (no double step at noon).
    assert_eq!(after.prices_milli[oats], moved_oats);
    // 2. Closing payday settled 1 whole unit of oats at moved_oats (not 2 at opening_oats).
    assert_eq!(ledger.places[0].payday_wages[oats], 1);
    assert_eq!(
        after_building.wage_arrears.get(&worker_key).copied(),
        Some(claim - moved_oats)
    );
    // 3. Committed wage offer uses the same moved day-1 price basis as afternoon monthly hiring
    //    (clearing min_moved even though an opening-price offer would have failed), so the hired
    //    non-owner worker stays employed.
    let committed_offer = after_building.wage_offers["monks"];
    assert!(
        committed_offer >= min_moved,
        "committed offer {committed_offer} must meet moved minimum wage {min_moved}"
    );
    assert!(
        after_building.employment[worker_pop]
            .jobs
            .get("monks")
            .copied()
            .unwrap_or(0)
            >= 1,
        "non-owner worker must remain employed under consistent day-1 hiring prices"
    );
}
