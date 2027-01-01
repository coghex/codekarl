//! Tests for satisfaction.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture compares consecutive daily satisfaction snapshots."
)]
fn monthly_satisfaction_drift_runs_on_day_one_only() {
    let rules = tiny_rules();
    let pop = PopState {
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
        stock: vec![0],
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
        places: vec![PlaceState {
            month_food_reference: None,
            market: good_market::Market::default(),
            month_opening_prices_milli: Vec::new(),
            supply_cache: supply::Cache::default(),
            supply_year: 768,
            now: ck_sim::GameTime::from_hours(24),
            id: "empty".to_owned(),
            pops: vec![pop],
            buildings: Vec::new(),
            prices_milli: vec![1000],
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
        }],
        trade: TradeCounters::default(),
    };
    let mut ragged = state.clone();
    ragged.places[0].pops[0].clothing_state.condition_pm = 0;
    let first_noon = Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 12,
    };
    run_daily_economy(&rules, &mut ragged, first_noon).unwrap();
    run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(state.places[0].pops[0].consumption.satisfaction, -10);
    assert_eq!(
        ragged.places[0].pops[0].consumption.satisfaction,
        state.places[0].pops[0].consumption.satisfaction,
        "clothing affects satisfaction through necessities, not a second penalty"
    );
    run_daily_economy(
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
    assert_eq!(state.places[0].pops[0].consumption.satisfaction, -10);
}
