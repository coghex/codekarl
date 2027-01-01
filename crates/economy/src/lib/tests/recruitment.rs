//! Tests for recruitment.

use super::*;

#[test]
fn monk_recruitment_preserves_source_dependent_share_and_joins_as_workers() {
    let (rules, mut state) = daily_accounting_fixture();
    let mut source = state.places.remove(0);
    source.id = "source".to_owned();
    source.pops[0].workers = 100;
    source.pops[0].dependents = 40;
    source.pops[0].employment.fill(Employment::default());
    let mut destination = source.clone();
    destination.id = "destination".to_owned();
    destination.pops.clear();
    for building in &mut destination.buildings {
        building.employment.clear();
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.pops.clear();
        }
    }
    let mut places = vec![source, destination];
    let (moved, destination_pop) =
        move_recruits(&rules, &mut places, 0, 0, 1, 1, "clergy", "monks", 10).unwrap();
    assert_eq!(moved, 10);
    assert_eq!(
        (places[0].pops[0].workers, places[0].pops[0].dependents),
        (93, 37)
    );
    assert_eq!(
        (
            places[1].pops[destination_pop].kind.as_str(),
            places[1].pops[destination_pop].workers,
            places[1].pops[destination_pop].dependents
        ),
        ("clergy", 10, 0),
    );
}

#[expect(
    clippy::too_many_lines,
    reason = "The fixture is one literal place with every dimension of the saved state visible."
)]
pub(super) fn monastery_movement_fixture() -> (Rules, PlaceState) {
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
        clothing_state: clothing::ClothingState::default(),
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
        supply_cache: supply::Cache::default(),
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

fn remote_recruitment_result(range_m: u32, distance_m: u32, position_kind: &str) -> u64 {
    let (mut rules, mut source) = monastery_movement_fixture();
    rules.leave_pm = 1000;
    rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "monastery")
        .unwrap()
        .recruit_range_m = Some(range_m);
    source.id = "source".to_owned();
    let source_kind = if position_kind == "clergy" {
        "clergy"
    } else {
        "peasant"
    };
    let source_pop = source
        .pops
        .iter_mut()
        .find(|pop| pop.kind == source_kind)
        .unwrap();
    source_pop.employment[0] = Employment::default();
    source_pop.workers = 100;

    let mut destination = source.clone();
    destination.id = "destination".to_owned();
    destination.pops.clear();
    destination.buildings[0].employment.clear();
    let nearby = BTreeMap::from([(
        "destination".to_owned(),
        vec![NearbyPlace {
            id: "source".to_owned(),
            distance_m,
        }],
    )]);
    let allowance = match position_kind {
        "clergy" => [10, 0],
        "labourer" => [0, 10],
        _ => unreachable!("test uses a supported recruitment kind"),
    };
    let mut places = vec![destination, source];
    let movement =
        move_open_positions(&rules, &mut places, &nearby, &[vec![allowance], Vec::new()]).unwrap();
    movement[0].iter().sum()
}

#[test]
fn farm_default_range_is_ground_distance_and_inclusive() {
    assert!(remote_recruitment_result(30_000, 29_959, "labourer") > 0);
    assert_eq!(remote_recruitment_result(30_000, 30_475, "labourer"), 0);
}

#[test]
fn monastery_recruits_both_position_kinds_through_100_ground_km_only() {
    assert!(remote_recruitment_result(100_000, 99_692, "clergy") > 0);
    assert!(remote_recruitment_result(100_000, 99_692, "labourer") > 0);
    assert_eq!(remote_recruitment_result(100_000, 100_208, "clergy"), 0);
    assert_eq!(remote_recruitment_result(100_000, 100_208, "labourer"), 0);
}

#[test]
fn movement_recruits_from_the_nearer_of_two_in_range_sources_first() {
    let (mut rules, mut near) = monastery_movement_fixture();
    rules.leave_pm = 1000;
    let mut destination = near.clone();
    destination.id = "destination".to_owned();
    destination.pops.clear();
    destination.buildings[0].employment.clear();

    near.id = "near".to_owned();
    let near_pop = near
        .pops
        .iter_mut()
        .find(|pop| pop.kind == "peasant")
        .unwrap();
    near_pop.workers = 30;
    near_pop.employment[0] = Employment::default();

    let mut far = near.clone();
    far.id = "far".to_owned();
    let mut places = vec![destination, near, far];
    let nearby = BTreeMap::from([(
        "destination".to_owned(),
        vec![
            NearbyPlace {
                id: "near".to_owned(),
                distance_m: 74_898, // d=145 at row 15777
            },
            NearbyPlace {
                id: "far".to_owned(),
                distance_m: 99_692, // d=193 at row 15777
            },
        ],
    )]);

    let moved = move_open_positions(
        &rules,
        &mut places,
        &nearby,
        &[vec![[10, 0]], vec![], vec![]],
    )
    .unwrap();

    assert_eq!(
        places[1].pops[0].workers, 25,
        "the nearer source fills first"
    );
    assert_eq!(
        places[2].pops[0].workers, 30,
        "the farther source is untouched"
    );
    assert_eq!(
        places[0]
            .pops
            .iter()
            .find(|pop| pop.kind == "clergy")
            .unwrap()
            .workers,
        5
    );
    assert_eq!(moved[0].iter().sum::<u64>(), 5);
}

#[test]
fn movement_counts_filled_positions_by_the_original_pop_index() {
    let (rules, place) = monastery_movement_fixture();
    let mut places = vec![place];
    let moved =
        move_open_positions(&rules, &mut places, &BTreeMap::new(), &[vec![[5, 5]]]).unwrap();
    let place = &places[0];
    let monk_workers = place
        .pops
        .iter()
        .find(|pop| pop.kind == "clergy")
        .unwrap()
        .employment[0]
        .workers;
    let labourer_workers = place
        .pops
        .iter()
        .find(|pop| pop.kind == "labourer")
        .unwrap()
        .employment[0]
        .workers;
    assert_eq!(monk_workers, 5, "three of five monk positions were open");
    assert_eq!(
        labourer_workers, 5,
        "two of five labourer positions were open"
    );
    assert_eq!(
        moved[0].iter().sum::<u64>(),
        5,
        "movement counts workers and dependent shares"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture lists every field of a place."
)]
fn one_source_leave_budget_is_shared_across_two_destinations() {
    let (mut rules, fixture) = monastery_movement_fixture();
    rules.leave_pm = 500;
    let empty_destination = |id: &str| {
        let mut place = fixture.clone();
        place.id = id.to_owned();
        place.pops.clear();
        place.buildings[0].employment.clear();
        place
    };
    let source = PlaceState {
        month_food_reference: None,
        market: good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "source".to_owned(),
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
        }],
        buildings: Vec::new(),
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
    let mut places = vec![
        empty_destination("first"),
        empty_destination("second"),
        source,
    ];
    let nearby = BTreeMap::from([
        (
            "first".to_owned(),
            vec![NearbyPlace {
                id: "source".to_owned(),
                distance_m: 1000,
            }],
        ),
        (
            "second".to_owned(),
            vec![NearbyPlace {
                id: "source".to_owned(),
                distance_m: 1000,
            }],
        ),
    ]);
    let moved = move_open_positions(
        &rules,
        &mut places,
        &nearby,
        &[vec![[10, 10]], vec![[10, 10]], vec![]],
    )
    .unwrap();
    assert_eq!(places[2].pops[0].workers, 5);
    assert_eq!(moved[0].iter().sum::<u64>(), 5);
    assert_eq!(moved[1].iter().sum::<u64>(), 0);
}

#[test]
fn monthly_worker_hiring_and_movement_share_the_position_rate_cap() {
    let (rules, mut place) = monastery_movement_fixture();
    let allowance = fill_monthly_hiring(&rules, &mut place).unwrap();
    let before = place
        .pops
        .iter()
        .map(|pop| pop.employment[0].workers)
        .collect::<Vec<_>>();
    let mut places = vec![place];
    move_open_positions_with_floors(
        &rules,
        &mut places,
        &BTreeMap::new(),
        &[allowance],
        &BTreeMap::new(),
    )
    .unwrap();
    let place = &places[0];
    for (kind, index) in [("clergy", 0), ("labourer", 1)] {
        let after = place
            .pops
            .iter()
            .filter(|pop| pop.kind == kind)
            .map(|pop| pop.employment[0].workers)
            .sum::<u64>();
        assert!(
            after - before[index + 1] <= 1,
            "{kind} intake must stay at max(1, floor(open × 100 / 1000))"
        );
    }
}

#[test]
fn monastery_hires_by_job_and_ownership_belongs_to_monks() {
    let (rules, mut place) = monastery_movement_fixture();
    fill_local_hiring(&rules, &mut place).unwrap();
    assert_eq!(place.pops[1].employment[0].jobs.get("monks"), Some(&3));
    assert_eq!(place.pops[2].employment[0].jobs.get("monks"), None);
    assert_eq!(resolve_owner_shares(&mut place, 0).unwrap(), [0, 1000, 0]);
}

#[test]
fn movement_refuses_an_offer_below_destination_minimum() {
    let (mut rules, mut place) = monastery_movement_fixture();
    rules
        .pop_types
        .iter_mut()
        .find(|pop| pop.id == "labourer")
        .unwrap()
        .min_wage_pm = 1000;
    place.pops.truncate(1);
    place.pops[0].workers = 10;
    place.pops[0].consumption.necessities_pm = 1000;
    place.pops[0].consumption.food_part_pm = 1000;
    place.buildings[0].employment.truncate(1);
    place.buildings[0]
        .wage_offers
        .insert("field_hands".into(), 6_000);
    let budgets = vec![vec![JobBudget {
        id: "field_hands".into(),
        remaining: u64::MAX,
    }]];
    let mut places = vec![place];
    move_open_positions_with_floors(
        &rules,
        &mut places,
        &BTreeMap::new(),
        &[budgets],
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(places[0].pops.len(), 1);
    assert_eq!(places[0].pops[0].workers, 10);
}

#[test]
fn idle_labourers_do_not_become_monastery_owners() {
    let (rules, mut place) = monastery_movement_fixture();
    place.pops[2].workers = 4;
    assert_eq!(unemployed_workers(&place, 2).unwrap(), 1);
    fill_local_hiring(&rules, &mut place).unwrap();
    assert_eq!(
        place.pops[2].employment[0].jobs.get("field_hands"),
        Some(&4)
    );
    assert_eq!(resolve_owner_shares(&mut place, 0).unwrap(), [0, 1000, 0]);
}

#[test]
fn moved_pantry_hunger_is_not_reformed_as_a_second_stock_unit() {
    let (rules, state) = daily_accounting_fixture();
    let mut destination = state.places[0].pops[0].clone();
    destination.stock[0] = 0;
    destination.consumption.pantry_hunger_centi[0] = 90;
    assert!(receive_pantry_share(&rules, &mut destination, 0, 90).unwrap());
    assert_eq!(
        destination.stock[0], 0,
        "already-opened food cannot be credited again"
    );
    assert_eq!(destination.consumption.pantry_hunger_centi[0], 180);
}

#[test]
fn character_floor_clips_recruitment_before_job_and_stock_accounting() {
    let (rules, mut place) = monastery_movement_fixture();
    place.pops.truncate(1);
    place.buildings[0].employment.truncate(1);
    place.pops[0].workers = 2;
    place.pops[0].dependents = 2;
    place.pops[0].stock[0] = 4;
    let mut places = vec![place];
    let floors = BTreeMap::from([(("monastery-fixture".to_owned(), 0), 2)]);
    let moved = move_open_positions_with_floors(
        &rules,
        &mut places,
        &BTreeMap::new(),
        &[vec![vec![JobBudget {
            id: "field_hands".into(),
            remaining: 2,
        }]]],
        &floors,
    )
    .unwrap();
    assert_eq!(
        (places[0].pops[0].workers, places[0].pops[0].dependents),
        (1, 1)
    );
    let recruit = places[0]
        .pops
        .iter()
        .find(|p| p.kind == "labourer")
        .unwrap();
    assert_eq!(
        (recruit.workers, recruit.dependents, recruit.stock[0]),
        (1, 1, 2)
    );
    assert_eq!(recruit.employment[0].workers, 1);
    assert_eq!(moved[0].iter().sum::<u64>(), 2);
}

#[test]
fn monk_recruitment_clips_head_count_before_employment() {
    let (rules, mut place) = monastery_movement_fixture();
    place.pops.truncate(1);
    place.buildings[0].employment.truncate(1);
    place.pops[0].workers = 2;
    place.pops[0].dependents = 2;
    place.pops[0].stock[0] = 4;
    let floors = BTreeMap::from([((place.id.clone(), 0), 3)]);
    let mut places = vec![place];
    let moved = move_open_positions_with_floors(
        &rules,
        &mut places,
        &BTreeMap::new(),
        &[vec![vec![JobBudget {
            id: "monks".into(),
            remaining: 4,
        }]]],
        &floors,
    )
    .unwrap();
    assert_eq!(places[0].pops[0].workers + places[0].pops[0].dependents, 3);
    let monk = places[0].pops.iter().find(|p| p.kind == "clergy").unwrap();
    assert_eq!(
        (
            monk.workers,
            monk.dependents,
            monk.stock[0],
            monk.employment[0].workers
        ),
        (1, 0, 1, 1)
    );
    assert_eq!(moved[0].iter().sum::<u64>(), 1);
}

#[test]
fn neighbour_recruitment_respects_the_source_floor() {
    let (rules, mut source) = monastery_movement_fixture();
    source.id = "source".into();
    source.pops.truncate(1);
    source.buildings[0].employment.truncate(1);
    source.pops[0].workers = 2;
    source.pops[0].dependents = 2;
    source.pops[0].stock[0] = 4;
    let mut destination = source.clone();
    destination.id = "destination".into();
    destination.pops.clear();
    destination.buildings[0].employment.clear();
    let nearby = BTreeMap::from([(
        "destination".into(),
        vec![NearbyPlace {
            id: "source".into(),
            distance_m: 1,
        }],
    )]);
    let floors = BTreeMap::from([(("source".to_owned(), 0), 2)]);
    let mut places = vec![destination, source];
    let movement = move_open_positions_with_floors(
        &rules,
        &mut places,
        &nearby,
        &[
            vec![vec![JobBudget {
                id: "field_hands".into(),
                remaining: 2,
            }]],
            Vec::new(),
        ],
        &floors,
    )
    .unwrap();
    assert_eq!(places[1].pops[0].workers + places[1].pops[0].dependents, 2);
    assert_eq!(places[0].pops[0].workers, 1);
    assert_eq!(places[0].pops[0].dependents, 1);
    assert_eq!(places[0].pops[0].stock[0], 2);
    assert_eq!(movement[0][0], 2);
}

#[test]
fn new_pop_slots_do_not_change_existing_indices() {
    let (_, mut place) = monastery_movement_fixture();
    let before = place.pops.clone();
    let index = ensure_pop(
        &mut place,
        "new-kind",
        "new-culture",
        "new-religion",
        &mut 1,
    )
    .unwrap();
    assert_eq!(index, before.len());
    assert_eq!(&place.pops[..before.len()], &before);
}

#[test]
fn movement_does_not_reuse_a_slot_with_an_unsettled_estate() {
    let (_, mut place) = monastery_movement_fixture();
    place.pops[0].id = 42;
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let kind = place.pops[0].kind.clone();
    let culture = place.pops[0].culture.clone();
    let religion = place.pops[0].religion.clone();
    let mut book = contracts::ContractBook::default();
    book.estates.insert(
        42,
        contracts::EstateHold {
            pop: 42,
            place: place.id.clone(),
            ..contracts::EstateHold::default()
        },
    );
    let old_len = place.pops.len();
    let index =
        ensure_pop_with_estates(&mut place, &kind, &culture, &religion, &mut 100, &book).unwrap();
    assert_eq!(index, old_len);
    assert_eq!(place.pops[0].id, 42);
    assert_ne!(place.pops[index].id, 42);
    place.pops[index].workers = 1;
    let next =
        ensure_pop_with_estates(&mut place, &kind, &culture, &religion, &mut 101, &book).unwrap();
    assert_eq!(next, index);
}

#[test]
fn refused_cross_place_recruitment_rolls_back_both_places() {
    let (rules, source) = monastery_movement_fixture();
    let mut destination = source.clone();
    destination.id = "bad-destination".to_owned();
    destination.pops.clear();
    destination.buildings[0].employment.clear();
    destination.prices_milli.clear();
    let mut places = vec![source, destination];
    let before = places.clone();
    let mut next_serial = 42;
    assert!(
        move_recruits_with_serial(
            &rules,
            &mut places,
            &mut next_serial,
            0,
            0,
            1,
            0,
            "labourer",
            "field_hands",
            1
        )
        .is_err()
    );
    assert_eq!(next_serial, 42, "a refused move cannot consume a serial");
    assert_eq!(
        places, before,
        "a refusal cannot partially commit either place"
    );
}
