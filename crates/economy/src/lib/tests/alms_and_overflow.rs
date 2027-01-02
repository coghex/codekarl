//! Tests for alms and overflow.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The overflow witness lists every account it moves in one literal flow."
)]
fn overflow_moves_from_building_through_alms_then_source_accounts() {
    let mut rules = tiny_rules();
    rules.buildings[0].methods[0].jobs[0].places = 1;
    rules.goods[0].id = "oats".to_owned();
    rules.goods[0].volume_ml = 100_000;
    rules.goods[0].pop_limit_milli = 1_000_000;
    let pop = |kind: &str| PopState {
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
        kind: kind.to_owned(),
        culture: "ulaid".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers: 1,
        dependents: 0,
        employment: Vec::new(),
        stock: vec![7],
        consumption: PopConsumption::default(),
        counters: CounterBuckets::default(),
        short_on_rent: false,
        housed_last: false,
        genetics: PopGenetics::default(),
        pending_births: 0,
        pending_deaths: 0,
    };
    let mut pops = vec![pop("peasant"), pop("labourer")];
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
        employment: vec![
            Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::new(),

                workers: 1,
                labour: BTreeMap::new(),
            },
            Employment::default(),
        ],
        stock: vec![1],
        storehouse_accounts: None,
        production_carries: Vec::new(),
        method_suitability: Vec::new(),
        herd_birth_carries: Vec::new(),
        herd_death_carries: Vec::new(),
        recipe_state: RecipeState::default(),
        herd_product_carries: Vec::new(),
        herd_grazing_sums: Vec::new(),
        wage_offers: BTreeMap::new(),
        wage_arrears: BTreeMap::new(),
        wage_current: BTreeMap::new(),

        fee_pending: Vec::new(),
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![0; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        labour_days: BTreeMap::new(),
        earnings: workshop_earnings::WorkshopEarnings::default(),
    };
    let storehouse = BuildingState {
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
        kind: "storehouse".to_owned(),
        levels: 1,
        units: 0,
        method_levels: vec![1, 0, 0],
        level_records: LevelRecords::default(),
        herds: Vec::new(),
        employment: vec![Employment::default()],
        stock: vec![0],
        storehouse_accounts: Some(StorehouseAccounts {
            pops: vec![vec![0], vec![0]],
            communal: vec![0],
        }),
        production_carries: Vec::new(),
        method_suitability: Vec::new(),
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
        fee_carries: vec![vec![0]; 3],
        wage_history: vec![0; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        labour_days: BTreeMap::new(),
        earnings: workshop_earnings::WorkshopEarnings::default(),
    };
    let mut buildings = vec![farm, storehouse];
    let mut ledger = PlaceProductionLedger::new("fort", 1, 3);
    settle_overflow(
        &rules,
        &food_plan::AlmsDay::default(),
        &LiveCaps,
        &mut pops,
        &mut buildings,
        0,
        0,
        &[(Some(1), 2), (None, 2)],
        &mut CounterBuckets::default(),
        &mut ledger,
    )
    .unwrap();
    assert_eq!(pops[1].stock, [7], "full labourer stores receive no alms");
    let accounts = buildings[1].storehouse_accounts.as_ref().unwrap();
    assert_eq!(
        accounts.pops[1],
        [2],
        "wage overflow keeps its worker account"
    );
    assert_eq!(
        (&accounts.pops[0][..], &accounts.communal[..]),
        (&[2][..], &[0][..]),
        "overhead goes to its owner's account (CK-661)"
    );
    assert_eq!(buildings[1].stock, [4]);
    assert_eq!(ledger.lost, [0]);
}

#[test]
fn alms_go_to_a_home_with_less_than_sixty_days_of_food_of_its_own() {
    let (rules, food) = fixtures::food_lots::eel_rules();
    let mut place = fixtures::place(&rules, 1);
    let pop = &mut place.pops[0];
    pop.consumption.last_food_burn = 1_000;
    for (units, opened, order) in [
        (590, 999, vec![0]),
        (590, 1_000, vec![]),
        (0, 59_000, vec![0]),
    ] {
        pop.stock[food] = units;
        pop.consumption.pantry_kcal[food] = opened;
        assert_eq!(
            alms_order(
                &rules,
                &food_plan::AlmsDay::default(),
                std::slice::from_ref(pop),
                &[]
            )
            .unwrap(),
            order
        );
    }
}

#[test]
fn alms_order_puts_labourers_first_then_the_hungriest_pop() {
    let mut rules = tiny_rules();
    rules.goods[0].hunger_centi = 100;
    let pop = |kind: &str, food| PopState {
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
        kind: kind.to_owned(),
        culture: "ulaid".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers: 1,
        dependents: 0,
        employment: Vec::new(),
        stock: vec![food],
        consumption: PopConsumption::default(),
        counters: CounterBuckets::default(),
        short_on_rent: false,
        housed_last: false,
        genetics: PopGenetics::default(),
        pending_births: 0,
        pending_deaths: 0,
    };
    let pops = vec![pop("peasant", 0), pop("clergy", 10), pop("labourer", 100)];
    assert_eq!(
        alms_order(&rules, &food_plan::AlmsDay::default(), &pops, &[]).unwrap(),
        [2, 0, 1]
    );
    rules.goods[0].kcal = 10;
    let mut fractional = vec![pop("peasant", 1), pop("clergy", 1), pop("labourer", 100)];
    fractional[0].consumption.last_food_burn = 2;
    fractional[1].consumption.last_food_burn = 3;
    assert_eq!(
        alms_order(&rules, &food_plan::AlmsDay::default(), &fractional, &[]).unwrap(),
        [2, 1, 0]
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The shared fixture checks both pop and building routes."
)]
fn overflow_route_order_and_alms_full_store_with_account_room() {
    let mut rules = tiny_rules();
    rules.buildings[0].methods[0].jobs[0].places = 1;
    rules.goods[0].id = "oats".to_owned();
    rules.goods[0].volume_ml = 1;
    rules.goods[0].pop_limit_milli = 1000;
    let pop = |kind: &str, food| PopState {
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
        kind: kind.to_owned(),
        culture: "connachta".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers: 1,
        dependents: 0,
        employment: Vec::new(),
        stock: vec![food],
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
        employment: vec![
            Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
                workers: 1,
                labour: BTreeMap::new(),
            },
            Employment::default(),
        ],
        stock: vec![133],
        storehouse_accounts: None,
        production_carries: Vec::new(),
        method_suitability: Vec::new(),
        herd_birth_carries: Vec::new(),
        herd_death_carries: Vec::new(),
        recipe_state: RecipeState::default(),
        herd_product_carries: Vec::new(),
        herd_grazing_sums: Vec::new(),
        wage_offers: BTreeMap::new(),
        wage_arrears: BTreeMap::new(),
        wage_current: BTreeMap::new(),

        fee_pending: Vec::new(),
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![0; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        labour_days: BTreeMap::new(),
        earnings: workshop_earnings::WorkshopEarnings::default(),
    };
    let storehouse = BuildingState {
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
        kind: "storehouse".to_owned(),
        levels: 1,
        units: 0,
        method_levels: vec![1, 0, 0],
        level_records: LevelRecords::default(),
        herds: Vec::new(),
        employment: vec![Employment::default(); 2],
        stock: vec![50],
        storehouse_accounts: Some(StorehouseAccounts {
            pops: vec![vec![0], vec![0]],
            communal: vec![50],
        }),
        production_carries: Vec::new(),
        method_suitability: Vec::new(),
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
        fee_carries: vec![vec![0]; 3],
        wage_history: vec![0; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        labour_days: BTreeMap::new(),
        earnings: workshop_earnings::WorkshopEarnings::default(),
    };
    // The giver's own farm takes first, followed by its account, the church and alms (CK-661).
    let mut route_rules = rules.clone();
    route_rules.goods[0].pop_limit_milli = 450_000;
    let mut church_type = route_rules.buildings[0].clone();
    church_type.id = "monastery".to_owned();
    church_type.church = true;
    route_rules.buildings.push(church_type);
    let mut workplace = farm.clone();
    workplace.stock[0] = 58;
    let mut church = farm.clone();
    church.kind = "monastery".to_owned();
    church.stock[0] = 728;
    church.employment = vec![
        Employment::default(),
        Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::new(),

            workers: 1,
            labour: BTreeMap::new(),
        },
    ];
    let mut account = storehouse.clone();
    account.stock[0] = 22_498;
    account.storehouse_accounts.as_mut().unwrap().communal[0] = 22_498;
    let mut route_pops = vec![pop("labourer", 450), pop("peasant", 0)];
    let mut route_buildings = vec![workplace, church, account];
    // CK-517 §1.5 also credits the two units landing in each owned building.
    let mut paid_pops = route_pops.clone();
    let mut paid_buildings = route_buildings.clone();
    let mut paid_counters = CounterBuckets::default();
    let mut paid_ledger = PlaceProductionLedger::new("fort", 1, 3);
    settle_overflow_tracked(
        &route_rules,
        &food_plan::AlmsDay::default(),
        &LiveCaps,
        &mut paid_pops,
        &mut paid_buildings,
        0,
        0,
        &[(Some(0), 8)],
        &mut paid_counters,
        &mut paid_ledger,
        true,
    )
    .unwrap();
    assert_eq!(
        paid_pops[0].consumption.food_history.expected_kcal(),
        u128::from(route_rules.goods[0].kcal) * 4
    );
    assert_eq!(
        paid_pops[1].consumption.food_history.expected_kcal(),
        u128::from(route_rules.goods[0].kcal) * 4
    );
    let lost = route_pop_surplus(
        &route_rules,
        &food_plan::AlmsDay::default(),
        &LiveCaps,
        &mut route_pops,
        &mut route_buildings,
        0,
        0,
        8,
    )
    .unwrap();
    assert_eq!(lost, 0);
    assert_eq!(
        route_buildings[2]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0][0],
        2
    );
    assert_eq!(route_buildings[0].stock[0], 60);
    assert_eq!(route_buildings[1].stock[0], 730);
    assert_eq!(route_pops[1].stock[0], 2);

    // A building's own output goes to its owner, who also holds the church here (CK-661).
    let mut source = farm.clone();
    source.stock[0] = 60;
    let mut church = farm.clone();
    church.kind = "monastery".to_owned();
    church.stock[0] = 728;
    let mut empty_storehouse = storehouse.clone();
    empty_storehouse.stock[0] = 0;
    empty_storehouse
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[0] = 0;
    let mut overhead_pops = vec![pop("labourer", 450), pop("labourer", 449)];
    let mut overhead_buildings = vec![source, church, empty_storehouse];
    let mut overhead_counters = CounterBuckets::default();
    let mut overhead_ledger = PlaceProductionLedger::new("fort", 1, 3);
    settle_overflow(
        &route_rules,
        &food_plan::AlmsDay::default(),
        &LiveCaps,
        &mut overhead_pops,
        &mut overhead_buildings,
        0,
        0,
        &[(None, 2)],
        &mut overhead_counters,
        &mut overhead_ledger,
    )
    .unwrap();
    assert_eq!(overhead_pops[1].stock[0], 449);
    assert_eq!(overhead_buildings[1].stock[0], 730);
    assert_eq!(
        overhead_buildings[2]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .communal[0],
        0
    );

    // The giver owns both farms through its work; surplus can use both stores.
    let mut owned = farm.clone();
    owned.stock[0] = 58;
    owned.employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::new(),

        workers: 1,
        labour: BTreeMap::new(),
    };
    let mut work_only = farm.clone();
    work_only.stock[0] = 0;
    let mut owner_pops = vec![pop("labourer", 450), pop("peasant", 450)];
    let mut owned_buildings = vec![owned, work_only];
    assert_eq!(
        route_pop_surplus(
            &route_rules,
            &food_plan::AlmsDay::default(),
            &LiveCaps,
            &mut owner_pops,
            &mut owned_buildings,
            0,
            0,
            4
        )
        .unwrap(),
        0
    );
    assert_eq!(owned_buildings[0].stock[0], 60);
    assert_eq!(owned_buildings[1].stock[0], 2);

    let mut split_pops = vec![pop("peasant", 450), pop("peasant", 450)];
    let mut split_buildings = vec![farm.clone(), farm.clone(), farm.clone()];
    for (building, initial) in split_buildings.iter_mut().zip([59, 40, 40]) {
        building.stock[0] = initial;
        building.employment[0].workers = 1;
    }
    assert_eq!(
        route_pop_surplus(
            &route_rules,
            &food_plan::AlmsDay::default(),
            &LiveCaps,
            &mut split_pops,
            &mut split_buildings,
            0,
            0,
            12
        )
        .unwrap(),
        0
    );
    assert_eq!(
        split_buildings
            .iter()
            .map(|b| b.stock[0])
            .collect::<Vec<_>>(),
        [60, 46, 45]
    );
    let mut weighted = vec![farm.clone(), farm.clone()];
    for building in &mut weighted {
        building.stock[0] = 0;
    }
    weighted[0].employment[0].workers = 2;
    weighted[1].employment[0].workers = 1;
    assert_eq!(
        route_pop_surplus(
            &route_rules,
            &food_plan::AlmsDay::default(),
            &LiveCaps,
            &mut split_pops,
            &mut weighted,
            0,
            0,
            6
        )
        .unwrap(),
        0
    );
    assert_eq!((weighted[0].stock[0], weighted[1].stock[0]), (3, 3));

    // A worker in both farms owns both and splits by their equal owner shares.
    let mut workplaces = vec![farm.clone(), farm.clone()];
    for (building, workers) in workplaces.iter_mut().zip([2, 1]) {
        building.stock[0] = 0;
        building.employment[0] = Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::new(),

            workers,
            labour: BTreeMap::new(),
        };
    }
    let mut full_pops = vec![pop("labourer", 450), pop("peasant", 450)];
    assert_eq!(
        route_pop_surplus(
            &route_rules,
            &food_plan::AlmsDay::default(),
            &LiveCaps,
            &mut full_pops,
            &mut workplaces,
            0,
            0,
            6
        )
        .unwrap(),
        0
    );
    assert_eq!((workplaces[0].stock[0], workplaces[1].stock[0]), (3, 3));

    // A pop fills its own account at the storehouse it works in and holds, never the common stock (CK-661).
    let mut worker_store = storehouse.clone();
    worker_store.stock[0] = 0;
    worker_store.storehouse_accounts.as_mut().unwrap().communal[0] = 0;
    worker_store.employment[0].workers = 1;
    let mut full_store = storehouse.clone();
    full_store.stock[0] = 22_500;
    full_store.storehouse_accounts.as_mut().unwrap().communal[0] = 22_500;
    let mut stores = vec![full_store, worker_store];
    assert_eq!(
        route_pop_surplus(
            &route_rules,
            &food_plan::AlmsDay::default(),
            &LiveCaps,
            &mut full_pops,
            &mut stores,
            0,
            0,
            3
        )
        .unwrap(),
        0
    );
    let accounts = stores[1].storehouse_accounts.as_ref().unwrap();
    assert_eq!((accounts.pops[0][0], accounts.communal[0]), (3, 0));

    // With no job or ownership, two church buildings share by levels.
    let mut churches = vec![farm.clone(), farm.clone()];
    for (building, levels) in churches.iter_mut().zip([1, 2]) {
        building.kind = "monastery".to_owned();
        building.levels = levels;
        building.stock[0] = 0;
        building.employment = vec![
            Employment::default(),
            Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::new(),

                workers: 1,
                labour: BTreeMap::new(),
            },
        ];
    }
    assert_eq!(
        route_pop_surplus(
            &route_rules,
            &food_plan::AlmsDay::default(),
            &LiveCaps,
            &mut full_pops,
            &mut churches,
            0,
            0,
            6
        )
        .unwrap(),
        0
    );
    assert_eq!((churches[0].stock[0], churches[1].stock[0]), (2, 4));

    // An unemployed giver fills the church before giving the balance as alms.
    let mut church = farm.clone();
    church.kind = "monastery".to_owned();
    church.stock[0] = 729;
    church.employment = vec![
        Employment::default(),
        Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::new(),

            workers: 1,
            labour: BTreeMap::new(),
        },
    ];
    let mut unemployed = vec![pop("labourer", 450), pop("labourer", 448)];
    assert_eq!(
        route_pop_surplus(
            &route_rules,
            &food_plan::AlmsDay::default(),
            &LiveCaps,
            &mut unemployed,
            std::slice::from_mut(&mut church),
            0,
            0,
            3
        )
        .unwrap(),
        0
    );
    assert_eq!(church.stock[0], 730);
    assert_eq!(unemployed[1].stock[0], 450);

    // A church already filled as the giver's workplace is not retried; alms follows.
    let mut church = farm.clone();
    church.kind = "monastery".to_owned();
    church.stock[0] = 729;
    let mut church_pops = vec![pop("labourer", 450), pop("labourer", 449)];
    assert_eq!(
        route_pop_surplus(
            &route_rules,
            &food_plan::AlmsDay::default(),
            &LiveCaps,
            &mut church_pops,
            std::slice::from_mut(&mut church),
            0,
            0,
            3
        )
        .unwrap(),
        1
    );
    assert_eq!(church.stock[0], 730);
    assert_eq!(church_pops[1].stock[0], 450);

    // A full recipient's empty account is not a destination for alms.
    let mut empty_store = storehouse.clone();
    empty_store.stock[0] = 0;
    empty_store.storehouse_accounts.as_mut().unwrap().communal[0] = 0;
    let mut alms_pops = vec![pop("labourer", 450), pop("labourer", 450)];
    // Fill the giver's account to leave space only in the recipient's account.
    empty_store.stock[0] = 22_500;
    empty_store.storehouse_accounts.as_mut().unwrap().pops[0][0] = 22_500;
    assert_eq!(
        route_pop_surplus(
            &route_rules,
            &food_plan::AlmsDay::default(),
            &LiveCaps,
            &mut alms_pops,
            std::slice::from_mut(&mut empty_store),
            0,
            0,
            1
        )
        .unwrap(),
        1
    );
    assert_eq!(
        empty_store.storehouse_accounts.as_ref().unwrap().pops[1][0],
        0
    );

    // In the alms path, a full recipient is skipped even though an account has room.
    let mut source = farm.clone();
    source.stock[0] = 60;
    let mut room = storehouse.clone();
    room.stock[0] = 0;
    room.storehouse_accounts.as_mut().unwrap().communal[0] = 0;
    let mut probe = room.clone();
    assert_eq!(
        receive_storehouse(&route_rules, &mut probe, Some(1), 0, 1).unwrap(),
        0
    );
    let mut destinations = vec![source, room];
    let mut alms_pops = vec![pop("labourer", 450), pop("labourer", 450)];
    let mut counters = CounterBuckets::default();
    let mut ledger = PlaceProductionLedger::new("fort", 1, 2);
    settle_overflow(
        &route_rules,
        &food_plan::AlmsDay::default(),
        &LiveCaps,
        &mut alms_pops,
        &mut destinations,
        0,
        0,
        &[(None, 1)],
        &mut counters,
        &mut ledger,
    )
    .unwrap();
    let accounts = destinations[1].storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.pops[1][0], 0);
    assert_eq!((accounts.pops[0][0], accounts.communal[0]), (1, 0));

    // Exercise each destination with two units of room, then make each one full in turn.
    for full in 0..=5 {
        let mut ordered_pops = vec![
            pop("labourer", if full == 1 { 450 } else { 448 }),
            pop("labourer", if full == 4 { 450 } else { 448 }),
        ];
        let mut owned = farm.clone();
        owned.stock[0] = if full == 2 { 60 } else { 58 };
        owned.employment[0].workers = 1;
        let mut church = farm.clone();
        church.kind = "monastery".to_owned();
        church.stock[0] = if full == 3 { 730 } else { 728 };
        church.employment = vec![
            Employment::default(),
            Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::new(),

                workers: 1,
                labour: BTreeMap::new(),
            },
        ];
        let mut account = storehouse.clone();
        account.stock[0] = if full == 0 { 22_500 } else { 22_498 };
        account.storehouse_accounts.as_mut().unwrap().communal[0] = account.stock[0];
        let mut ordered = vec![owned, church, account];
        let extra = receive_pop(&route_rules, &mut ordered_pops[0], 0, 12).unwrap();
        let mut losses = CounterBuckets::default();
        let mut ledger = PlaceProductionLedger::new("fort", 1, 3);
        settle_overflow(
            &route_rules,
            &food_plan::AlmsDay::default(),
            &LiveCaps,
            &mut ordered_pops,
            &mut ordered,
            0,
            0,
            &[(Some(0), extra)],
            &mut losses,
            &mut ledger,
        )
        .unwrap();
        assert_eq!(ordered_pops[0].stock[0], 450);
        assert_eq!(ordered[0].stock[0], 60);
        assert_eq!(ordered[1].stock[0], 730);
        assert_eq!(ordered_pops[1].stock[0], 450);
        assert_eq!(
            ordered[2].storehouse_accounts.as_ref().unwrap().pops[0][0],
            if full == 0 { 0 } else { 2 }
        );
        let lost = if full == 5 { 2 } else { 4 };
        assert_eq!(ledger.lost[0], lost);
        assert_eq!(losses.current.losses, lost);
        assert_eq!(ordered_pops[0].counters.current.losses, lost);
    }

    let mut pops = vec![pop("labourer", 1), pop("peasant", 0)];
    let mut buildings = vec![farm, storehouse];
    let mut counters = CounterBuckets::default();
    let mut ledger = PlaceProductionLedger::new("fort", 1, 3);
    settle_overflow(
        &rules,
        &food_plan::AlmsDay::default(),
        &LiveCaps,
        &mut pops,
        &mut buildings,
        0,
        0,
        &[(Some(0), 10)],
        &mut counters,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(pops[0].stock, [1], "the source labourer is already full");
    assert_eq!(pops[1].stock, [1], "the hungry pop receives one alms unit");
    assert_eq!(
        buildings[1].stock,
        [50],
        "the full storehouse accepts nothing"
    );
    assert_eq!(ledger.lost, [9]);
    assert_eq!(counters.current.losses, 9);
    assert_eq!(pops[0].counters.current.losses, 9);
}
