//! Tests for economy save.

use super::*;

#[test]
fn daily_output_is_per_farm_and_survives_save() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let oats = good_at(&rules, "oats");
    rules.goods[oats].volume_ml = 1;
    rules.goods[oats].pop_limit_milli = 1_000_000;
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings[1].levels = 0;
    place.buildings[1].method_levels.fill(0);
    place.pops[0].workers = 1000;
    let mut second = place.buildings[0].clone();
    second.employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("peasant_labour".into(), 5)]),
        workers: 5,
        labour: BTreeMap::new(),
    };
    place.buildings.push(second);
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
    }
    place.pops[0].employment[3] = place.buildings[3].employment[0].clone();
    sync_all_levels(&rules, &mut state);
    for index in [0, 3] {
        let building = &mut state.places[0].buildings[index];
        for record in &mut building.level_records {
            for account in record.unpaid_work.values_mut() {
                *account = bigint::Big::new(12 * 144_000);
            }
        }
    }
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let mut first_only = state.clone();
    let mut second_only = state.clone();
    for record in &mut first_only.places[0].buildings[3].level_records {
        record.paused = true;
    }
    for record in &mut second_only.places[0].buildings[0].level_records {
        record.paused = true;
    }
    let date = Date {
        year: 768,
        month: 9,
        day: 15,
        hour: 12,
    };
    let ledger = run_daily_economy(&rules, &mut state, date).unwrap();
    let first_ledger = run_daily_economy(&rules, &mut first_only, date).unwrap();
    let second_ledger = run_daily_economy(&rules, &mut second_only, date).unwrap();
    let first = &state.places[0].buildings[0];
    let second = &state.places[0].buildings[3];
    let first_made = first_ledger.produced[oats];
    let second_made = second_ledger.produced[oats];
    assert!(first_made > 0 && second_made > 0);
    assert_ne!(first_made, second_made);
    assert_eq!(ledger.produced[oats], first_made + second_made);
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.places[0].buildings[0].stock, first.stock);
    assert_eq!(loaded.places[0].buildings[3].stock, second.stock);
}

#[test]
fn economy_save_preserves_herds_and_recipe_output_carries_through_production() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut uninterrupted = shipped_production_fixture(&rules);
    uninterrupted.places[0].buildings[0]
        .recipe_state
        .output_milli
        .insert("cow_milk".into(), 456);
    prepare_test_people(&mut uninterrupted.places[0]);
    rehydrate_market_prices(&rules, &mut uninterrupted).unwrap();
    let bytes = uninterrupted.to_bytes().unwrap();
    let mut loaded = EconomyState::from_bytes(&bytes).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded.places[0].buildings[0].herds, [9, 6, 5, 0]);
    assert_eq!(
        loaded.places[0].buildings[0].recipe_state.output_milli["cow_milk"],
        456
    );
    let date = Date {
        year: 768,
        month: 1,
        day: 15,
        hour: 12,
    };
    let left = run_daily_economy(&rules, &mut uninterrupted, date).unwrap();
    let right = run_daily_economy(&rules, &mut loaded, date).unwrap();
    assert_eq!(right, left);
    assert_eq!(loaded, uninterrupted);
}

#[test]
fn economy_save_preserves_recipe_work_and_fleece() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let recipe_state = &mut state.places[0].buildings[0].recipe_state;
    recipe_state.pantry_milli.insert("oats".into(), 250);
    recipe_state.output_milli.insert("beef".into(), 500);
    recipe_state.fleece.insert("sheep".into(), 60_000);
    recipe_state.culture = Some("connachta".into());
    recipe_state.work_in_hand.insert(
        "butchering".into(),
        WorkInHand {
            species: "cattle".into(),
            work_milli: 1000,
            outputs_milli: BTreeMap::from([("beef".into(), 110_000)]),
            ..WorkInHand::default()
        },
    );
    let expected = recipe_state.clone();
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.places[0].buildings[0].recipe_state, expected);
}

#[test]
fn saved_fleece_must_fit_the_corresponding_herd() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let building = &mut state.places[0].buildings[0];
    building.recipe_state.fleece.insert("sheep".into(), 60_001);
    assert!(check_recipe_state(&rules, farm, building, "farm").is_err());
    building.recipe_state.fleece.insert("sheep".into(), 60_000);
    assert!(check_recipe_state(&rules, farm, building, "farm").is_ok());
    building.herds[2] = 0;
    assert!(check_recipe_state(&rules, farm, building, "farm").is_err());
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The round-trip test encodes one carries/accounts/herds state and compares its next month before and after load."
)]
fn canonical_economy_round_trip_is_byte_stable() {
    let state = EconomyState {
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
            market: good_market::Market(BTreeMap::from([(
                0,
                good_market::Entry {
                    price_milli: 120_000,
                    month_opening_milli: 120_000,
                    drift_carry: -321,
                    absent_days: 0,
                    present_today: false,
                },
            )])),
            month_opening_prices_milli: vec![120_000],
            supply_cache: supply::Cache::default(),
            supply_year: 768,
            now: ck_sim::GameTime::from_hours(24),
            id: "a".to_owned(),
            price_drift_carries: vec![-321],
            dh_months: vec![0; 12],
            dh_month_days: vec![31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
            dh_month_now: 0,
            dh_days_now: 0,
            waters: PlaceWaters::default(),
            last_market_orders: None,
            counters: CounterBuckets {
                current: MonthlyCounters {
                    produced: vec![4],
                    used_by_pops: vec![3],
                    lost: vec![2],
                    produced_value_milli: vec![u128::from(u64::MAX) + 9],
                    used_by_pops_value_milli: vec![u128::from(u64::MAX) + 10],
                    ..MonthlyCounters::default()
                },
                last: MonthlyCounters {
                    produced: vec![11],
                    used_by_pops: vec![7],
                    lost: vec![5],
                    produced_value_milli: vec![u128::from(u64::MAX) + 17],
                    used_by_pops_value_milli: vec![u128::from(u64::MAX) + 19],
                    ..MonthlyCounters::default()
                },
                closed: true,
            },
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
                culture: "irish".to_owned(),
                religion: "christianity".to_owned(),
                literacy_pm: 0,
                workers: 60,
                dependents: 40,
                employment: vec![Employment {
                    sex_jobs: BTreeMap::new(),
                    jobs: BTreeMap::new(),

                    workers: 10,
                    labour: BTreeMap::new(),
                }],
                stock: vec![3],
                consumption: PopConsumption {
                    open_feed: stored_feed::OpenFeed::default(),
                    meal_meat_alcohol_millionths: 0,
                    meal_salt_milli_g: 0,
                    status_pm: 0,
                    status: None,
                    security_pm: 0,
                    security: None,
                    market_orders: None,
                    sick_share_millionths: 0,
                    pantry_hunger_centi: Vec::new(),
                    necessities_centi: 123,
                    niceties_centi: 45,
                    food_niceties_centi: 23,
                    luxuries_centi: 67,
                    ticking_carries: vec![654_321],
                    necessities_pm: 450,
                    niceties_pm: 250,
                    luxuries_pm: 100,
                    satisfaction: -4,
                    drift_carries: [-100, 200, -300, 400],
                    birth_carry: 0,
                    worker_death_carry: 0,
                    dependent_death_carry: 0,
                    hearth_milli: 0,
                    comfort_milli: 0,
                    fuel_need_month: 0,
                    fuel_burned_month: 0,
                    fuel_death_carry: 0,
                    dependent_drift_carry: -321_654,
                    food_history: food_energy::FoodHistory::seeded(1200),
                    food_out_history: food_energy::FoodHistory::seeded(600),
                    pantry_kcal: vec![700],
                    stock_spoilage: spoilage::Ages::default(),
                    pantry_spoilage: spoilage::Ages::default(),
                    salt_pantry_milli: 975,
                    protein_pm: 120,
                    last_food_burn: 2200,
                    last_food_eaten: 2000,
                    night_soil_kcal: 999_999,
                    sustainability: Some(1_500_000),
                    food_part_pm: 900,
                    necessity_parts_pm: [900, 1000, 700, 500],
                    nicety_parts_pm: [200, 300],
                    nutrients: food_energy::NutrientStatus::default(),
                },
                counters: CounterBuckets {
                    current: MonthlyCounters {
                        births: 7,
                        deaths: 3,
                        losses: 2,
                        ..MonthlyCounters::default()
                    },
                    last: MonthlyCounters {
                        births: 5,
                        deaths: 4,
                        losses: 1,
                        ..MonthlyCounters::default()
                    },
                    closed: true,
                },
                short_on_rent: false,
                housed_last: false,
                genetics: PopGenetics::default(),
                pending_births: 0,
                pending_deaths: 0,
            }],
            buildings: vec![
                BuildingState {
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
                    herds: vec![9, 6, 5],
                    employment: vec![Employment {
                        sex_jobs: BTreeMap::new(),
                        jobs: BTreeMap::new(),

                        workers: 10,
                        labour: BTreeMap::new(),
                    }],
                    stock: vec![4],
                    storehouse_accounts: None,
                    production_carries: vec![vec![5_000_000_000]],
                    method_suitability: vec![vec![1000]],
                    herd_birth_carries: vec![999_999_999_999, 888, 777],
                    herd_death_carries: vec![11_999, 11_998, 11_997],
                    recipe_state: RecipeState::default(),
                    herd_product_carries: vec![999_999],
                    herd_grazing_sums: vec![1000; 3],
                    wage_offers: BTreeMap::new(),
                    wage_arrears: BTreeMap::new(),
                    wage_current: BTreeMap::new(),

                    fee_pending: vec![2],
                    last_made: Vec::new(),
                    current_made: Vec::new(),
                    fee_carries: Vec::new(),
                    wage_history: (1..=12).collect(),
                    paid_history: (101..=112).collect(),
                    paid_years: vec![768; WAGE_HISTORY_MONTHS],
                    labour_days: BTreeMap::new(),
                    earnings: workshop_earnings::WorkshopEarnings::default(),
                },
                BuildingState {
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
                    stock: vec![3],
                    storehouse_accounts: Some(StorehouseAccounts {
                        pops: vec![vec![1]],
                        communal: vec![2],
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
                    fee_carries: vec![vec![999], vec![998]],
                    wage_history: vec![42; 12],
                    paid_history: vec![7; WAGE_HISTORY_MONTHS],
                    paid_years: vec![769; WAGE_HISTORY_MONTHS],
                    labour_days: BTreeMap::new(),
                    earnings: workshop_earnings::WorkshopEarnings::default(),
                },
            ],
            prices_milli: vec![120_000],
            prepared_m2: 23_456,
            development_pm: 875,
            trade: PlaceTrade::default(),
            security: security::PlaceRecord::default(),
            dug_ground: Vec::new(),
            opening_food: Vec::new(),
            food_day: food_plan::FoodDay::default(),
            salted_meat_orders: 0,
        }],
        trade: TradeCounters::default(),
    };
    let bytes = state.to_bytes().unwrap();
    let mut with_cached_orders = state.clone();
    with_cached_orders.places[0].last_market_orders = Some(DailyMarketOrders {
        buy_units: vec![u128::from(u64::MAX) + 5],
        sell_units: vec![9],
        status_rows: Vec::new(),
        status_room: Vec::new(),
        status_unmet: Vec::new(),
    });
    assert_eq!(
        with_cached_orders.to_bytes().unwrap(),
        bytes,
        "derived daily orders do not change canonical economy bytes"
    );
    let mut decoded = EconomyState::from_bytes(&bytes).unwrap();
    rehydrate_market_prices(&tiny_rules(), &mut decoded).unwrap();
    assert_eq!(decoded, state);
    let decoded_with_orders =
        EconomyState::from_bytes(&with_cached_orders.to_bytes().unwrap()).unwrap();
    assert!(decoded_with_orders.places[0].last_market_orders.is_none());
    assert_eq!(
        decoded.places[0].buildings[0].wage_history,
        (1..=12).collect::<Vec<_>>()
    );
    assert_eq!(decoded.places[0].buildings[0].posted_wage(), 6);
    assert_eq!(decoded.to_bytes().unwrap(), bytes);
    let decoded_counters = &decoded.places[0].counters;
    assert!(decoded_counters.closed);
    assert_eq!(decoded_counters.last.produced, [11]);
    assert_eq!(decoded_counters.last.used_by_pops, [7]);
    assert_eq!(decoded_counters.last.lost, [5]);
    assert_eq!(
        decoded_counters.last.produced_value_milli,
        [u128::from(u64::MAX) + 17]
    );
    assert_eq!(
        decoded_counters.last.used_by_pops_value_milli,
        [u128::from(u64::MAX) + 19]
    );

    let mut before_rollover = state.clone();
    before_rollover.places[0].counters.closed = false;
    let before_bytes = before_rollover.to_bytes().unwrap();
    let before_loaded = EconomyState::from_bytes(&before_bytes).unwrap();
    assert!(!before_loaded.places[0].counters.closed);
    assert_eq!(
        before_loaded.places[0].counters,
        before_rollover.places[0].counters
    );

    let mut after_rollover = state.clone();
    let rollover_prices = after_rollover.places[0].prices_milli.clone();
    roll_counter_month(
        &mut after_rollover.places[0].counters,
        Some(&rollover_prices),
    )
    .unwrap();
    let after_bytes = after_rollover.to_bytes().unwrap();
    let after_loaded = EconomyState::from_bytes(&after_bytes).unwrap();
    assert!(after_loaded.places[0].counters.closed);
    assert_eq!(after_loaded.places[0].counters.last.produced, [4]);
    assert_eq!(
        after_loaded.places[0].counters.last.produced_value_milli,
        [480_000]
    );

    let mut rules = tiny_rules();
    rules.seasons.remove("food");
    rules.goods[0].id = "oats".to_owned();
    rules.goods[0].pop_limit_milli = 1_000_000;
    rules
        .diet_profiles
        .get_mut("peasant")
        .unwrap()
        .remove("food");
    rules
        .diet_profiles
        .get_mut("peasant")
        .unwrap()
        .insert("oats".to_owned(), 1000);
    rules.suitability.get_mut("pasture").unwrap().remove("food");
    rules
        .suitability
        .get_mut("pasture")
        .unwrap()
        .insert("oats".to_owned(), 1000);
    rules.buildings[0].methods[0].annual_output.remove("food");
    rules.buildings[0].methods[0]
        .annual_output
        .insert("oats".to_owned(), 1);
    rules.buildings[0].methods[0].score_share_pm.remove("food");
    rules.buildings[0].methods[0]
        .score_share_pm
        .insert("oats".to_owned(), 1000);
    rules.seasons.insert(
        "grain".to_owned(),
        [1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].into(),
    );
    rules.seasons.insert(
        "herd_births".to_owned(),
        [1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].into(),
    );
    let mut uninterrupted = state;
    let mut loaded = decoded;
    for current in [&mut uninterrupted, &mut loaded] {
        for building in &mut current.places[0].buildings {
            building.herds.clear();
            building.herd_birth_carries.clear();
            building.herd_death_carries.clear();
            building.herd_product_carries.clear();
            building.herd_grazing_sums.clear();
        }
    }
    let date = Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 12,
    };
    let uninterrupted_ledger = run_closing_payday(&rules, &mut uninterrupted, date).unwrap();
    let loaded_ledger = run_closing_payday(&rules, &mut loaded, date).unwrap();
    assert_eq!(loaded_ledger, uninterrupted_ledger);
    assert_eq!(loaded, uninterrupted);
}

#[test]
fn invalid_saved_food_is_rejected_before_play() {
    let rules = fixtures::rules();
    let mut state = fixtures::world(vec![fixtures::place(&rules, 1)]);
    assert!(validate_food_state(&rules, &state).is_ok());
    state.places[0].pops[0].consumption.protein_pm = 1001;
    assert!(validate_food_state(&rules, &state).is_err());
    state.places[0].pops[0].consumption.protein_pm = 0;
    let nonfood = fixtures::good(&rules, "herbs");
    state.places[0].pops[0].consumption.pantry_kcal = vec![0; rules.goods.len()];
    state.places[0].pops[0].consumption.pantry_kcal[nonfood] = 1;
    assert!(validate_food_state(&rules, &state).is_err());
}

#[test]
fn ck499_economy_schema_refuses_pre_condition_state_bytes() {
    let rules = fixtures::rules();
    let state = fixtures::world(vec![fixtures::place(&rules, 1)]);
    let bytes = state.to_bytes().unwrap();
    assert_eq!(
        EconomyState::from_bytes(&bytes)
            .unwrap()
            .to_bytes()
            .unwrap(),
        bytes
    );
    // The CK-680 layout has no value ahead in a contract's directions: its marker is refused.
    let mut previous = Vec::new();
    0x434b_3830_u32.encode(&mut previous).unwrap();
    previous.extend_from_slice(&bytes[size_of::<u32>()..]);
    assert!(matches!(
        EconomyState::from_bytes(&previous),
        Err(CanonicalError::BadTag {
            ty: "economy schema",
            ..
        })
    ));
    let old_shape = &bytes[size_of::<u32>()..];
    assert!(matches!(
        EconomyState::from_bytes(old_shape),
        Err(CanonicalError::BadTag {
            ty: "economy schema",
            ..
        })
    ));
}
