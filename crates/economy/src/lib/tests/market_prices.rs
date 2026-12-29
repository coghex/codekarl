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
fn ck462_sparse_market_reload_rebuilds_absent_prices_from_rules() {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 1);
    let oats = fixtures::good(&rules, "oats");
    let wine = fixtures::good(&rules, "wine");
    let key = u32::try_from(oats).unwrap();
    place.market.enter(key, rules.goods[oats].base_price * 1000);
    let entry = place.market.0.get_mut(&key).unwrap();
    entry.price_milli = 110_000;
    entry.month_opening_milli = 105_000;
    entry.drift_carry = 321;
    entry.absent_days = 17;
    place.prices_milli[wine] = 999_999;
    let state = fixtures::world(vec![place]);
    let bytes = state.to_bytes().unwrap();
    let mut loaded = EconomyState::from_bytes(&bytes).unwrap();
    assert!(loaded.places[0].prices_milli.is_empty());
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    let place = &loaded.places[0];
    assert_eq!(
        (
            place.prices_milli[oats],
            place.month_opening_prices_milli[oats],
            place.price_drift_carries[oats]
        ),
        (110_000, 105_000, 321)
    );
    assert_eq!(
        (
            place.prices_milli[wine],
            place.month_opening_prices_milli[wine],
            place.price_drift_carries[wine]
        ),
        (
            rules.goods[wine].base_price * 1000,
            rules.goods[wine].base_price * 1000,
            0
        )
    );
    assert_eq!(place.market.0[&key].absent_days, 17);
    assert_eq!(loaded.to_bytes().unwrap(), bytes);
}

#[test]
fn target_price_uses_the_named_k_and_floors_negative_ratios() {
    assert_eq!(target_price(120, 8, 7, 1000), Ok(127_999));
    assert_eq!(target_price(120, 8, 7, 500), Ok(123_999));
    assert_eq!(target_price(120, 7, 8, 1000), Ok(111_999));
    assert_eq!(target_price(120, 0, 0, 500), Ok(120_000));
    assert_eq!(target_price(120, 1, 0, 10_000), Ok(600_000));
    assert_eq!(target_price(120, 0, 1, 10_000), Ok(24_000));
    assert_eq!(value_at_price(12, 1500), Ok(18_000));
    assert_eq!(
        value_at_price(u128::MAX, 2),
        Err("local price value overflow")
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The market witness checks both the initial and changed order snapshots."
)]
fn a_balanced_market_holds_base_price() {
    let rules = tiny_rules();
    let target = food_target_units(&rules, "peasant", 1, 0, 240).unwrap();
    assert_eq!(target, 240);
    let place = PlaceState {
        month_food_reference: None,
        market: good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "balanced".to_owned(),
        pops: vec![PopState {
            delivery_plan: births::DeliveryPlan::default(),
            leave_carry: 0,
            ageing: population::Ageing::default(),
            employment_allocations: Default::default(),
            condition_states: None,
            cell_weights: weight::CellWeights::default(),
            cold_state: cold::ColdState::default(),
            clothing_state: clothing::ClothingState::default(),
            disease_state: disease::DiseaseStates::default(),
            death_plans: deaths::DeathPlans::default(),
            demography: deaths::DemographyCounters::default(),
            cells: population::Population::default(),
            id: 0,
            kind: "peasant".to_owned(),
            culture: "connachta".to_owned(),
            religion: "christianity".to_owned(),
            literacy_pm: 0,
            workers: 1,
            dependents: 0,
            employment: Vec::new(),
            stock: vec![u64::try_from(target).unwrap()],
            consumption: PopConsumption {
                pantry_hunger_centi: vec![0],
                ticking_carries: vec![0],
                ..PopConsumption::default()
            },
            counters: CounterBuckets::default(),
            short_on_rent: false,
            housed_last: false,
            genetics: PopGenetics::default(),
            pending_births: 0,
            pending_deaths: 0,
        }],
        buildings: Vec::new(),
        prices_milli: vec![100_000],
        prepared_m2: 0,
        development_pm: 0,
        price_drift_carries: vec![0],
        dh_months: vec![0; 12],
        dh_month_days: vec![31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
        dh_month_now: 0,
        dh_days_now: 0,
        waters: PlaceWaters::default(),
        last_market_orders: None,
        counters: CounterBuckets::default(),
        trade: PlaceTrade::default(),
        security: security::PlaceRecord::default(),
        dug_ground: Vec::new(),
        opening_food: Vec::new(),
        salted_meat_orders: 0,
    };
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![place],
        trade: TradeCounters::default(),
    };
    state.places[0].pops[0].cells.men.adults = 1;
    let live_target = live_food_target_units(&rules, &state.places[0], 0, 0).unwrap();
    state.places[0].pops[0].stock[0] = u64::try_from(live_target).unwrap();
    assert_eq!(
        daily_market_orders(&rules, &state.places[0]).unwrap(),
        DailyMarketOrders {
            buy_units: vec![0],
            sell_units: vec![0],
            status_rows: Vec::new(),
            status_room: Vec::new(),
            status_unmet: Vec::new(),
        }
    );
    update_daily_prices(&rules, &mut state).unwrap();
    assert_eq!(state.places[0].prices_milli, [100_000]);
    assert_eq!(
        state.places[0].last_market_orders,
        Some(DailyMarketOrders {
            buy_units: vec![0],
            sell_units: vec![0],
            status_rows: Vec::new(),
            status_room: Vec::new(),
            status_unmet: Vec::new(),
        }),
        "the cache keeps the exact orders used by the price step"
    );

    state.places[0].pops[0].stock[0] = 0;
    state.places[0].prices_milli[0] = 100_001;
    let orders_used = daily_market_orders(&rules, &state.places[0]).unwrap();
    update_daily_prices(&rules, &mut state).unwrap();
    assert_eq!(
        state.places[0].prices_milli,
        [100_001],
        "an unfunded shortfall does not move the price"
    );
    assert_eq!(state.places[0].last_market_orders, Some(orders_used));
}

#[test]
fn price_drift_keeps_its_fractional_carry() {
    let mut carry = 0;
    assert_eq!(
        drift_value(100_001, 150_000, 100, 1000, &mut carry, 1, 500_000).unwrap(),
        105_000
    );
    assert_eq!(carry, 900);
    assert_eq!(
        drift_value(105_000, 150_000, 100, 1000, &mut carry, 1, 500_000).unwrap(),
        109_500
    );
    assert_eq!(carry, 900);
}
