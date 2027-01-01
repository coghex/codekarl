//! Tests for emergency butchering.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Both ordinary breeding-floor protection and the starvation exception share one literal herd fixture."
)]
fn emergency_butchering_respects_and_can_waive_the_breeding_floor() {
    let mut rules = tiny_rules();
    for (id, hunger) in [("beef", 10), ("pork", 10), ("mutton", 10), ("hides", 0)] {
        rules.goods.push(Good {
            unmilled_kcal: 0,
            spoil_ppm: 0,
            category: "grain".to_owned(),
            learn_pm: 50,
            kcal: if hunger > 0 { 2400 } else { 0 },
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
            hunger_centi: hunger,
            necessities_centi: 0,
            niceties_centi: 0,
            luxuries_centi: 0,
            base_price: 1,
            pop_limit_milli: 100_000,
        });
    }
    install_fixture_herds(&mut rules);
    let mut pig_keeping = rules.buildings[0].methods[0].clone();
    pig_keeping.id = "pig_keeping".into();
    pig_keeping.size_units = 1;
    pig_keeping.herding = Some("pigs".into());
    pig_keeping.producer = Some("peasant_labour".into());
    pig_keeping.herding_terrain = vec!["pasture".into()];
    pig_keeping.herding_land_size = Some(2);
    pig_keeping.annual_output.clear();
    pig_keeping.score_share_pm.clear();
    rules.buildings[0].methods.push(pig_keeping);
    let make = |necessities_pm| {
        let goods = rules.goods.len();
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
            cells: {
                let mut cells = population::Population::default();
                cells.men.adults = 1;
                cells
            },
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

                workers: 1,
                labour: BTreeMap::new(),
            }],
            stock: vec![0; goods],
            consumption: PopConsumption {
                pantry_hunger_centi: vec![0; goods],
                ticking_carries: vec![0; goods],
                necessities_pm,
                food_part_pm: necessities_pm,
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
            units: 1,
            method_levels: vec![0, 1],
            level_records: vec![LevelRecord {
                ore_claim: None,
                ore_factor_pm: 1000,
                weight_pm: 1000,
                boat: None,
                boat_wear: boat_wear::BoatWear::default(),
                paused: false,
                number: 0,
                method: 1,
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
            herds: vec![0, 2, 0],
            employment: vec![Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::new(),

                workers: 1,
                labour: BTreeMap::new(),
            }],
            stock: vec![0; goods],
            storehouse_accounts: None,
            production_carries: vec![vec![0]],
            method_suitability: vec![vec![1000]],
            herd_birth_carries: vec![0; 3],
            herd_death_carries: vec![0; 3],
            recipe_state: RecipeState::default(),
            herd_product_carries: vec![0; goods],
            herd_grazing_sums: vec![1000; 3],
            wage_offers: BTreeMap::new(),
            wage_arrears: BTreeMap::new(),
            wage_current: BTreeMap::new(),

            fee_pending: vec![0; goods],
            last_made: Vec::new(),
            current_made: Vec::new(),
            fee_carries: Vec::new(),
            wage_history: vec![0; 12],
            paid_history: vec![0; WAGE_HISTORY_MONTHS],
            paid_years: vec![0; WAGE_HISTORY_MONTHS],
            labour_days: BTreeMap::new(),
            earnings: workshop_earnings::WorkshopEarnings::default(),
        };
        PlaceState {
            month_food_reference: None,
            market: good_market::Market::default(),
            month_opening_prices_milli: Vec::new(),
            supply_cache: supply::Cache::default(),
            supply_year: 768,
            now: ck_sim::GameTime::from_hours(24),
            id: "test".to_owned(),
            pops: vec![pop],
            buildings: vec![building],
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
            counters: CounterBuckets::default(),
            trade: PlaceTrade::default(),
            security: security::PlaceRecord::default(),
            dug_ground: Vec::new(),
            opening_food: Vec::new(),
            food_day: food_plan::FoodDay::default(),
            salted_meat_orders: 0,
        }
    };
    let protected = make(400);
    let mut protected_state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![protected],
        trade: TradeCounters::default(),
    };
    run_daily_consumption(
        &rules,
        &mut protected_state,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let protected = protected_state.places.remove(0);
    assert_eq!(
        protected.buildings[0].herds[1], 2,
        "the breeding floor is two pigs per pig-keeping level"
    );

    let mut starving = make(200);
    starving.pops[0].consumption.necessities_pm = 600;
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![starving.clone()],
        trade: TradeCounters::default(),
    };
    run_daily_consumption(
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
    starving = state.places.remove(0);
    assert_eq!(
        starving.buildings[0].herds[1], 1,
        "food below 300‰ waives the floor even when other needs are met"
    );
}

#[test]
fn butchering_surplus_reaches_a_later_owner_before_its_meal() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let pork = rules.goods.iter().position(|g| g.id == "pork").unwrap();
    rules.goods[pork].volume_ml = 720_000;
    rules.goods[pork].kcal = 50;
    rules.goods[pork].necessities_centi = 0;
    let herbs = rules.goods.iter().position(|g| g.id == "herbs").unwrap();
    rules
        .herd_species
        .iter_mut()
        .find(|s| s.animal == "pigs")
        .unwrap()
        .yields
        .push(HerdYield {
            good: "herbs".to_owned(),
            units: 1,
        });
    let place = &mut state.places[0];
    place.buildings.remove(0);
    let mut staff = place.pops[0].clone();
    staff.workers = 1_000;
    staff.stock.fill(0);
    staff.employment = vec![Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::new(),

        workers: 1_000,
        labour: BTreeMap::new(),
    }];
    for pop in &mut place.pops {
        pop.stock.fill(0);
        pop.consumption.necessities_pm = 200;
        pop.employment = vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::new(),

            workers: 0,
            labour: BTreeMap::new(),
        }];
    }
    place.pops.push(staff);
    for pop in &mut place.pops {
        pop.employment[0] = Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
            workers: 1,
            labour: BTreeMap::new(),
        };
    }
    let farm = &mut place.buildings[0];
    farm.herds = vec![0, 2, 0];
    farm.employment = place
        .pops
        .iter()
        .map(|pop| pop.employment[0].clone())
        .collect();
    prepare_test_people(place);
    let (_, ledger) = run_daily_consumption_with_ledger(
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
    assert_eq!(ledger.herd_slaughter, [0, 2, 0]);
    // CK-518 r27 §4.6 yields 117 units of fresh pork per pig.
    assert_eq!(ledger.butchered[pork], 234);
    assert_eq!(ledger.butchered[herbs], 2);
    assert_eq!(ledger.lost[herbs], 0);
    assert_eq!(state.places[0].buildings[0].herds[1], 0);
    assert!(
        ledger.opened[pork] >= 2,
        "both owners ate pork from emergency slaughter"
    );
}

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
fn ck895_hunger_is_looked_at_again_after_the_last_resort() {
    // A home with one cow and no ready food. Half a day of raw grain saves the cow, and a little less than that does not.
    let evening = |bushels: u64, opened: u64| {
        let case = food_plan::reader_tests::case(1, 9, 1);
        let (rules, mut place) = (case.rules, case.place);
        let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
        swap_tests::own(&mut place, farm, 0, 1);
        place.buildings[farm].herds = vec![0; rules.herd_species.len()];
        place.buildings[farm].herds[0] = 1;
        let home = &mut place.pops[0];
        home.stock[case.oats] = bushels;
        home.consumption.pantry_kcal = vec![0; rules.goods.len()];
        home.consumption.pantry_kcal[case.oats] = opened;
        let mut state = fixtures::world(vec![place]);
        let day = state.places[0].now.date().unwrap();
        run_daily_consumption(&rules, &mut state, day).unwrap();
        let place = &state.places[0];
        let eaten = place.pops[0].consumption.last_food_eaten;
        (place.buildings[farm].herds[0], eaten, case.burn)
    };
    let (cows, eaten, burn) = evening(1, 0);
    assert_eq!((cows, eaten), (1, burn / 2));
    // The cow dies for the one kcal that the grain leaves open, and its meat fills the plate that the home asks for.
    let (cows, eaten, _) = evening(0, burn / 2 - 1);
    assert_eq!((cows, eaten), (0, burn / 2));
    let (cows, eaten, _) = evening(0, 0);
    assert!(cows == 0 && eaten > 0, "{cows} {eaten}");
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
