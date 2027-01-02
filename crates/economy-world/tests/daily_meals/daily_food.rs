//! Tests for daily food.

use ck_economy::fixtures::tiny_rules;
use ck_economy::{
    CounterBuckets, EconomyState, Good, OpeningPeasantReservations, PlaceState, PlaceTrade,
    PlaceWaters, PopConsumption, PopGenetics, PopState, SupperState, TradeCounters, Waters, births,
    cold, contracts, deaths, disease, fixtures, food_plan, good_market, population, security,
    weight,
};
use ck_economy_consumption::clothing;
use ck_economy_production::supply;
use ck_economy_world::fixtures::meals::daily_consumption::run_daily_consumption_with_ledger;
use ck_economy_world::run_daily_consumption;
use ck_sim::Date;
use std::collections::BTreeMap;

#[test]
fn daily_consumption_feeds_from_kcal_and_records_realised_meal() {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 1);
    let food = fixtures::good(&rules, "oats");
    place.pops[0].stock[food] = 10_000;
    let prior_weight = place.pops[0].cell_weights.clone();
    let mut state = fixtures::world(vec![place]);
    let household =
        ck_economy_consumption::food_energy::household_burn(&rules, &state.places[0], 0).unwrap();
    let (intake, ledger) = run_daily_consumption_with_ledger(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 3,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let pop = &state.places[0].pops[0];
    // CK-538 review 1: each group's intake in the ledger is rounded once from its own exact value.
    assert_eq!(
        ledger.cell_energy[&(state.places[0].id.clone(), 0)],
        ck_economy_consumption::internal::day_tests::meals_and_nutrients::cell_energies(
            &household,
            pop.consumption.last_food_eaten
        )
        .unwrap()
    );
    assert!(pop.consumption.last_food_burn > 0);
    assert!(pop.consumption.last_food_eaten > 0);
    assert!(pop.consumption.sustainability.is_some());
    assert_eq!(intake[0][0], pop.consumption.food_part_pm);
    assert_ne!(pop.cell_weights, prior_weight);
}

#[test]
fn daily_eating_opens_only_whole_goods_and_drifts_needs() {
    let rules = tiny_rules();
    let goods = rules.goods.len();
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![PlaceState {
            month_food_reference: None,
            market: good_market::Market::default(),
            month_opening_prices_milli: Vec::new(),
            supply_cache: supply::Cache::default(),
            supply_year: 768,
            now: ck_sim::GameTime::from_hours(24),
            id: "test".to_owned(),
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
                workers: 10,
                dependents: 0,
                employment: Vec::new(),
                stock: vec![6],
                consumption: PopConsumption {
                    pantry_hunger_centi: vec![0; goods],
                    ticking_carries: vec![0; goods],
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
            price_drift_carries: Vec::new(),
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
        }],
        trade: TradeCounters::default(),
    };
    state.places[0].pops[0].cells.men.adults = 10;
    let intake = run_daily_consumption(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let pop = &state.places[0].pops[0];
    assert_eq!(pop.stock, [2]);
    // The half meal is a whole number of kcal, eaten, and the per-mille ratio is rounded down from it.
    assert_eq!(intake, [vec![500]]);
    assert_eq!(pop.consumption.necessities_centi, 0);
    assert_eq!(pop.consumption.necessities_pm, 24);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the complete empty-population fixture is explicit"
)]
fn zero_population_skips_food_and_ticking_divisions() {
    let mut rules = tiny_rules();
    rules.goods.push(Good {
        unmilled_kcal: 0,
        spoil_ppm: 0,
        category: "grain".to_owned(),
        learn_pm: 50,
        kcal: 0,
        protein_g: 0,
        vitamin_c_mg: 0,
        vitamin_a_ug: 0,
        iron_mg: 0,
        iodine_ug: 0,
        vitamin_d_ug: 0,
        calcium_mg: 0,
        id: "herbs".to_owned(),
        tags: Vec::new(),
        supplies: BTreeMap::new(),
        unit: "pound".to_owned(),
        weight_g: 1,
        volume_ml: 1,
        stacked_outside: false,
        stack_spoil_ppm: None,
        clothing_person_days: 0,
        hunger_centi: 0,
        necessities_centi: 0,
        niceties_centi: 10,
        luxuries_centi: 0,
        base_price: 1,
        pop_limit_milli: 1000,
    });
    let goods = rules.goods.len();
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![PlaceState {
            month_food_reference: None,
            market: good_market::Market::default(),
            month_opening_prices_milli: Vec::new(),
            supply_cache: supply::Cache::default(),
            supply_year: 768,
            now: ck_sim::GameTime::from_hours(24),
            id: "test".to_owned(),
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
                workers: 0,
                dependents: 0,
                employment: Vec::new(),
                stock: vec![0, 1],
                consumption: PopConsumption {
                    pantry_hunger_centi: vec![0; goods],
                    ticking_carries: vec![0; goods],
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
            prices_milli: vec![1000; goods],
            prepared_m2: 0,
            development_pm: 0,
            price_drift_carries: vec![0; goods],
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
        }],
        trade: TradeCounters::default(),
    };
    run_daily_consumption(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let pop = &state.places[0].pops[0];
    assert_eq!(pop.stock[1], 0);
    assert_eq!(pop.consumption.niceties_pm, 0);
    assert_eq!(pop.consumption.food_part_pm, 1000);
    assert!(pop.consumption.sustainability.is_none());
}
