//! Tests for market prices.

use super::*;
use ck_economy_consumption::internal::market_tests::{food_target_units, live_food_target_units};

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
        food_day: food_plan::FoodDay::default(),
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
#[expect(
    clippy::too_many_lines,
    reason = "Verifies dimension validation and mid-step arithmetic overflow atomicity in both dense and sparse modes."
)]
fn apply_daily_price_step_rejects_malformed_order_dimensions_in_both_modes() {
    let rules = fixtures::rules();
    let goods = rules.goods.len();
    assert!(goods >= 2);
    for sparse in [false, true] {
        let mut place = fixtures::place(&rules, 2);
        if sparse {
            place.market.enter(0, place.prices_milli[0]);
            place.market.enter(1, place.prices_milli[1]);
        }
        let original = place.clone();
        let valid_pop = || PopMarketOrders {
            buy_orders: vec![0; goods],
            sell_orders: vec![0; goods],
        };
        // Short aggregate buy_units.
        let bad_buy = DailyMarketOrders {
            buy_units: vec![0; goods - 1],
            sell_units: vec![0; goods],
            status_rows: Vec::new(),
            status_room: Vec::new(),
            status_unmet: Vec::new(),
        };
        assert!(
            apply_daily_price_step(
                &rules,
                &mut place,
                sparse,
                bad_buy,
                vec![valid_pop(), valid_pop()],
            )
            .is_err()
        );
        assert_eq!(place, original);
        // Short aggregate sell_units.
        let bad_sell = DailyMarketOrders {
            buy_units: vec![0; goods],
            sell_units: vec![0; goods - 1],
            status_rows: Vec::new(),
            status_room: Vec::new(),
            status_unmet: Vec::new(),
        };
        assert!(
            apply_daily_price_step(
                &rules,
                &mut place,
                sparse,
                bad_sell,
                vec![valid_pop(), valid_pop()],
            )
            .is_err()
        );
        assert_eq!(place, original);
        // Mismatched pop_orders count.
        let ok_orders = || DailyMarketOrders {
            buy_units: vec![0; goods],
            sell_units: vec![0; goods],
            status_rows: Vec::new(),
            status_room: Vec::new(),
            status_unmet: Vec::new(),
        };
        assert!(
            apply_daily_price_step(&rules, &mut place, sparse, ok_orders(), vec![valid_pop()])
                .is_err()
        );
        assert_eq!(place, original);
        // Short per-pop buy_orders vector.
        let bad_pop_buy = PopMarketOrders {
            buy_orders: vec![0; goods - 1],
            sell_orders: vec![0; goods],
        };
        assert!(
            apply_daily_price_step(
                &rules,
                &mut place,
                sparse,
                ok_orders(),
                vec![valid_pop(), bad_pop_buy],
            )
            .is_err()
        );
        assert_eq!(place, original);
        // Short per-pop sell_orders vector.
        let bad_pop_sell = PopMarketOrders {
            buy_orders: vec![0; goods],
            sell_orders: vec![0; goods - 1],
        };
        assert!(
            apply_daily_price_step(
                &rules,
                &mut place,
                sparse,
                ok_orders(),
                vec![valid_pop(), bad_pop_sell],
            )
            .is_err()
        );
        assert_eq!(place, original);

        // Mid-step arithmetic overflow after good 0 already computes a nonzero drift must leave
        // the entire place (including good 0's price/carry, market, and order caches) untouched.
        let mut drift_probe_orders = ok_orders();
        drift_probe_orders.buy_units[0] = 1_000;
        let mut drift_probe = original.clone();
        apply_daily_price_step(
            &rules,
            &mut drift_probe,
            sparse,
            drift_probe_orders.clone(),
            vec![valid_pop(), valid_pop()],
        )
        .unwrap();
        assert_ne!(
            drift_probe.prices_milli[0], original.prices_milli[0],
            "good 0 must compute a nonzero drift before good 1 overflows"
        );

        let mut mid_overflow = drift_probe_orders;
        mid_overflow.buy_units[1] = u128::MAX;
        let err = apply_daily_price_step(
            &rules,
            &mut place,
            sparse,
            mid_overflow,
            vec![valid_pop(), valid_pop()],
        )
        .unwrap_err();
        assert_eq!(
            err,
            missing_data("market.buy_value".into(), "local price value overflow")
        );
        assert_eq!(place, original);
    }
}
