//! Tests for daily ledger.

use super::*;

#[test]
fn conservation_ledger_balances_goods_and_herds_after_monthly_systems() {
    let mut rules = tiny_rules();
    rules.goods[0].pop_limit_milli = 1_000_000_000;
    rules.seasons.insert(
        "food".to_owned(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    rules.seasons.insert(
        "herd_births".to_owned(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    install_fixture_herds(&mut rules);
    let (mut state, _) = starting_state(
        &rules,
        &tiny_start_data(),
        &[StartLocation {
            id: "fort".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts {
                land_cells: BTreeMap::from([("pasture".to_owned(), 4)]),
                fertility_pm: BTreeMap::from([("pasture".to_owned(), 4000)]),
                fertile_cells: 4,
                fertile_cells_by_terrain: BTreeMap::new(),
                sea: 0,
                ..Default::default()
            },
        }],
        10,
    )
    .unwrap();
    place_hour::prepare_counters(
        &mut state,
        Date {
            year: 767,
            month: 12,
            day: 31,
            hour: 12,
        },
    );
    state.places[0].counters.current.births = 7;
    state.places[0].pops[0].counters.current.losses = 3;
    let date = Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 12,
    };
    let ledger = run_closing_payday(&rules, &mut state, date).unwrap();
    let place = &ledger.places[0];
    assert_eq!(state.places[0].counters.last.births, 7);
    assert_eq!(
        state.places[0].counters.current,
        MonthlyCounters {
            losses: place.lost.iter().sum(),
            produced: place.produced.clone(),
            lost: place.lost.clone(),
            ..MonthlyCounters::for_goods(rules.goods.len())
        }
    );
    assert!(state.places[0].counters.closed);
    assert_eq!(state.places[0].pops[0].counters.last.losses, 3);
    for good in 0..rules.goods.len() {
        assert_eq!(
            place.stock_before[good] + place.produced[good],
            place.stock_after[good] + place.unpaid_wages[good] + place.lost[good],
            "good {} must balance",
            rules.goods[good].id
        );
    }
    for species in 0..3 {
        assert_eq!(
            place.herds_before[species] + place.herd_births[species],
            place.herds_after[species] + place.herd_deaths[species] + place.herd_slaughter[species],
            "herd index {species} must balance"
        );
    }
}

#[test]
fn place_counter_rollover_values_goods_at_the_updated_local_price() {
    let mut counters = CounterBuckets::for_place(1);
    counters.current.produced[0] = 12;
    counters.current.used_by_pops[0] = 2;
    counters.current.lost[0] = 3;

    roll_counter_month(&mut counters, Some(&[96_500])).unwrap();

    assert!(counters.closed);
    assert_eq!(counters.last.produced, [12]);
    assert_eq!(counters.last.produced_value_milli, [1_158_000]);
    assert_eq!(counters.last.used_by_pops, [2]);
    assert_eq!(counters.last.used_by_pops_value_milli, [193_000]);
    assert_eq!(counters.last.lost, [3]);
    assert_eq!(counters.current, MonthlyCounters::for_goods(1));
}

#[test]
fn first_of_month_rollover_uses_the_price_updated_by_that_days_market() {
    let rules = tiny_rules();
    let mut place = PlaceState {
        month_food_reference: None,
        market: good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "fixture".to_owned(),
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
            stock: vec![241],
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
        prices_milli: vec![100_001],
        prepared_m2: 0,
        development_pm: 0,
        price_drift_carries: vec![0],
        dh_months: vec![0; 12],
        dh_month_days: vec![31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
        dh_month_now: 0,
        dh_days_now: 0,
        waters: PlaceWaters::default(),
        last_market_orders: None,
        counters: CounterBuckets::for_place(1),
        trade: PlaceTrade::default(),
        security: security::PlaceRecord::default(),
        dug_ground: Vec::new(),
        opening_food: Vec::new(),
        food_day: food_plan::FoodDay::default(),
        salted_meat_orders: 0,
    };
    place.counters.current.produced[0] = 12;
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

    run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 0,
        },
    )
    .unwrap();

    let place = &state.places[0];
    assert_eq!(place.prices_milli, [95_001], "the market moves price first");
    assert_eq!(place.counters.last.produced, [12]);
    assert_eq!(place.counters.last.produced_value_milli, [1_140_012]);
}
