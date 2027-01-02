//! Tests for housing.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The housing fixture verifies each split and preserved total together."
)]
fn housing_fill_splits_non_divisible_overflow_and_preserves_totals() {
    let rules = tiny_rules();
    let pop = PopState {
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
        workers: 27,
        dependents: 0,
        employment: vec![Employment::default()],
        stock: vec![0],
        consumption: PopConsumption::default(),
        counters: CounterBuckets::default(),
        short_on_rent: false,
        housed_last: false,
        genetics: PopGenetics::default(),
        pending_births: 0,
        pending_deaths: 0,
    };
    let farm = BuildingState {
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
        employment: vec![Employment::default()],
        stock: vec![0],
        storehouse_accounts: None,
        production_carries: vec![vec![0]],
        method_suitability: vec![vec![1000]],
        herd_birth_carries: Vec::new(),
        herd_death_carries: Vec::new(),
        recipe_state: RecipeState::default(),
        herd_product_carries: Vec::new(),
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
    let place = PlaceState {
        month_food_reference: None,
        market: good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: state_records::supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "fort".to_owned(),
        pops: vec![pop],
        buildings: vec![farm],
        prices_milli: vec![0],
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
    let fill = housing_fill(&rules, &place, 3).unwrap();
    assert_eq!((fill.basic_capacity, fill.makeshift_capacity), (17, 3));
    assert_eq!(fill.pops[0].basic, 23);
    assert_eq!(fill.pops[0].makeshift, 4);
    assert_eq!(fill.pops[0].crowding_pm, Some(1349));
    assert_eq!(fill.basic_occupants, 23);
    assert_eq!(fill.makeshift_occupants, 4);
    assert_eq!(fill.building_occupants, [23]);
    assert_eq!(fill.crowding_pm, 1350);
}

#[expect(
    clippy::too_many_lines,
    reason = "The housing fixture spells out one place with its building literal."
)]
fn housing_test_place(
    rules: &mut Rules,
    per_level: u32,
    levels: &[u32],
    populations: &[(u64, u64)],
    employment_by_pop: &[Vec<Employment>],
) -> PlaceState {
    rules
        .housing_milli_per_unit
        .insert("farm".to_owned(), per_level * 200);
    let buildings = levels
        .iter()
        .enumerate()
        .map(|(building_index, level)| BuildingState {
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
            levels: *level,
            units: (*level) * 5,
            method_levels: vec![1],
            level_records: LevelRecords::default(),
            herds: Vec::new(),
            employment: employment_by_pop
                .iter()
                .map(|employment| employment[building_index].clone())
                .collect(),
            stock: vec![0],
            storehouse_accounts: None,
            production_carries: vec![vec![0]],
            method_suitability: vec![vec![1000]],
            herd_birth_carries: Vec::new(),
            herd_death_carries: Vec::new(),
            recipe_state: RecipeState::default(),
            herd_product_carries: Vec::new(),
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
        })
        .collect::<Vec<_>>();
    let pops = populations
        .iter()
        .zip(employment_by_pop)
        .map(|((workers, dependents), employment)| PopState {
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
            workers: *workers,
            dependents: *dependents,
            employment: employment.clone(),
            stock: vec![0],
            consumption: PopConsumption::default(),
            counters: CounterBuckets::default(),
            short_on_rent: false,
            housed_last: false,
            genetics: PopGenetics::default(),
            pending_births: 0,
            pending_deaths: 0,
        })
        .collect();
    PlaceState {
        month_food_reference: None,
        market: good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: state_records::supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "housing-fixture".to_owned(),
        pops,
        buildings,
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
    }
}

#[test]
fn housing_rounds_once_per_building_from_capacity_units() {
    let mut rules = tiny_rules();
    let mut place = housing_test_place(&mut rules, 17, &[1], &[], &[]);
    place.buildings[0].units = 7;
    assert_eq!(housing_fill(&rules, &place, 0).unwrap().basic_capacity, 23);
    place.buildings[0].levels = 0;
    assert_eq!(housing_fill(&rules, &place, 0).unwrap().basic_capacity, 23);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The specification requires one shared conservation assertion across all thirteen housing vectors."
)]
fn housing_fill_matches_all_spec_vectors() {
    let check = |name: &str,
                 per_level: u32,
                 levels: &[u32],
                 shelter: u64,
                 populations: &[(u64, u64)],
                 jobs: &[Vec<Employment>],
                 expected_basic: &[u64],
                 expected_makeshift: &[u64],
                 expected_buildings: &[u64],
                 expected_pop_crowding: &[Option<u64>],
                 expected_place_crowding: u64| {
        let mut rules = tiny_rules();
        let place = housing_test_place(&mut rules, per_level, levels, populations, jobs);
        let fill = housing_fill(&rules, &place, shelter).unwrap();
        assert_eq!(
            fill.pops.iter().map(|pop| pop.basic).collect::<Vec<_>>(),
            expected_basic,
            "{name}: basic by pop"
        );
        assert_eq!(
            fill.pops
                .iter()
                .map(|pop| pop.makeshift)
                .collect::<Vec<_>>(),
            expected_makeshift,
            "{name}: makeshift by pop"
        );
        assert_eq!(
            fill.building_occupants, expected_buildings,
            "{name}: basic by building"
        );
        assert_eq!(
            fill.pops
                .iter()
                .map(|pop| pop.crowding_pm)
                .collect::<Vec<_>>(),
            expected_pop_crowding,
            "{name}: per-pop crowding"
        );
        assert_eq!(
            fill.crowding_pm, expected_place_crowding,
            "{name}: place crowding"
        );
        assert_eq!(
            fill.basic_occupants,
            expected_basic.iter().sum::<u64>(),
            "{name}: basic occupants conserve population allocation"
        );
        assert_eq!(
            fill.makeshift_occupants,
            expected_makeshift.iter().sum::<u64>(),
            "{name}: makeshift occupants conserve population allocation"
        );
        assert_eq!(
            fill.basic_occupants,
            expected_buildings.iter().sum::<u64>(),
            "{name}: building occupancy conserves basic allocation"
        );
    };

    check(
        "F1 counterexample",
        1,
        &[1],
        0,
        &[(1, 0), (9, 0)],
        &[
            vec![Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::new(),

                workers: 1,
                labour: BTreeMap::new(),
            }],
            vec![Employment::default()],
        ],
        &[1, 9],
        &[0, 0],
        &[10],
        &[Some(10_000), Some(10_000)],
        10_000,
    );
    check(
        "zero-capacity basic",
        17,
        &[],
        5,
        &[(8, 0)],
        &[vec![]],
        &[0],
        &[8],
        &[],
        &[Some(1600)],
        1600,
    );
    check(
        "non-divisible overflow",
        17,
        &[1],
        3,
        &[(27, 0)],
        &[vec![Employment::default()]],
        &[23],
        &[4],
        &[23],
        &[Some(1349)],
        1350,
    );
    check(
        "divisible overflow",
        20,
        &[1],
        10,
        &[(45, 0)],
        &[vec![Employment::default()]],
        &[30],
        &[15],
        &[30],
        &[Some(1500)],
        1500,
    );
    check(
        "two unhoused pops",
        17,
        &[1],
        3,
        &[(10, 0), (17, 0)],
        &[vec![Employment::default()], vec![Employment::default()]],
        &[9, 14],
        &[1, 3],
        &[23],
        &[Some(1350), Some(1348)],
        1350,
    );
    check(
        "underfull building",
        28,
        &[1],
        10,
        &[(10, 10), (12, 0)],
        &[
            vec![Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::new(),

                workers: 10,
                labour: BTreeMap::new(),
            }],
            vec![Employment::default()],
        ],
        &[20, 8],
        &[0, 4],
        &[28],
        &[Some(1000), Some(800)],
        842,
    );
    check(
        "split employment",
        17,
        &[1, 1],
        0,
        &[(2, 1)],
        &[vec![
            Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::new(),

                workers: 1,
                labour: BTreeMap::new(),
            },
            Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::new(),

                workers: 1,
                labour: BTreeMap::new(),
            },
        ]],
        &[3],
        &[0],
        &[2, 1],
        &[Some(88)],
        88,
    );
    check(
        "fully employed over two buildings",
        17,
        &[1, 2],
        0,
        &[(24, 16)],
        &[vec![
            Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::new(),

                workers: 12,
                labour: BTreeMap::new(),
            },
            Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::new(),

                workers: 12,
                labour: BTreeMap::new(),
            },
        ]],
        &[40],
        &[0],
        &[17, 23],
        &[Some(784)],
        784,
    );
    check(
        "partial employment",
        17,
        &[1],
        0,
        &[(4, 6)],
        &[vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::new(),

            workers: 3,
            labour: BTreeMap::new(),
        }]],
        &[10],
        &[0],
        &[10],
        &[Some(588)],
        588,
    );
    check(
        "zero workers",
        17,
        &[1],
        0,
        &[(0, 5)],
        &[vec![Employment::default()]],
        &[5],
        &[0],
        &[5],
        &[Some(294)],
        294,
    );
    check(
        "two pops over one building",
        17,
        &[1],
        10,
        &[(6, 6), (4, 3)],
        &[
            vec![Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::new(),

                workers: 6,
                labour: BTreeMap::new(),
            }],
            vec![Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::new(),

                workers: 4,
                labour: BTreeMap::new(),
            }],
        ],
        &[11, 6],
        &[1, 1],
        &[17],
        &[Some(933), Some(885)],
        703,
    );
    check(
        "no housing",
        17,
        &[],
        0,
        &[(30, 0)],
        &[vec![]],
        &[0],
        &[0],
        &[],
        &[Some(2000)],
        2000,
    );
    check(
        "a pop died off",
        17,
        &[1],
        5,
        &[(0, 0), (12, 8)],
        &[
            vec![Employment::default()],
            vec![Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::new(),

                workers: 10,
                labour: BTreeMap::new(),
            }],
        ],
        &[0, 17],
        &[0, 3],
        &[17],
        &[None, Some(940)],
        909,
    );
}

#[test]
fn monastery_owners_use_basic_first_and_shelter_only_after_basic_is_full() {
    let mut rules = tiny_rules();
    rules.housing_milli_per_unit.insert("farm".to_owned(), 2800);
    let mut place = housing_test_place(
        &mut rules,
        14,
        &[1],
        &[(5, 0), (5, 0), (6, 0)],
        &[
            vec![Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::new(),

                workers: 5,
                labour: BTreeMap::new(),
            }],
            vec![Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::new(),

                workers: 5,
                labour: BTreeMap::new(),
            }],
            vec![Employment::default()],
        ],
    );
    place.pops[0].kind = "clergy".to_owned();
    place.pops[1].kind = "labourer".to_owned();
    let fill = housing_fill(&rules, &place, 3).unwrap();
    assert_eq!(
        fill.pops.iter().map(|pop| pop.basic).collect::<Vec<_>>(),
        [5, 5, 4],
        "the monastery's own workers are housed before the homeless peasant"
    );
    assert_eq!(
        fill.pops
            .iter()
            .map(|pop| pop.makeshift)
            .collect::<Vec<_>>(),
        [0, 0, 2],
        "makeshift shelter receives people only after all 14 basic spaces are filled"
    );
    assert_eq!(fill.basic_occupants, 14);
    assert_eq!(fill.makeshift_occupants, 2);
    assert_eq!(fill.building_occupants, [14]);
}
