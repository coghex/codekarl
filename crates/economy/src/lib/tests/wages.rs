//! Tests for wages.

use super::*;

#[test]
fn movement_compares_each_jobs_committed_offer() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.buildings[0].kind = "demesne".into();
    place.buildings[0].method_levels = vec![1];
    place.buildings[0].method_levels.resize(
        rules
            .buildings
            .iter()
            .find(|building| building.id == "demesne")
            .unwrap()
            .methods
            .len(),
        0,
    );
    place.buildings[0].wage_offers =
        BTreeMap::from([("steward".into(), 1500), ("field_hands".into(), 1000)]);
    place.pops[0].workers = 2;
    place.pops[0].employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("steward".into(), 1), ("field_hands".into(), 1)]),

        workers: 2,
        labour: BTreeMap::new(),
    };
    assert_eq!(pop_wage_per_head(&rules, place, 0).unwrap(), 1250);
    assert!(!source_can_fill(&place.pops[0], "labourer", 1100, 1250));
    assert!(source_can_fill(&place.pops[0], "labourer", 1300, 1250));
}

#[test]
fn quit_margin_is_strict_and_zero_margin_accepts_any_improvement() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let place = &mut state.places[0];
    let mut low = place.buildings[1].clone();
    low.wage_offers.insert("peasant_labour".into(), 5_000);
    low.employment = vec![
        Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
            workers: 1,
            labour: BTreeMap::new(),
        },
        Employment::default(),
    ];
    let mut high = low.clone();
    high.employment = vec![Employment::default(); 2];
    place.buildings = vec![low, high];
    place.pops[0].workers = 1;
    place.pops[0].employment = vec![
        place.buildings[0].employment[0].clone(),
        Employment::default(),
    ];
    place.pops[1].workers = 0;
    place.pops[1].dependents = 0;
    place.pops[1].employment = vec![Employment::default(); 2];
    let job = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[0]
        .jobs[0]
        .clone();
    let (open, _) = hire_offer_turn(&rules, place, 1, &job, 6_000, 1, 1, &mut [1, 0]).unwrap();
    assert_eq!(open, 1);
    rules.quit_margin_pm = 0;
    let (open, _) = hire_offer_turn(&rules, place, 1, &job, 5_001, 1, 1, &mut [1, 0]).unwrap();
    assert_eq!(open, 0);
    assert_eq!(place.buildings[1].employment[0].workers, 1);
}

#[test]
fn contested_intake_takes_first_quitter_before_unemployed() {
    let (rules, mut state) = daily_accounting_fixture();
    let place = &mut state.places[0];
    let mut third = place.pops[0].clone();
    third.workers = 1;
    third.dependents = 0;
    place.pops.push(third);
    let mut low = place.buildings[1].clone();
    low.wage_offers.insert("peasant_labour".into(), 5_000);
    let employed = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
        workers: 1,
        labour: BTreeMap::new(),
    };
    low.employment = vec![employed.clone(), employed.clone(), Employment::default()];
    let mut high = low.clone();
    high.wage_offers.insert("peasant_labour".into(), 10_000);
    high.employment = vec![Employment::default(); 3];
    place.buildings = vec![low, high];
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.workers = 1;
        pop.dependents = 0;
        pop.employment = vec![
            place.buildings[0].employment[index].clone(),
            Employment::default(),
        ];
    }
    let job = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[0]
        .jobs[0]
        .clone();
    let (_, budget) =
        hire_offer_turn(&rules, place, 1, &job, 10_000, 2, 1, &mut [1, 1, 1]).unwrap();
    assert_eq!(budget, 0);
    assert_eq!(place.buildings[1].employment[0].workers, 1);
    assert_eq!(place.buildings[0].employment[1].workers, 1);
    assert_eq!(unemployed_workers(place, 2).unwrap(), 1);
}

#[test]
fn workers_quit_below_minimum_without_a_leave_allowance() {
    let (mut rules, mut state) = daily_accounting_fixture();
    rules.leave_pm = 0;
    rules.pop_types[0].min_wage_pm = 1000;
    let place = &mut state.places[0];
    place.pops[1].consumption.necessities_pm = 1000;
    place.pops[1].consumption.food_part_pm = 1000;
    place.buildings[1]
        .wage_offers
        .insert("peasant_labour".into(), 0);
    let count = place.buildings[1].employment[1].jobs["peasant_labour"];
    place.buildings[1].employment[1].sex_jobs.insert(
        "peasant_labour".into(),
        SexCounts {
            men: count,
            women: 0,
        },
    );
    place.pops[1].employment[1] = place.buildings[1].employment[1].clone();
    // The first household owns the farm: an owner's workers would stay (CK-700).
    place.buildings[1].heir = Some(0);
    fill_monthly_hiring(&rules, place).unwrap();
    assert_eq!(place.buildings[1].employment[1].workers, 0);
    assert_eq!(place.pops[1].employment[1].workers, 0);
    assert!(place.buildings[1].employment[1].sex_jobs.is_empty());
}

#[test]
fn trade_hand_prices_the_most_held_ordinary_job_and_breaks_ties_by_pool_order() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let def = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    let mut second = def.methods[0].jobs[0].clone();
    second.id = "second_job".into();
    def.methods[0].jobs.push(second);
    let building = &mut state.places[0].buildings[1];
    building.wage_offers.insert("peasant_labour".into(), 10);
    building.wage_offers.insert("second_job".into(), 25);
    building.employment[0].jobs =
        BTreeMap::from([("peasant_labour".into(), 1), ("second_job".into(), 2)]);
    assert_eq!(trade_data::pop_wage(&rules, &state.places[0], 0), 25);
    state.places[0].buildings[1].employment[0]
        .jobs
        .insert("peasant_labour".into(), 2);
    assert_eq!(trade_data::pop_wage(&rules, &state.places[0], 0), 10);
}

#[test]
fn wage_offers_and_claims_round_trip() {
    let (_, mut state) = daily_accounting_fixture();
    let building = &mut state.places[0].buildings[1];
    building.wage_offers.insert("field_hands".into(), 12_000);
    building.wage_arrears.insert(0, 17_000);
    building.wage_current.insert(0, 4_000);
    for pop in &mut state.places[0].pops {
        pop.consumption.pantry_hunger_centi.clear();
    }
    let restored = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(restored.to_bytes().unwrap(), state.to_bytes().unwrap());
    assert_eq!(
        restored.places[0].buildings[1].wage_offers,
        state.places[0].buildings[1].wage_offers
    );
    assert_eq!(
        restored.places[0].buildings[1].wage_arrears,
        state.places[0].buildings[1].wage_arrears
    );
    assert_eq!(
        restored.places[0].buildings[1].wage_current,
        state.places[0].buildings[1].wage_current
    );
}

#[test]
fn saved_claims_must_name_live_non_owner_creditors() {
    let (rules, mut state) = daily_accounting_fixture();
    state.places[0].buildings[1]
        .wage_offers
        .insert("peasant_labour".into(), 1000);
    state.places[0].buildings[1].wage_arrears.insert(0, 42);
    assert!(validate_wage_state(&rules, &state).is_ok());
    state.places[0].buildings[1].wage_arrears.insert(1, 5);
    assert!(validate_wage_state(&rules, &state).is_err());
    state.places[0].buildings[1].wage_arrears.remove(&1);
    state.places[0].buildings[1].wage_arrears.insert(0, 0);
    assert!(validate_wage_state(&rules, &state).is_err());
    state.places[0].buildings[1].wage_arrears.insert(0, 42);
    state.places[0].pops[0].workers = 0;
    state.places[0].pops[0].dependents = 0;
    assert!(validate_wage_state(&rules, &state).is_err());
}

#[test]
fn gaining_ownership_writes_off_the_creditors_claims() {
    let (_, mut state) = daily_accounting_fixture();
    let place = &mut state.places[0];
    place.buildings[1].wage_arrears.insert(0, 42);
    place.buildings[1].wage_current.insert(0, 7);
    assign_job(place, 1, 0, "peasant_labour", 1).unwrap();
    assert!(place.buildings[1].wage_arrears.is_empty());
    assert!(place.buildings[1].wage_current.is_empty());
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "This witness compares several wage and source order cases together."
)]
fn wage_comparison_excludes_equal_sources_and_orders_below_posted_by_wage_per_head() {
    let rules = tiny_rules();
    let pop = |workers, job| PopState {
        delivery_plan: births::DeliveryPlan::default(),
        leave_carry: 0,
        ageing: population::Ageing::default(),
        employment_allocations: Default::default(),
        condition_states: None,
        cell_weights: weight::CellWeights::default(),
        cold_state: cold::ColdState::default(),
        clothing_state: state_records::body::ClothingState::default(),
        disease_state: disease::DiseaseStates::default(),
        death_plans: deaths::DeathPlans::default(),
        demography: deaths::DemographyCounters::default(),
        cells: population::Population::default(),
        id: 0,
        kind: "peasant".to_owned(),
        culture: "connachta".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers,
        dependents: 0,
        employment: vec![job],
        stock: vec![0],
        consumption: PopConsumption::default(),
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
            boat_wear: state_records::work::BoatWear::default(),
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
        employment: vec![Employment::default(); 3],
        stock: vec![0],
        storehouse_accounts: None,
        production_carries: vec![vec![0]],
        method_suitability: vec![vec![1000]],
        herd_birth_carries: Vec::new(),
        herd_death_carries: Vec::new(),
        recipe_state: RecipeState::default(),
        herd_product_carries: Vec::new(),
        herd_grazing_sums: Vec::new(),
        wage_offers: BTreeMap::from([("peasant_labour".into(), 100)]),
        wage_arrears: BTreeMap::new(),
        wage_current: BTreeMap::new(),

        fee_pending: vec![0],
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
        supply_cache: state_records::supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "wage-fixture".to_owned(),
        pops: vec![
            pop(
                10,
                Employment {
                    sex_jobs: BTreeMap::new(),
                    jobs: BTreeMap::from([("peasant_labour".into(), 10)]),

                    workers: 10,
                    labour: BTreeMap::new(),
                },
            ),
            pop(
                10,
                Employment {
                    sex_jobs: BTreeMap::new(),
                    jobs: BTreeMap::from([("peasant_labour".into(), 9)]),

                    workers: 9,
                    labour: BTreeMap::new(),
                },
            ),
            pop(
                10,
                Employment {
                    sex_jobs: BTreeMap::new(),
                    jobs: BTreeMap::from([("peasant_labour".into(), 4)]),

                    workers: 4,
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
    assert_eq!(pop_wage_per_head(&rules, &place, 0).unwrap(), 100);
    assert_eq!(pop_wage_per_head(&rules, &place, 1).unwrap(), 90);
    assert_eq!(pop_wage_per_head(&rules, &place, 2).unwrap(), 40);
    assert!(!source_can_fill(&place.pops[0], "labourer", 100, 100));
    assert!(source_can_fill(&place.pops[1], "labourer", 100, 90));
    let order = source_order(&rules, &place, "labourer", 100, &[10, 10, 10]).unwrap();
    assert_eq!(order, [2, 1]);
}
