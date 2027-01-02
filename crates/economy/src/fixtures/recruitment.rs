//! Places and rules that the tests of more than one crate share (from `recruitment.rs`).

use crate::building_records::WAGE_HISTORY_MONTHS;
use crate::fixtures::tiny_rules;
use crate::{
    BuildingForm, BuildingState, BuildingType, CounterBuckets, Digging, Employment, LevelRecords,
    LocalTools, LookCadence, PlaceState, PlaceTrade, PlaceWaters, PopConsumption, PopGenetics,
    PopState, ProductionJob, RecipeState, Rules, SpoilageModifiers, WorkersPart, births,
    building_condition, cold, deaths, disease, food_plan, good_market, population, security,
    weight, workshop_earnings,
};
use std::collections::BTreeMap;

#[expect(
    clippy::too_many_lines,
    reason = "The fixture is one literal place with every dimension of the saved state visible."
)]
pub fn monastery_movement_fixture() -> (Rules, PlaceState) {
    let mut rules = tiny_rules();
    for kind in ["clergy", "labourer"] {
        let mut pop = rules.pop_types[0].clone();
        pop.id = kind.into();
        rules.pop_types.push(pop);
    }
    rules.leave_pm = 1000;
    rules.hire_pm = 100;
    rules.buildings.push(BuildingType {
        spoil_pm: SpoilageModifiers::default(),
        build_methods: Vec::new(),
        look: LookCadence::Quarterly,
        jobs: vec![
            ProductionJob {
                activity: 2,
                sex_max: None,
                sex_target: None,
                id: "monks".into(),
                places: 5,
                pop_types: vec!["clergy".into()],
                wage_weight_pm: 1000,
                manager: false,
            },
            ProductionJob {
                activity: 2,
                sex_max: None,
                sex_target: None,
                id: "field_hands".into(),
                places: 5,
                pop_types: vec!["labourer".into()],
                wage_weight_pm: 1000,
                manager: false,
            },
        ],
        id: "monastery".to_owned(),
        church: false,
        herds: BTreeMap::new(),

        land_per_level: 1,

        penalty_pm: 0,

        labour_share_pm: 400,
        recruit_range_m: Some(100_000),
        market_capacity_ml_per_unit: 0,
        market_capacity_g_per_unit: 0,
        digs: false,
        methods: Vec::new(),
    });
    let pop = |kind: &str, workers: u64, job: Employment| PopState {
        delivery_plan: births::DeliveryPlan::default(),
        leave_carry: 0,
        ageing: population::Ageing::default(),
        employment_allocations: Default::default(),
        condition_states: None,
        cell_weights: weight::CellWeights::default(),
        cold_state: cold::ColdState::default(),
        clothing_state: crate::state_records::body::ClothingState::default(),
        disease_state: disease::DiseaseStates::default(),
        death_plans: deaths::DeathPlans::default(),
        demography: deaths::DemographyCounters::default(),
        cells: population::Population::default(),
        id: 0,
        kind: kind.to_owned(),
        culture: "connachta".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers,
        dependents: 0,
        employment: vec![job],
        stock: vec![0],
        consumption: PopConsumption {
            #[cfg(any(test, feature = "legacy-hunger"))]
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
    let building = BuildingState {
        form: BuildingForm::WattleClay,
        condition: building_condition::StructuralCondition::default(),
        monthly_make: BTreeMap::new(),
        workers_part: WorkersPart::default(),
        digging: Digging::default(),
        storage: None,
        hire_carries: BTreeMap::new(),
        fuel_hands: BTreeMap::new(),
        records_version: 0,
        planned_move: None,
        paused_owners: BTreeMap::new(),
        resumed: false,
        local_tools: LocalTools::default(),
        heir: None,
        opening_owner: None,
        owner_type: None,
        abandoned: false,
        kind: "monastery".to_owned(),
        levels: 1,
        units: 5,
        method_levels: Vec::new(),
        level_records: LevelRecords::default(),
        herds: Vec::new(),
        employment: vec![
            Employment::default(),
            Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::from([("monks".into(), 2)]),
                workers: 2,
                labour: BTreeMap::new(),
            },
            Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::from([("field_hands".into(), 3)]),
                workers: 3,
                labour: BTreeMap::new(),
            },
        ],
        stock: vec![0],
        storehouse_accounts: None,
        production_carries: Vec::new(),
        method_suitability: Vec::new(),
        herd_birth_carries: Vec::new(),
        herd_death_carries: Vec::new(),
        recipe_state: RecipeState::default(),
        herd_product_carries: Vec::new(),
        herd_grazing_sums: Vec::new(),
        wage_offers: BTreeMap::from([("field_hands".into(), 100), ("monks".into(), 100)]),
        wage_arrears: BTreeMap::new(),
        wage_current: BTreeMap::new(),

        fee_pending: Vec::new(),
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![100; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        labour_days: BTreeMap::new(),
        earnings: workshop_earnings::WorkshopEarnings::default(),
    };
    let place = PlaceState {
        month_food_reference: None,
        market: good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: crate::state_records::supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "monastery-fixture".to_owned(),
        pops: vec![
            pop("peasant", 30, Employment::default()),
            pop(
                "clergy",
                4,
                Employment {
                    sex_jobs: BTreeMap::new(),
                    jobs: BTreeMap::from([("monks".into(), 2)]),
                    workers: 2,
                    labour: BTreeMap::new(),
                },
            ),
            pop(
                "labourer",
                3,
                Employment {
                    sex_jobs: BTreeMap::new(),
                    jobs: BTreeMap::from([("field_hands".into(), 3)]),
                    workers: 3,
                    labour: BTreeMap::new(),
                },
            ),
        ],
        buildings: vec![building],
        prices_milli: vec![1000],
        prepared_m2: 0,
        development_pm: 1000,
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
    };
    (rules, place)
}
