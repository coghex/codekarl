//! Shared economy rule, population, accounting and stock fixtures.

use crate::{
    BuildingCost, BuildingForm, BuildingState, BuildingType, CounterBuckets, Digging, EconomyState,
    Employment, EventRules, ExpeditionRules, Genetics, Good, HerdOpening, LevelRecord,
    LevelRecords, LifeCycle, LocalTools, LookCadence, MATURE_PAYDAYS, Method,
    OpeningPeasantReservations, Peoples, Personality, PlaceState, PlaceTrade, PlaceWaters,
    PopConsumption, PopGenetics, PopState, PopType, ProductionJob, RecipeState, Rules,
    ScenarioEconomy, SexCounts, SpoilageModifiers, StartDefaults, StartOverride,
    StorehouseAccounts, SupperState, TradeCounters, WAGE_HISTORY_MONTHS, Waters, WorkersPart,
    births, body, building_condition, cold, conditions, contracts, deaths, default_security_points,
    default_status_points, disease, disease_data, food_energy, food_plan, give, good_categories,
    good_market, ore_claims, peoples, population, security, stored_feed, upkeep, weight,
    workshop_earnings,
};
use std::collections::BTreeMap;
use std::path::Path;

pub fn fixture_culture(id: &str) -> peoples::Culture {
    peoples::Culture {
        id: id.to_owned(),
        subgroup: "fixture".into(),
        superculture: "fixture".into(),
        milked_species: None,
        eaten_species: None,
        language: "fixture".into(),
        dialect: None,
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "The compact test rule fixture keeps the complete valid schema visible for every economy vector."
)]
pub fn tiny_rules() -> Rules {
    Rules {
        building_class_values: BTreeMap::new(),
        building_costs: ["farm", "storehouse", "monastery", "nunnery", "demesne"]
            .into_iter()
            .map(|kind| {
                (
                    kind.into(),
                    ["wattle_clay", "timber", "drystone", "masonry"]
                        .into_iter()
                        .map(|form| {
                            (
                                form.into(),
                                BuildingCost {
                                    work_days: 1,
                                    ..BuildingCost::default()
                                },
                            )
                        })
                        .collect(),
                )
            })
            .collect(),
        supply_rules_identity: crate::rules_data::RulesIdentity::default(),
        contract_kinds: Vec::new(),
        tide: None,
        crossings: None,
        goods_foundation: crate::state_records::culture::Parameters::default(),
        culture_goods: BTreeMap::new(),
        goods_class: BTreeMap::new(),
        meal_output: None,
        status_profile: BTreeMap::new(),
        status_wanted: BTreeMap::new(),
        status_pts: default_status_points(),
        security_wanted: BTreeMap::new(),
        security_retinue: BTreeMap::new(),
        security_pts: default_security_points(),
        categories: vec![good_categories::Category {
            id: "grain".into(),
            parent: None,
        }],
        causes: deaths::Causes::default(),
        diseases: disease_data::Diseases::default(),
        butcher_units_per_month: 12,
        herd_start_share: [2, 3],
        herd_standard_pm: 700,
        animal_feed: stored_feed::AnimalFeed::default(),
        grazing_pm: vec![1000; 12],
        herd_opening: HerdOpening::default(),
        herd_species: Vec::new(),
        goods: vec![Good {
            unmilled_kcal: 0,
            spoil_ppm: 0,
            category: "grain".to_owned(),
            learn_pm: 50,
            kcal: 2400,
            protein_g: 0,
            vitamin_c_mg: 0,
            vitamin_a_ug: 0,
            iron_mg: 0,
            iodine_ug: 0,
            vitamin_d_ug: 0,
            calcium_mg: 0,

            id: "food".to_owned(),
            tags: Vec::new(),
            supplies: BTreeMap::new(),
            unit: "unit".to_owned(),
            weight_g: 1,
            volume_ml: 1,
            stacked_outside: false,
            stack_spoil_ppm: None,
            clothing_person_days: 0,
            #[cfg(any(test, feature = "legacy-hunger"))]
            hunger_centi: 100,
            necessities_centi: 0,
            niceties_centi: 0,
            luxuries_centi: 0,
            base_price: 100,
            pop_limit_milli: 1000,
        }],
        pop_types: vec![PopType {
            opening_credit_pm: Some([0, 1000]),
            id: "peasant".to_owned(),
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
        }],
        starting_needs_pm: BTreeMap::from([("peasant".to_owned(), [1000, 0, 0])]),
        peoples: Peoples {
            cultures: vec![fixture_culture("connachta")],
            ..Peoples::default()
        },
        genetics: Genetics::default(),
        personality: Personality::default(),
        events: EventRules::default(),
        lifecycle: LifeCycle::default(),
        religions: vec!["christianity".to_owned()],
        terrain_order: vec!["pasture".to_owned(), "bog".to_owned()],
        footprint_m2: BTreeMap::from([("storehouse".to_owned(), 200)]),
        footprint_m2_per_unit: BTreeMap::from([("farm".to_owned(), 400)]),
        housing_per_level: BTreeMap::from([("storehouse".to_owned(), 3)]),
        housing_milli_per_unit: BTreeMap::from([("farm".to_owned(), 3400)]),
        housing_class: BTreeMap::from([
            ("farm".to_owned(), "basic".to_owned()),
            ("storehouse".to_owned(), "basic".to_owned()),
        ]),
        housing_classes: vec!["makeshift".to_owned(), "basic".to_owned()],
        shelter_pm: BTreeMap::from([("pasture".to_owned(), 50), ("bog".to_owned(), 10)]),
        fuel_deaths_pm_year: 0,
        birth_rules: births::BirthRules::default(),
        steady_deaths: deaths::SteadyRules::default(),
        food_energy: food_energy::FoodEnergyRules::default(),
        weight: weight::WeightRules::default(),
        body: body::BodyRules::default(),
        cold: cold::ColdRules::default(),
        hire_pm: 100,
        quit_margin_pm: 200,
        leave_pm: 50,
        buildable_base_m2: 20_000,
        buildable_per_cell_m2: BTreeMap::from([
            ("pasture".to_owned(), 300),
            ("bog".to_owned(), 150),
        ]),
        starting_development_pm: 1000,
        fertility_reference_pm: 550,
        buildings: vec![
            BuildingType {
                spoil_pm: SpoilageModifiers::default(),
                build_methods: Vec::new(),
                look: LookCadence::Quarterly,
                jobs: Vec::new(),
                id: "farm".to_owned(),
                church: false,
                herds: BTreeMap::new(),

                land_per_level: 2,

                penalty_pm: 500,

                labour_share_pm: 400,
                recruit_range_m: Some(30_000),
                market_capacity_ml_per_unit: 0,
                market_capacity_g_per_unit: 0,
                digs: false,
                methods: vec![Method {
                    grows: false,
                    jobs: vec![ProductionJob {
                        activity: 2,
                        sex_max: None,
                        sex_target: None,
                        id: "peasant_labour".into(),
                        places: 10,
                        pop_types: vec!["peasant".into()],
                        wage_weight_pm: 1000,
                        manager: false,
                    }],
                    made_by: BTreeMap::new(),
                    producer: None,
                    herding: None,
                    herding_terrain: Vec::new(),
                    herding_land_size: None,
                    recipes: Vec::new(),
                    input_quality_pm: BTreeMap::new(),
                    gear_annual_milli: BTreeMap::new(),
                    dug_by_the_day: None,
                    fuel_after_homes: false,
                    worker_tools_milli: 100,
                    made_to_order: None,
                    containers_per_output: BTreeMap::new(),
                    id: "mixed".to_owned(),
                    size_units: 5,
                    resource: "usable_land".to_owned(),
                    cells_per_level: None,
                    annual_output: BTreeMap::from([("food".to_owned(), 1)]),
                    suitability: "crops".to_owned(),
                    score_share_pm: BTreeMap::from([("food".to_owned(), 1000)]),
                    serves: "food".to_owned(),
                    byproducts: BTreeMap::new(),
                    weight_byproducts: Vec::new(),
                    apart: None,
                }],
            },
            BuildingType {
                spoil_pm: SpoilageModifiers::default(),
                build_methods: Vec::new(),
                look: LookCadence::Quarterly,
                jobs: vec![ProductionJob {
                    activity: 2,
                    sex_max: None,
                    sex_target: None,
                    id: "keepers".into(),
                    places: 2,
                    pop_types: Vec::new(),
                    wage_weight_pm: 1000,
                    manager: false,
                }],
                id: "storehouse".to_owned(),
                church: false,
                herds: BTreeMap::new(),

                land_per_level: 0,

                penalty_pm: 0,

                labour_share_pm: 400,
                recruit_range_m: Some(0),
                market_capacity_ml_per_unit: 0,
                market_capacity_g_per_unit: 0,
                digs: false,
                methods: Vec::new(),
            },
        ],
        seasons: BTreeMap::from(
            ["grain", "food"]
                .map(|key| (key.to_owned(), vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0])),
        ),
        curves: BTreeMap::from([
            ("births_food".to_owned(), vec![[0, 1000], [2000, 1000]]),
            ("births_crowding".to_owned(), vec![[0, 1000], [2000, 1000]]),
            (
                "births_satisfaction".to_owned(),
                vec![[-100, 1000], [100, 1000]],
            ),
            ("births_literacy".to_owned(), vec![[0, 1000], [1000, 1000]]),
        ]),
        ticking_rates_million: BTreeMap::new(),
        diet_profiles: BTreeMap::from([(
            "peasant".to_owned(),
            BTreeMap::from([("food".to_owned(), 1000)]),
        )]),
        comfort_profiles: BTreeMap::from([(
            "peasant".to_owned(),
            BTreeMap::from([
                ("niceties".to_owned(), BTreeMap::new()),
                ("luxuries".to_owned(), BTreeMap::new()),
            ]),
        )]),
        suitability: BTreeMap::from([(
            "pasture".to_owned(),
            BTreeMap::from([("crops".to_owned(), 1000), ("food".to_owned(), 1000)]),
        )]),
        grazing: BTreeMap::from([("pasture".to_owned(), BTreeMap::new())]),
        method_switch_margin_pm: 200,
        digging_limit_pm: 0,
        outside_ground: ore_claims::free_ground::OutsideGround::default(),
        dug_goods: Vec::new(),
        food_near_pm: 125,
        comfort_near_pm: 125,
        fuel_near_pm: 125,
        clothing_near_pm: 83,
        fuel_heat_base_tenths: 0,
        comfort_heat_pm: 0,
        opening_food_before_clothing_pm: 1250,
        price_k_pm: 500,
        swap_loss_limit_pm: 100,
        job_giveup_hours: 720,
        held_animal_hours: 720,
        vehicles: Vec::new(),
        expedition: ExpeditionRules::default(),
    }
}

pub fn add_empty_comfort_profile(rules: &mut Rules, pop_kind: &str) {
    rules.comfort_profiles.insert(
        pop_kind.to_owned(),
        BTreeMap::from([
            ("niceties".to_owned(), BTreeMap::new()),
            ("luxuries".to_owned(), BTreeMap::new()),
        ]),
    );
}

pub fn install_fixture_herds(rules: &mut Rules) {
    let shipped = shipped_rules();
    for category in &shipped.categories {
        if !rules.categories.iter().any(|item| item.id == category.id) {
            rules.categories.push(category.clone());
        }
    }
    for id in [
        "cattle",
        "pigs",
        "sheep",
        "beef",
        "pork",
        "mutton",
        "cow_milk",
        "wool",
        "hides",
        "tallow",
        "soap",
        "bone",
        "sheepskins",
    ] {
        if !rules.goods.iter().any(|good| good.id == id) {
            rules.goods.push(
                shipped
                    .goods
                    .iter()
                    .find(|good| good.id == id)
                    .unwrap()
                    .clone(),
            );
        }
    }
    rules.herd_species = shipped.herd_species.into_iter().take(3).collect();
    for species in &mut rules.herd_species {
        species.manure_bundles_year = None;
    }
    rules.buildings[0].herds = shipped
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap()
        .herds
        .clone();
    for terrain in &rules.terrain_order {
        rules.grazing.entry(terrain.clone()).or_default().extend([
            ("cattle".into(), 1000),
            ("pigs".into(), 1000),
            ("sheep".into(), 1000),
        ]);
    }
    rules
        .seasons
        .entry("cow_milk".into())
        .or_insert_with(|| vec![0, 0, 0, 0, 0, 1000, 0, 0, 0, 0, 0, 0]);
}

pub fn stock_daily_fixture_upkeep(rules: &mut Rules, state: &mut EconomyState) {
    let tools = good_at(rules, "beeswax");
    rules.goods[tools].tags.push("tools".into());
    rules.goods[tools].supplies.insert("tools".into(), 1000);
    for place in &mut state.places {
        place.prices_milli[tools] = 0;
        for building in &mut place.buildings {
            if building.storehouse_accounts.is_none() {
                building.stock[tools] = 100;
            }
        }
    }
}

pub fn add_fixture_maintenance_goods(rules: &mut Rules) {
    for (id, class) in [
        ("fixture_iron_tool", "tools"),
        ("fixture_stone", "stone"),
        ("fixture_wood", "wood"),
    ] {
        let mut good = rules.goods[0].clone();
        good.id = id.into();
        good.tags = vec![class.into()];
        good.kcal = 0;
        #[cfg(any(test, feature = "legacy-hunger"))]
        {
            good.hunger_centi = 0;
        }
        good.necessities_centi = 0;
        good.niceties_centi = 0;
        good.luxuries_centi = 0;
        good.base_price = 1;
        good.pop_limit_milli = 0;
        rules.goods.push(good);
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "This daily fixture wires two pops, owner herds, a storehouse account and rules-indexed stocks together."
)]
pub fn daily_accounting_fixture() -> (Rules, EconomyState) {
    let mut rules = tiny_rules();
    for (id, hunger, necessities, niceties, luxuries, cap) in [
        ("beef", 60, 60, 30, 0, 1_000),
        ("pork", 70, 70, 35, 0, 1_000),
        ("mutton", 60, 60, 10, 0, 1_000),
        ("hides", 0, 0, 0, 0, 1_000),
        ("herbs", 0, 10, 20, 30, 1_000),
        ("beeswax", 0, 0, 20, 0, 1_000),
    ] {
        // Only the tests of this crate have the field that it fills.
        #[cfg(not(test))]
        let _ = hunger;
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

            id: id.to_owned(),
            tags: Vec::new(),
            supplies: BTreeMap::new(),
            unit: "unit".to_owned(),
            weight_g: 1,
            volume_ml: 1,
            stacked_outside: false,
            stack_spoil_ppm: None,
            clothing_person_days: 0,
            #[cfg(any(test, feature = "legacy-hunger"))]
            hunger_centi: hunger,
            necessities_centi: necessities,
            niceties_centi: niceties,
            luxuries_centi: luxuries,
            base_price: 1,
            pop_limit_milli: cap,
        });
    }
    // CK-499 requires distinct maintenance classes even in these tiny,
    // hand-built accounting rules. Their zero pop caps keep the accounting
    // fixture's existing stocks and trade behavior unchanged.
    add_fixture_maintenance_goods(&mut rules);
    rules.ticking_rates_million.insert(
        "herbs".to_owned(),
        BTreeMap::from([("peasant".to_owned(), 1_000_000)]),
    );
    rules.ticking_rates_million.insert(
        "beeswax".to_owned(),
        BTreeMap::from([("peasant".to_owned(), 1_000_000)]),
    );
    install_fixture_herds(&mut rules);
    let goods = rules.goods.len();
    let make_pop = |necessities_pm| PopState {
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
        kind: "peasant".to_owned(),
        culture: "connachta".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers: 1,
        dependents: 0,
        employment: vec![Employment::default(); 2],
        stock: vec![0; goods],
        consumption: PopConsumption {
            #[cfg(any(test, feature = "legacy-hunger"))]
            pantry_hunger_centi: vec![0; goods],
            ticking_carries: vec![0; goods],
            necessities_pm,
            ..PopConsumption::default()
        },
        counters: CounterBuckets::default(),
        short_on_rent: false,
        housed_last: false,
        genetics: PopGenetics::default(),
        pending_births: 0,
        pending_deaths: 0,
    };
    let mut drawer = make_pop(1000);
    let mut starver = make_pop(200);
    let food_index = rules
        .goods
        .iter()
        .position(|good| good.id == "food")
        .unwrap();
    let herb_index = rules
        .goods
        .iter()
        .position(|good| good.id == "herbs")
        .unwrap();
    starver.stock[herb_index] = 1;
    let mut storehouse_stock = vec![0; goods];
    storehouse_stock[food_index] = 1;
    let mut drawer_account = vec![0; goods];
    drawer_account[food_index] = 1;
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
        stock: storehouse_stock,
        storehouse_accounts: Some(StorehouseAccounts {
            pops: vec![drawer_account, vec![0; goods]],
            communal: vec![0; goods],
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

        fee_pending: vec![0; goods],
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: vec![vec![0; 2]; 3],
        wage_history: vec![0; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        labour_days: BTreeMap::new(),
        earnings: workshop_earnings::WorkshopEarnings::default(),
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
            boat_wear: crate::state_records::work::BoatWear::default(),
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
        herds: vec![0, 1, 0],
        employment: vec![
            Employment::default(),
            Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
                workers: 1,
                labour: BTreeMap::new(),
            },
        ],
        stock: vec![0; goods],
        storehouse_accounts: None,
        production_carries: vec![vec![0; goods]],
        method_suitability: vec![vec![1000; goods]],
        herd_birth_carries: vec![0; 3],
        herd_death_carries: vec![0; 3],
        recipe_state: RecipeState::default(),
        herd_product_carries: vec![0; 2],
        herd_grazing_sums: vec![1000; 3],
        wage_offers: BTreeMap::new(),
        wage_arrears: BTreeMap::new(),
        wage_current: BTreeMap::new(),

        fee_pending: vec![0; 2],
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![0; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        labour_days: BTreeMap::new(),
        earnings: workshop_earnings::WorkshopEarnings::default(),
    };
    drawer.employment = vec![Employment::default(); 2];
    starver.employment = vec![Employment::default(), farm.employment[1].clone()];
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
            market: good_market::Market::default(),
            month_opening_prices_milli: Vec::new(),
            supply_cache: crate::state_records::supply::Cache::default(),
            supply_year: 768,
            now: ck_sim::GameTime::from_hours(24),
            id: "daily_fixture".to_owned(),
            pops: vec![drawer, starver],
            buildings: vec![storehouse, farm],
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
            counters: CounterBuckets::for_place(rules.goods.len()),
            trade: PlaceTrade::default(),
            security: security::PlaceRecord::default(),
            dug_ground: Vec::new(),
            opening_food: Vec::new(),
            food_day: food_plan::FoodDay::default(),
            salted_meat_orders: 0,
        }],
        trade: TradeCounters::default(),
    };
    (rules, state)
}

// These fixtures predate sex-specific employment. Give their
// existing jobs explicit people, without adding demographic events.
pub fn prepare_test_people(place: &mut PlaceState) {
    for pop in &mut place.pops {
        pop.cells = population::Population::default();
        pop.cells.men.adults = pop.workers;
        pop.cells.men.elders = pop.dependents;
        let mut memberships = std::array::from_fn(|_| {
            population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap()
        });
        for (cell, count) in [(4, pop.workers), (8, pop.dependents)] {
            memberships[cell] =
                population::Memberships::new(count, vec![vec![count, 0, 0, 0]]).unwrap();
            pop.disease_state.plague[cell] = disease::PlagueCell::new(count, 0, 0, 0);
        }
        pop.condition_states =
            Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
        let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
        cells[4] = disease::DiseaseCell::new(pop.workers, 0, 0);
        cells[8] = disease::DiseaseCell::new(pop.dependents, 0, 0);
        pop.disease_state.diseases.insert(
            "smallpox".into(),
            disease::DiseaseTrack {
                introduction_ppm: 0,
                cells,
            },
        );
    }
    for (building_index, building) in place.buildings.iter_mut().enumerate() {
        for (pop_index, employment) in building.employment.iter_mut().enumerate() {
            let ids = employment.jobs.keys().cloned().collect::<Vec<_>>();
            let counts = employment.jobs.values().copied().collect::<Vec<_>>();
            let awards = give(employment.workers, &counts).unwrap();
            employment.jobs.clear();
            employment.sex_jobs.clear();
            for (id, count) in ids.into_iter().zip(awards) {
                if count != 0 {
                    employment.jobs.insert(id.clone(), count);
                    employment.sex_jobs.insert(
                        id,
                        SexCounts {
                            men: count,
                            women: 0,
                        },
                    );
                }
            }
            place.pops[pop_index].employment[building_index] = employment.clone();
        }
    }
}

/// Give a payday fixture the worked days that daily attendance now saves.
pub fn seed_test_worked_days(place: &mut PlaceState, days: u64) {
    place.trade.worked_days_millionths.clear();
    for (building_index, building) in place.buildings.iter().enumerate() {
        for (pop_index, employment) in building.employment.iter().enumerate() {
            for (job, count) in &employment.jobs {
                if *count > 0 {
                    place.trade.worked_days_millionths.insert(
                        (
                            u32::try_from(building_index).unwrap(),
                            u32::try_from(pop_index).unwrap(),
                            job.clone(),
                        ),
                        count
                            .checked_mul(days)
                            .and_then(|value| value.checked_mul(1_000_000))
                            .unwrap(),
                    );
                }
            }
        }
    }
}

pub fn tiny_start_data() -> ScenarioEconomy {
    let ordinary_place = || StartOverride {
        culture: Some("connachta".to_owned()),
        religion: Some("christianity".to_owned()),
        clergy_religion: Some("christianity".to_owned()),
        ..StartOverride::default()
    };
    ScenarioEconomy {
        building_forms: BTreeMap::new(),
        stone_built: Vec::new(),
        horses_always: Vec::new(),
        defaults: BTreeMap::from([(
            "ringfort".to_owned(),
            BTreeMap::from([(
                "1".to_owned(),
                StartDefaults {
                    peasants: 20,
                    clergy: 0,
                    labourers: 0,
                    farm_levels: 1,
                    monastery_levels: 0,
                    storehouse_levels: 1,
                    wright_levels: 0,
                },
            )]),
        )]),
        places: ["fort", "island", "coast", "inland", "built", "farm"]
            .into_iter()
            .map(|id| (id.to_owned(), ordinary_place()))
            .collect(),
        nobles: BTreeMap::new(),
        opening_contracts: Vec::new(),
    }
}

pub fn reserve_test_pop(people: u64) -> PopState {
    PopState {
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
        kind: "peasant".to_owned(),
        culture: "connachta".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers: people,
        dependents: 0,
        employment: Vec::new(),
        stock: vec![0],
        consumption: PopConsumption::default(),
        counters: CounterBuckets::default(),
        short_on_rent: false,
        housed_last: false,
        genetics: PopGenetics::default(),
        pending_births: 0,
        pending_deaths: 0,
    }
}

pub fn reserve_test_building(workers: u64, food_stock: u64) -> BuildingState {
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
        level_records: LevelRecords::default(),
        herds: Vec::new(),
        employment: vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: if workers == 0 {
                BTreeMap::new()
            } else {
                BTreeMap::from([("peasant_labour".into(), workers)])
            },
            workers,
            labour: BTreeMap::new(),
        }],
        stock: vec![food_stock],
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
    }
}

pub fn reserve_test_place(pop: PopState, buildings: Vec<BuildingState>) -> PlaceState {
    PlaceState {
        month_food_reference: None,
        market: good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: crate::state_records::supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "owner_reserve".to_owned(),
        pops: vec![pop],
        buildings,
        prices_milli: vec![0],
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
    }
}

pub fn shipped_rules() -> Rules {
    Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
        .unwrap()
}

pub fn good_at(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|good| good.id == id).unwrap()
}

pub fn direct_diet_fixture() -> Rules {
    let mut rules = shipped_rules();
    // These inland tests exercise the still-supported direct-good diet contract.
    for profile in rules.diet_profiles.values_mut() {
        for (class, good) in [
            ("dairy", "cow_milk"),
            ("fish", "white_fish"),
            ("meat", "beef"),
        ] {
            if let Some(share) = profile.remove(class) {
                profile.insert(good.into(), share);
            }
        }
    }
    rules
}

pub fn inland_pop(rules: &Rules, kind: &str, people: u64, held: &[(&str, u64)]) -> PopState {
    let goods = rules.goods.len();
    let mut stock = vec![0; goods];
    for (id, units) in held {
        stock[good_at(rules, id)] = *units;
    }
    let mut cells = population::Population::default();
    cells.men.adults = people;
    PopState {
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
        cells,
        id: 0,
        kind: kind.to_owned(),
        culture: "connachta".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers: people,
        dependents: 0,
        employment: Vec::new(),
        stock,
        consumption: PopConsumption {
            #[cfg(any(test, feature = "legacy-hunger"))]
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
    }
}

/// A one-place state for the character accounting tests: one peasant pop of `workers` and `dependents`.
pub fn accounting_state(workers: u64, dependents: u64) -> EconomyState {
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![reserve_test_place(reserve_test_pop(workers), Vec::new())],
        trade: TradeCounters::default(),
    };
    state.places[0].pops[0].dependents = dependents;
    state.places[0].prices_milli = vec![1000];
    state
}

pub fn provisional_accounting_state(workers: u64, dependents: u64) -> EconomyState {
    let mut state = accounting_state(workers, dependents);
    state.begin_provisional_opening();
    state
}

/// A place with `workers` workers of one pop and the given job counts per building.
pub fn employed_place(workers: u64, jobs: &[u64]) -> EconomyState {
    let buildings = jobs
        .iter()
        .map(|paid| {
            let mut building = reserve_test_building(0, 0);
            building.employment[0].workers = *paid;
            building.employment[0].jobs.clear();
            if *paid > 0 {
                building.employment[0]
                    .jobs
                    .insert("peasant_labour".into(), *paid);
            }
            building
        })
        .collect::<Vec<_>>();
    let mut pop = reserve_test_pop(workers);
    pop.employment = buildings.iter().map(|b| b.employment[0].clone()).collect();
    EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: true,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![reserve_test_place(pop, buildings)],
        trade: TradeCounters::default(),
    }
}

pub fn jobs(state: &EconomyState) -> Vec<u64> {
    state.places[0]
        .buildings
        .iter()
        .map(|b| b.employment[0].workers)
        .collect()
}

pub fn accounting_rules(births_pm_year: u16, worker_deaths_pm_year: u16) -> Rules {
    let mut rules = tiny_rules();
    rules.pop_types[0].births_pm_year = births_pm_year;
    rules.pop_types[0].worker_deaths_pm_year = worker_deaths_pm_year;
    rules.pop_types[0].dependent_deaths_pm_year = 0;
    rules
}
