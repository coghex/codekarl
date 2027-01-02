//! Tests for emergency butchering.

use crate::food_draw::butcher_emergency;
use crate::{
    BuildingState, CounterBuckets, DailyConsumptionLedger, Employment, LevelRecord, PlaceState,
    PlaceWaters, PopConsumption, PopState, WAGE_HISTORY_MONTHS, WorkersPart,
};
use ck_economy::fixtures::{daily_accounting_fixture, tiny_rules};
use ck_economy::internal::consumption::state_records::{body as clothing, work as boat_wear};
use ck_economy::{
    BuildingForm, Digging, LocalTools, MATURE_PAYDAYS, PlaceTrade, PopGenetics, RecipeState,
    births, cold, deaths, disease, food_plan, good_market, population, security, weight,
    workshop_earnings,
};
use ck_economy_herds_upkeep::{building_condition, herd_condition, upkeep};
use ck_economy_production::supply;
use std::collections::BTreeMap;

#[test]
fn emergency_butchering_uses_pig_then_sheep_order_and_stops_at_threshold() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let pork = rules
        .goods
        .iter()
        .position(|good| good.id == "pork")
        .unwrap();
    rules.goods[pork].pop_limit_milli = 100_000;
    rules.goods[pork].kcal = 50;
    rules.goods[pork].necessities_centi = 0;
    let place = &mut state.places[0];
    place.pops[1].stock.fill(0);
    place.buildings[1].herds = vec![0, 2, 1];
    let mut ledger = DailyConsumptionLedger {
        butchered: vec![0; rules.goods.len()],
        opened: vec![0; rules.goods.len()],
        ticked: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; 3],
        ..DailyConsumptionLedger::default()
    };
    butcher_emergency(&rules, place, 1, 7000, &mut ledger).unwrap();
    assert_eq!(place.buildings[1].herds, [0, 0, 1]);
    // The store has room for 100, but the meal that the pigs are for takes 140 (CK-882).
    assert_eq!(place.pops[1].stock[pork], 140);
    let mutton = rules
        .goods
        .iter()
        .position(|good| good.id == "mutton")
        .unwrap();
    assert_eq!(place.pops[1].stock[mutton], 0);
    // CK-518 r27 §4.6 yields 117 units of fresh pork per pig.
    assert_eq!(ledger.butchered[pork], 234);
    assert_eq!(ledger.lost[pork], 0);
}

#[test]
fn emergency_cattle_butchering_accounts_for_the_hide() {
    let (mut rules, mut state) = daily_accounting_fixture();
    rules.buildings[0].methods[0].jobs[0].places = 1;
    let beef = rules
        .goods
        .iter()
        .position(|good| good.id == "beef")
        .unwrap();
    let hides = rules
        .goods
        .iter()
        .position(|good| good.id == "hides")
        .unwrap();
    rules.goods[beef].pop_limit_milli = 100_000;
    rules.goods[beef].kcal = 1;
    rules.goods[beef].necessities_centi = 0;
    let place = &mut state.places[0];
    place.pops[1].stock.fill(0);
    place.buildings[1].herds = vec![1, 0, 0];
    let mut ledger = DailyConsumptionLedger {
        butchered: vec![0; rules.goods.len()],
        opened: vec![0; rules.goods.len()],
        ticked: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; 3],
        ..DailyConsumptionLedger::default()
    };
    butcher_emergency(&rules, place, 1, 1, &mut ledger).unwrap();
    assert_eq!(place.buildings[1].herds, [0, 0, 0]);
    assert_eq!(place.pops[1].stock[beef], 100);
    assert_eq!(place.pops[1].stock[hides], 1);
    assert_eq!(ledger.butchered[beef], 220);
    assert_eq!(ledger.butchered[hides], 1);
    // The worker now owns the farm, which receives the surplus before overflow.
    assert_eq!(ledger.lost[beef], 7);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture checks ownership and slaughter in the same transaction."
)]
fn emergency_butchering_skips_owned_buildings_without_herds() {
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
        workers: 1,
        dependents: 0,
        employment: vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::new(),

            workers: 0,
            labour: BTreeMap::new(),
        }],
        stock: vec![0],
        consumption: PopConsumption {
            pantry_hunger_centi: vec![0],
            necessities_pm: 200,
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
        kind: "farm".to_owned(),
        levels: 1,
        units: 5,
        method_levels: vec![1],
        level_records: vec![LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            weight_pm: 1000,
            boat: None,
            boat_wear: boat_wear::BoatWear::default(),
            paused: false,
            number: 0,
            method: 0,
            ground: Some("pasture".to_owned()),
            paydays: MATURE_PAYDAYS,
            unpaid_work: BTreeMap::new(),
            upkeep_year: BTreeMap::new(),
            unpaid_month: BTreeMap::new(),
            shear_month: upkeep::ShearMonth::default(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
            paydays_at_pause: None,
            paused_month: None,
        }]
        .into(),
        herds: Vec::new(),
        employment: vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::new(),

            workers: 0,
            labour: BTreeMap::new(),
        }],
        stock: vec![0],
        storehouse_accounts: None,
        production_carries: vec![vec![0]],
        method_suitability: vec![vec![1000]],
        herd_birth_carries: Vec::new(),
        herd_death_carries: Vec::new(),
        recipe_state: RecipeState::default(),
        herd_product_carries: vec![0],
        herd_grazing_sums: Vec::new(),
        wage_offers: BTreeMap::new(),
        wage_arrears: BTreeMap::new(),
        wage_current: BTreeMap::new(),

        fee_pending: vec![0],
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![0; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        labour_days: BTreeMap::new(),
        earnings: workshop_earnings::WorkshopEarnings::default(),
    };
    let mut place = PlaceState {
        month_food_reference: None,
        market: good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "test".to_owned(),
        pops: vec![pop],
        buildings: vec![building],
        prices_milli: vec![1000],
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
    };
    let mut ledger = DailyConsumptionLedger {
        butchered: vec![0],
        opened: vec![0],
        ticked: vec![0],
        lost: vec![0],
        herd_slaughter: vec![0; 3],
        ..DailyConsumptionLedger::default()
    };
    butcher_emergency(&rules, &mut place, 0, 50, &mut ledger).unwrap();
    assert!(place.buildings[0].herds.is_empty());
    assert_eq!(place.pops[0].stock, [0]);
}

#[test]
fn ck886_an_emergency_carcass_gives_meat_and_tallow_by_its_condition() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let good = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
    let [beef, tallow, hides, bone] = ["beef", "tallow", "hides", "bone"].map(good);
    rules.goods[beef].kcal = 1;
    rules.goods[beef].necessities_centi = 0;
    let place = &mut state.places[0];
    place.pops[1].stock.fill(0);
    place.buildings[1].herds = vec![2, 0, 0];
    let half = herd_condition::Condition {
        points: 500_000,
        ..Default::default()
    };
    place.buildings[1].recipe_state.conditions.set(0, half);
    let mut ledger = DailyConsumptionLedger {
        butchered: vec![0; rules.goods.len()],
        opened: vec![0; rules.goods.len()],
        ticked: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; 3],
        ..DailyConsumptionLedger::default()
    };
    butcher_emergency(&rules, place, 1, 1, &mut ledger).unwrap();
    assert_eq!(place.buildings[1].herds, [1, 0, 0]);
    assert_eq!(
        [beef, tallow, hides, bone].map(|good| ledger.butchered[good]),
        [165, 6, 1, 100]
    );
    // The one that is left is no better and no worse for it.
    assert_eq!(place.buildings[1].recipe_state.conditions.of(0), half);
}
