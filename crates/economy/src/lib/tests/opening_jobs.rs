//! Tests for opening jobs.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness compares the houses, their staff and storage together."
)]
fn nunnery_and_monastery_share_a_religious_pop_with_separate_sex_specific_jobs() {
    let rules = shipped_rules();
    let nunnery = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "nunnery")
        .unwrap();
    let monastery = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "monastery")
        .unwrap();
    assert!(nunnery.church);
    // CK-518 r27 §4.5 adds fish curing and meat salting to both houses, CK-809 the boiling of bones, CK-812 weaving and tanning,
    // CK-877 hand milling.
    assert_eq!(nunnery.methods.len(), 17);
    assert_eq!(nunnery.herds, monastery.herds);
    for method in &nunnery.methods[1..7] {
        assert_eq!(
            method,
            monastery
                .methods
                .iter()
                .find(|other| other.id == method.id)
                .unwrap()
        );
    }
    let farming = &nunnery.methods[0];
    assert_eq!(farming.id, "nunnery_farming");
    for (good, amount) in [
        ("oats", 777),
        ("barley", 129),
        ("peas_beans", 15),
        ("apples", 78),
        ("flax", 300),
    ] {
        assert_eq!(farming.annual_output[good], amount, "{good}");
    }
    for good in ["beef", "pork", "mutton", "dairy", "wool", "hides"] {
        assert!(!farming.annual_output.contains_key(good), "{good}");
    }
    // Identical herding records on the same terrain have identical room per species.
    let mut nunnery_room = swap_tests::building_state(&rules, "nunnery", 3, 0);
    let mut monastery_room = swap_tests::building_state(&rules, "monastery", 3, 0);
    for species in ["cattle", "sheep", "pigs"] {
        for (building, definition) in [
            (&mut nunnery_room, nunnery),
            (&mut monastery_room, monastery),
        ] {
            let index = definition
                .methods
                .iter()
                .position(|method| method.herding.as_deref() == Some(species))
                .unwrap();
            building.method_levels[index] = 1;
        }
    }
    sync_levels(&rules, &mut nunnery_room);
    sync_levels(&rules, &mut monastery_room);
    for building in [&mut nunnery_room, &mut monastery_room] {
        for record in &mut building.level_records {
            record.ground = Some("pasture".into());
        }
    }
    assert_eq!(
        herd_rooms(&rules, &nunnery_room).unwrap(),
        herd_rooms(&rules, &monastery_room).unwrap()
    );
    let mut place = fixtures::place(&rules, 3);
    for pop in &mut place.pops {
        pop.cells = population::Population::default();
    }
    place.pops[1].cells.men.adults = 6;
    place.pops[1].cells.women.adults = 6;
    place.pops[1].workers = 12;
    place.pops[2].cells.men.adults = 10;
    place.pops[2].workers = 10;
    let monastery_index = swap_tests::add_building(&rules, &mut place, "monastery", 1);
    let nunnery_index = swap_tests::add_building(&rules, &mut place, "nunnery", 1);
    place.buildings[monastery_index].method_levels[0] = 1;
    place.buildings[nunnery_index].method_levels[0] = 1;
    for (index, definition) in [(monastery_index, monastery), (nunnery_index, nunnery)] {
        let bees = definition
            .methods
            .iter()
            .position(|method| method.id == "beekeeping")
            .unwrap();
        place.buildings[index].method_levels[bees] = 1;
    }
    fill_starting_employment(&rules, &mut place.pops, &mut place.buildings);
    let monks = &place.buildings[monastery_index].employment[1].sex_jobs;
    assert_eq!(monks["prior"], SexCounts { men: 1, women: 0 });
    assert_eq!(monks["monks"], SexCounts { men: 1, women: 0 });
    let nuns = &place.buildings[nunnery_index].employment[1].sex_jobs;
    assert_eq!(nuns["abbess"], SexCounts { men: 0, women: 1 });
    assert_eq!(nuns["nuns"], SexCounts { men: 0, women: 3 });
    assert_eq!(
        resolve_owner_shares(&mut place, monastery_index).unwrap(),
        [0, 1000, 0]
    );
    assert_eq!(
        resolve_owner_shares(&mut place, nunnery_index).unwrap(),
        [0, 1000, 0]
    );
    let monastery = &place.buildings[monastery_index];
    let nunnery = &place.buildings[nunnery_index];
    assert_eq!(
        store_capacity_ml(&rules, monastery).unwrap() * standing_places(&rules, nunnery).unwrap(),
        store_capacity_ml(&rules, nunnery).unwrap() * standing_places(&rules, monastery).unwrap()
    );
}

#[test]
fn nunnery_opening_assigns_methods_with_the_normal_allocator() {
    let rules = shipped_rules();
    let nunnery = rules
        .buildings
        .iter()
        .find(|building| building.id == "nunnery")
        .unwrap();
    let mut land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 100), ("forest".into(), 100)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 100_000)]),
        ..LandCounts::default()
    };
    let allocation = assign_building_levels(
        &rules,
        nunnery,
        3,
        &mut land,
        &mut 0,
        &mut StartDemand::fixture(&rules, 1_825_000, 0),
        &FarmlandQuality::uniform(550),
    )
    .unwrap();
    assert!(allocation.used_units > 0);
    assert_eq!(
        allocation.level_records.len(),
        allocation.method_levels.iter().map(|&n| n as usize).sum()
    );
    assert!(allocation.used_units <= 15);
}

#[test]
fn shipped_building_recruitment_ranges_match_slice_contract() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let rules = Rules::load(root.join("game/economy.toml")).unwrap();
    let range = |id: &str| {
        rules
            .buildings
            .iter()
            .find(|building| building.id == id)
            .unwrap()
            .recruit_range_m
    };
    assert_eq!(range("farm"), Some(30_000));
    assert_eq!(range("monastery"), Some(100_000));
    assert_eq!(range("nunnery"), Some(100_000));
    assert_eq!(range("storehouse"), Some(0));
}

#[test]
fn matching_start_cohorts_keep_distinct_slots_and_named_people() {
    let mut rules = tiny_rules();
    if !rules.religions.iter().any(|r| r == "irish_paganism") {
        rules.religions.push("irish_paganism".into());
    }
    let mut data = tiny_start_data();
    let place = data.places.get_mut("fort").unwrap();
    place.religion = Some("irish_paganism".into());
    place.pagan_share_pm = Some(250);
    let location = StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    let (mut state, _) = starting_state(&rules, &data, &[location], 10).unwrap();
    let p = &state.places[0].pops;
    assert_eq!(p.len(), 2);
    assert_eq!(
        (
            p[0].workers + p[0].dependents,
            p[1].workers + p[1].dependents
        ),
        (15, 5)
    );
    assert_eq!(
        (&p[0].kind, &p[0].culture, &p[0].religion),
        (&p[1].kind, &p[1].culture, &p[1].religion)
    );
    // Named people are excluded by their actual cells, replacing the old
    // aggregate monthly mortality floor for the second slot.
    let pop = &mut state.places[0].pops[1];
    pop.cells = population::Population::opening(pop.workers, pop.dependents, false);
    let named = pop.cells.clone();
    let anonymous = state.places[0]
        .trade
        .anonymous_at_home(1, &named, &named)
        .unwrap();
    assert_eq!((anonymous.workers(), anonymous.dependents()), (0, 0));
    let decoded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(decoded.places[0].pops[1], state.places[0].pops[1]);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The literal startup state keeps typed employment and seeded wage history together."
)]
fn starting_state_fills_jobs_without_monthly_limits() {
    let rules = tiny_rules();
    let data = tiny_start_data();
    let location = StartLocation {
        id: "fort".to_owned(),
        kind: "ringfort".to_owned(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".to_owned(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".to_owned(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    let (state, report) = starting_state(&rules, &data, &[location], 10).unwrap();
    assert!(report.is_empty());
    assert_eq!(
        state.places,
        vec![PlaceState {
            month_food_reference: Some(contracts::FoodReference {
                price_milli: 100_000,
                kcal: 2_400,
            }),
            market: good_market::Market(BTreeMap::from([(
                0,
                good_market::Entry {
                    price_milli: 100_000,
                    month_opening_milli: 100_000,
                    drift_carry: 0,
                    absent_days: 0,
                    present_today: true,
                }
            )])),
            month_opening_prices_milli: vec![100_000],
            supply_cache: supply::Cache::default(),
            supply_year: 1,
            // 1 October of the year 1.
            now: ck_sim::GameTime::from_hours(6552),
            id: "fort".to_owned(),
            price_drift_carries: vec![0],
            dh_months: vec![0; 12],
            dh_month_days: vec![31, 30, 31, 31, 28, 31, 30, 31, 30, 31, 31, 30],
            dh_month_now: 0,
            dh_days_now: 0,
            waters: PlaceWaters::default(),
            last_market_orders: None,
            counters: CounterBuckets::for_place(rules.goods.len()),
            pops: vec![PopState {
                delivery_plan: births::DeliveryPlan::default(),
                leave_carry: 0,
                ageing: population::Ageing::default(),
                employment_allocations: Default::default(),
                condition_states: None,
                cell_weights: weight::CellWeights::default(),
                cold_state: cold::ColdState {
                    cover_pm: 1000,
                    ..cold::ColdState::default()
                },
                clothing_state: clothing::ClothingState::default(),
                disease_state: disease::DiseaseStates::default(),
                death_plans: deaths::DeathPlans::default(),
                demography: deaths::DemographyCounters::default(),
                cells: population::Population::opening(12, 8, false),
                id: ck_sim::pop_id(1),
                kind: "peasant".to_owned(),
                culture: "connachta".to_owned(),
                religion: "christianity".to_owned(),
                literacy_pm: 0,
                workers: 12,
                dependents: 8,
                employment: vec![
                    Employment {
                        sex_jobs: BTreeMap::from([(
                            "peasant_labour".into(),
                            SexCounts { women: 5, men: 5 }
                        )]),
                        jobs: BTreeMap::from([("peasant_labour".into(), 10)]),

                        workers: 10,
                        labour: BTreeMap::new(),
                    },
                    Employment {
                        sex_jobs: BTreeMap::from([(
                            "keepers".into(),
                            SexCounts { women: 1, men: 1 }
                        )]),
                        jobs: BTreeMap::from([("keepers".into(), 2)]),

                        workers: 2,
                        labour: BTreeMap::new(),
                    }
                ],
                stock: vec![0],
                consumption: PopConsumption {
                    security_pm: security::DEFAULT_PM,
                    security: Some(security::Snapshot::from_modifiers(600, Vec::new())),
                    // The farm made its food in September, the month in progress on the morning of 1 October (CK-786).
                    food_history: {
                        let mut year = food_energy::YearFood {
                            so_far: 2400,
                            ..Default::default()
                        };
                        year.other[8] = 2400;
                        food_energy::FoodHistory::of_year(&year, 9).unwrap()
                    },
                    pantry_kcal: vec![0],
                    food_part_pm: 1000,
                    pantry_hunger_centi: Vec::new(),
                    ticking_carries: vec![0],
                    necessities_pm: 1000,
                    ..PopConsumption::default()
                },
                counters: CounterBuckets::default(),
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
                    hire_carries: BTreeMap::from([(
                        "peasant_labour".into(),
                        population::HireCarry::from_permille(437).unwrap()
                    )]),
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
                        sex_jobs: BTreeMap::from([(
                            "peasant_labour".into(),
                            SexCounts { women: 5, men: 5 }
                        )]),
                        jobs: BTreeMap::from([("peasant_labour".into(), 10)]),

                        workers: 10,
                        labour: BTreeMap::new(),
                    }],
                    stock: vec![0],
                    storehouse_accounts: None,
                    production_carries: vec![vec![0]],
                    method_suitability: vec![vec![1000]],
                    herd_birth_carries: Vec::new(),
                    herd_death_carries: Vec::new(),
                    recipe_state: RecipeState {
                        culture: Some("connachta".into()),
                        ..RecipeState::default()
                    },
                    herd_product_carries: Vec::new(),
                    herd_grazing_sums: Vec::new(),
                    wage_offers: BTreeMap::from([("peasant_labour".into(), 0)]),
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
                },
                BuildingState {
                    form: BuildingForm::WattleClay,
                    condition: building_condition::StructuralCondition::default(),
                    monthly_make: BTreeMap::new(),
                    workers_part: WorkersPart::default(),
                    digging: Digging::default(),
                    storage: None,
                    hire_carries: BTreeMap::from([(
                        "keepers".into(),
                        population::HireCarry::from_permille(500).unwrap()
                    )]),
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
                    employment: vec![Employment {
                        sex_jobs: BTreeMap::from([(
                            "keepers".into(),
                            SexCounts { women: 1, men: 1 }
                        )]),
                        jobs: BTreeMap::from([("keepers".into(), 2)]),

                        workers: 2,
                        labour: BTreeMap::new(),
                    }],
                    stock: vec![0],
                    storehouse_accounts: Some(StorehouseAccounts {
                        pops: vec![vec![0]],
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
                    fee_carries: vec![vec![0], vec![0]],
                    wage_history: vec![0; 12],
                    paid_history: vec![0; WAGE_HISTORY_MONTHS],
                    paid_years: vec![0; WAGE_HISTORY_MONTHS],
                    labour_days: BTreeMap::new(),
                    earnings: workshop_earnings::WorkshopEarnings::default(),
                },
            ],
            prices_milli: vec![100_000],
            prepared_m2: 22_200,
            development_pm: 1000,
            trade: PlaceTrade::default(),
            dug_ground: Vec::new(),
            opening_food: Vec::new(),
            food_day: food_plan::FoodDay::default(),
            salted_meat_orders: 0,
            security: security::PlaceRecord {
                violence: security::ViolenceRecord::for_month(1, 10),
                snapshot_people: Some(20),
            },
        }]
    );
}

#[test]
fn starting_state_refuses_invalid_months_before_building_any_state() {
    let rules = tiny_rules();
    let data = tiny_start_data();
    for month in [0, 13] {
        let error = starting_state(&rules, &data, &[], month).unwrap_err();
        assert_eq!(error.entry, "start_month");
        assert_eq!(error.problem, "must be in 1..=12");
    }
}

#[test]
fn job_sex_rules_validate_both_caps_and_target() {
    let mut rules = tiny_rules();
    let job = &mut rules.buildings[0].methods[0].jobs[0];
    job.sex_target = Some(SexShares {
        women: 200,
        men: 700,
    });
    assert!(rules.validate("test").is_err());
    let job = &mut rules.buildings[0].methods[0].jobs[0];
    job.sex_target = Some(SexShares {
        women: 200,
        men: 800,
    });
    job.sex_max = Some(SexShares {
        women: 1001,
        men: 1000,
    });
    assert!(rules.validate("test").is_err());
}

#[test]
fn employment_sex_counts_round_trip() {
    let item = Employment {
        jobs: BTreeMap::from([("field_hands".to_owned(), 3)]),
        workers: 3,
        sex_jobs: BTreeMap::from([("field_hands".to_owned(), SexCounts { women: 1, men: 2 })]),
        labour: BTreeMap::new(),
    };
    let mut bytes = Vec::new();
    encode_employment(std::slice::from_ref(&item), &mut bytes).unwrap();
    let mut input = Reader::new(&bytes);
    assert_eq!(decode_employment(&mut input).unwrap(), vec![item]);
}

#[test]
fn employment_changes_keep_job_and_sex_totals_together() {
    let mut entry = Employment::default();
    assert!(entry.add_sex_job("field_hands", population::Sex::Man, 2));
    assert!(entry.add_sex_job("field_hands", population::Sex::Woman, 1));
    assert_eq!(entry.jobs["field_hands"], 3);
    assert_eq!(
        entry.sex_jobs["field_hands"],
        SexCounts { women: 1, men: 2 }
    );
    assert!(!entry.remove_sex_job("field_hands", population::Sex::Woman, 2));
    assert_eq!(entry.workers, 3);
    assert!(entry.remove_sex_job("field_hands", population::Sex::Man, 2));
    assert_eq!(entry.workers, 1);
    assert_eq!(entry.jobs["field_hands"], 1);
    assert!(entry.sex_totals_valid());
    entry.sex_jobs.get_mut("field_hands").unwrap().men = 2;
    assert!(!entry.sex_totals_valid());
}

#[test]
fn shipped_sex_rules_cover_each_targeted_job() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let rules = Rules::load(path).unwrap();
    let expected = [
        ("milkers", (1000, 0), None),
        ("field_hands", (0, 1000), Some((100, 1000))),
        ("fishers", (100, 900), Some((100, 1000))),
        ("herder", (0, 1000), Some((500, 1000))),
        ("butcher", (0, 1000), Some((100, 1000))),
        ("monks", (0, 1000), Some((0, 1000))),
        ("prior", (0, 1000), Some((0, 1000))),
    ];
    for (id, target, max) in expected {
        let jobs: Vec<_> = rules
            .buildings
            .iter()
            .flat_map(|b| b.methods.iter())
            .flat_map(|m| m.jobs.iter())
            .filter(|j| j.id == id)
            .collect();
        assert!(!jobs.is_empty(), "missing {id}");
        for job in jobs {
            assert_eq!(
                job.sex_target.as_ref().map(|s| (s.women, s.men)),
                Some(target),
                "{id}"
            );
            assert_eq!(job.sex_max.as_ref().map(|s| (s.women, s.men)), max, "{id}");
        }
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "This regression verifies typed hiring order across every configured position pool in one shared scenario."
)]
fn monastery_start_fills_manager_and_ordinary_jobs_from_their_eligible_pops() {
    let mut rules = tiny_rules();
    rules.pop_types.extend([
        PopType {
            opening_credit_pm: Some([0, 1000]),
            id: "clergy".to_owned(),
            dependent_pm: 100,
            min_wage_pm: 0,
            births_pm_year: 0,
            worker_deaths_pm_year: 20,
            dependent_deaths_pm_year: 60,
            necessities_expectation_pm: 1000,
            niceties_expectation_pm: 0,
            luxuries_expectation_pm: 0,
            fuel_need_milli_day: 0,
            fuel_heat_micro_per_degree_day: 0,
            fuel_comfort_niceties_pm: 0,
            security_retinue_pm: 0,
        },
        PopType {
            opening_credit_pm: Some([0, 1000]),
            id: "labourer".to_owned(),
            dependent_pm: 400,
            min_wage_pm: 0,
            births_pm_year: 67,
            worker_deaths_pm_year: 20,
            dependent_deaths_pm_year: 60,
            necessities_expectation_pm: 1000,
            niceties_expectation_pm: 0,
            luxuries_expectation_pm: 0,
            fuel_need_milli_day: 0,
            fuel_heat_micro_per_degree_day: 0,
            fuel_comfort_niceties_pm: 0,
            security_retinue_pm: 0,
        },
    ]);
    add_empty_comfort_profile(&mut rules, "clergy");
    add_empty_comfort_profile(&mut rules, "labourer");
    rules
        .starting_needs_pm
        .insert("clergy".to_owned(), [1000, 0, 0]);
    rules
        .starting_needs_pm
        .insert("labourer".to_owned(), [1000, 0, 0]);
    for kind in ["clergy", "labourer"] {
        rules
            .diet_profiles
            .insert(kind.to_owned(), BTreeMap::from([("food".to_owned(), 1000)]));
    }
    rules.buildings.insert(
        1,
        BuildingType {
            spoil_pm: SpoilageModifiers::default(),
            build_methods: Vec::new(),
            look: LookCadence::Quarterly,
            jobs: Vec::new(),
            id: "monastery".to_owned(),
            church: false,
            herds: BTreeMap::new(),

            land_per_level: 2,

            penalty_pm: 500,

            labour_share_pm: 400,
            recruit_range_m: Some(100_000),
            market_capacity_ml_per_unit: 0,
            market_capacity_g_per_unit: 0,
            digs: false,
            methods: vec![rules.buildings[0].methods[0].clone()],
        },
    );
    rules.buildings[1].methods[0].jobs = vec![
        ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "prior".into(),
            places: 1,
            pop_types: vec!["clergy".into()],
            wage_weight_pm: 1500,
            manager: true,
        },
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
    ];
    rules
        .footprint_m2_per_unit
        .insert("monastery".to_owned(), 800);
    rules
        .housing_milli_per_unit
        .insert("monastery".to_owned(), 2800);
    rules
        .housing_class
        .insert("monastery".to_owned(), "basic".to_owned());
    let mut data = tiny_start_data();
    let defaults = data
        .defaults
        .get_mut("ringfort")
        .unwrap()
        .get_mut("1")
        .unwrap();
    defaults.clergy = 30;
    defaults.labourers = 25;
    defaults.monastery_levels = 3;
    defaults.farm_levels = 0;
    defaults.storehouse_levels = 1;
    let (state, _) = starting_state(
        &rules,
        &data,
        &[StartLocation {
            id: "fort".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts {
                land_cells: BTreeMap::from([("pasture".to_owned(), 6)]),
                fertility_pm: BTreeMap::from([("pasture".to_owned(), 6000)]),
                fertile_cells: 6,
                fertile_cells_by_terrain: BTreeMap::new(),
                sea: 0,
                ..Default::default()
            },
        }],
        10,
    )
    .unwrap();
    let monastery = &state.places[0].buildings[0];
    assert_eq!(monastery.levels, 3);
    assert_eq!(
        monastery.employment[1]
            .jobs
            .get("monks")
            .copied()
            .unwrap_or(0),
        15
    );
    assert_eq!(monastery.employment[1].jobs.get("prior"), Some(&3));
    assert_eq!(monastery.employment[1].workers, 18);
    assert_eq!(monastery.employment[2].workers, 15);
    let storehouse = &state.places[0].buildings[1];
    assert_eq!(storehouse.kind, "storehouse");
    assert_eq!(
        storehouse.employment[0].workers, 0,
        "non-owner peasants do not staff it"
    );
    assert_eq!(
        storehouse.employment[1].workers, 2,
        "clergy owners staff it"
    );
    assert_eq!(
        storehouse.employment[2].workers, 0,
        "non-owner labourers do not staff it"
    );
    // A targeted job fills men first, then may take only its capped share of women.
    let field = &mut rules.buildings[1].methods[0].jobs[2];
    field.sex_target = Some(SexShares {
        women: 0,
        men: 1000,
    });
    field.sex_max = Some(SexShares {
        women: 100,
        men: 1000,
    });
    let mut place = state.places[0].clone();
    fill_starting_employment(&rules, &mut place.pops, &mut place.buildings);
    let job = &place.buildings[0].employment[2];
    assert_eq!(job.sex_jobs["field_hands"], SexCounts { women: 1, men: 8 });
    assert_eq!(job.jobs["field_hands"], 9);
    let vacancies = starting_vacancies(&rules, &place.buildings).unwrap();
    assert!(
        vacancies
            .iter()
            .any(|line| line == "building 0 (monastery) job field_hands: 6 vacancies")
    );
    // Targeted jobs get their first pass before an earlier untargeted job.
    rules.buildings[1].methods[0].jobs[2].sex_max = None;
    rules.buildings[1].methods[0].jobs.insert(
        2,
        ProductionJob {
            activity: 2,
            id: "brewer".into(),
            places: 5,
            pop_types: vec!["labourer".into()],
            wage_weight_pm: 1000,
            manager: false,
            sex_target: None,
            sex_max: None,
        },
    );
    fill_starting_employment(&rules, &mut place.pops, &mut place.buildings);
    let jobs = &place.buildings[0].employment[2].sex_jobs;
    assert_eq!(jobs["field_hands"], SexCounts { women: 0, men: 8 });
    assert_eq!(jobs["brewer"], SexCounts { women: 7, men: 0 });
    assert_eq!(
        select_provisional_release(&rules, &place, 2, population::Sex::Woman).unwrap(),
        Some((0, "brewer".to_owned(), population::Sex::Woman))
    );
    let named = population::Population {
        men: population::Stages {
            adults: 8,
            ..population::Stages::default()
        },
        ..population::Population::default()
    };
    reconcile_named_staff(&rules, &mut place, 2, &named).unwrap();
    let jobs = &place.buildings[0].employment[2].sex_jobs;
    assert!(!jobs.contains_key("field_hands"));
    assert_eq!(jobs["brewer"], SexCounts { women: 7, men: 0 });
    let mut entry = Employment::default();
    assert!(entry.add_sex_job("field_hands", population::Sex::Man, 2));
    assert!(entry.add_sex_job("brewer", population::Sex::Man, 2));
    place.buildings[0].employment[2] = entry.clone();
    place.pops[2].employment[0] = entry;
    place.buildings[0]
        .wage_offers
        .insert("field_hands".into(), 100);
    place.buildings[0].wage_offers.insert("brewer".into(), 200);
    let named = population::Population {
        men: population::Stages {
            adults: 6,
            ..population::Stages::default()
        },
        ..population::Population::default()
    };
    reconcile_named_staff(&rules, &mut place, 2, &named).unwrap();
    let jobs = &place.buildings[0].employment[2].sex_jobs;
    assert!(!jobs.contains_key("field_hands"));
    assert_eq!(jobs["brewer"].men, 2);
    // A provisional named move uses its sex and the cheapest job; if that sex has no job it falls back.
    let release = select_provisional_release(&rules, &place, 2, population::Sex::Woman)
        .unwrap()
        .unwrap();
    assert_eq!(release, (0, "brewer".to_owned(), population::Sex::Man));
    place.pops[2].workers = 2;
    let mut economy = EconomyState {
        places: vec![place],
        ..EconomyState::default()
    };
    economy.begin_provisional_opening();
    let before = economy.clone();
    let person = population::PersonCell {
        sex: population::Sex::Woman,
        stage: population::Stage::Adult,
        childhood_mark: false,
    };
    let undo = economy
        .move_character_head_provisional(("fort", 2), ("fort", 0), false, person, &rules)
        .unwrap();
    assert_eq!(
        economy.places[0].buildings[0].employment[2].sex_jobs["brewer"].men,
        1
    );
    economy.restore_character_move(&undo);
    assert_eq!(economy, before);
    let undo = economy
        .remove_character_head_named("fort", 2, person, "age")
        .unwrap();
    let pop = &economy.places[0].pops[2];
    assert_eq!(pop.demography.current.deaths["age"].women, 1);
    assert_eq!(pop.counters.current.deaths, 1);
    assert_eq!(pop.pending_deaths, 0);
    assert_eq!(
        economy.places[0].buildings[0].employment[2].sex_jobs["brewer"].men,
        2
    );
    economy.restore_character_head(&undo);
    assert_eq!(economy, before);
    let undo = economy
        .remove_character_head_named("fort", 2, person, "childbirth")
        .unwrap();
    assert_eq!(economy.places[0].pops[2].demography.current.mothers_lost, 1);
    assert_eq!(
        economy.places[0].pops[2].demography.current.deaths["childbirth"].women,
        1
    );
    economy.restore_character_head(&undo);
    assert_eq!(economy, before);
    let mut ageing = economy.clone();
    let elder = population::PersonCell {
        stage: population::Stage::Elder,
        ..person
    };
    ageing.age_character_head("fort", 2, person, elder).unwrap();
    assert_eq!(
        ageing.places[0].pops[2].workers + 1,
        before.places[0].pops[2].workers
    );
    assert_eq!(
        ageing.places[0].pops[2].dependents,
        before.places[0].pops[2].dependents + 1
    );
    assert_eq!(
        ageing.places[0].buildings[0].employment,
        before.places[0].buildings[0].employment
    );
    let crossed = ageing.clone();
    let wrong_sex = population::PersonCell {
        sex: population::Sex::Man,
        ..elder
    };
    assert!(
        ageing
            .age_character_head("fort", 2, person, wrong_sex)
            .is_err()
    );
    assert_eq!(ageing, crossed);
    let infant = population::PersonCell {
        stage: population::Stage::Infant,
        ..person
    };
    ageing
        .add_character_births_named("fort", 2, &[infant])
        .unwrap();
    assert_eq!(ageing.places[0].pops[2].demography.current.births.women, 1);
    assert_eq!(
        ageing.places[0].pops[2].cells.women.infants,
        crossed.places[0].pops[2].cells.women.infants + 1
    );
    assert_eq!(
        ageing.places[0].pops[2].pending_births,
        crossed.places[0].pops[2].pending_births
    );
    ageing.places[0].pops[2].demography.current.stillbirths.men = u64::MAX;
    let overflow = ageing.clone();
    assert!(
        ageing
            .add_character_delivery_named("fort", 2, &[infant], &[population::Sex::Man])
            .is_err()
    );
    assert_eq!(ageing, overflow);
    ageing.places[0].pops[2].demography.current.stillbirths.men = 0;
    ageing
        .add_character_delivery_named("fort", 2, &[infant], &[population::Sex::Man])
        .unwrap();
    assert_eq!(ageing.places[0].pops[2].demography.current.births.women, 2);
    assert_eq!(
        ageing.places[0].pops[2].demography.current.stillbirths.men,
        1
    );
    economy.places[0].pops[2].workers = 3;
    economy.places[0].pops[2].cells = population::Population {
        women: population::Stages {
            adults: 1,
            ..population::Stages::default()
        },
        men: population::Stages {
            adults: 2,
            ..population::Stages::default()
        },
    };
    let before = economy.clone();
    let undo = economy
        .move_character_head_named(("fort", 2), ("fort", 0), person)
        .unwrap();
    assert_eq!(economy.places[0].pops[2].cells.women.adults, 0);
    assert_eq!(
        economy.places[0].buildings[0].employment[2].sex_jobs["brewer"].men,
        2
    );
    economy.restore_character_move(&undo);
    assert_eq!(economy, before);
}
