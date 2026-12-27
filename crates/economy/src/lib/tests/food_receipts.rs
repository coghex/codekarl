//! Tests for food receipts.

use super::*;

#[test]
fn ck458_rules_require_a_food_with_kcal() {
    let mut rules = tiny_rules();
    for good in &mut rules.goods {
        good.kcal = 0;
    }
    let error = rules.validate("fixture").unwrap_err();
    assert_eq!(error.entry, "goods.food_reference");
}

#[test]
fn ck458_draws_kcal_from_account_before_owner_stock() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let food = rules.goods.iter().position(|g| g.id == "food").unwrap();
    rules.goods[food].kcal = 1000;
    rules.goods[food].pop_limit_milli = 100_000;
    let place = &mut state.places[0];
    place.buildings[1].stock[food] = 3;
    let owners = vec![vec![1000, 0], vec![1000, 0]];
    let mut allowances = vec![vec![0; rules.goods.len()]; 2];
    assert!(food_energy::draw_kcal(&rules, place, 0, &owners, &mut allowances, 3000).is_some());
    assert_eq!(place.pops[0].stock[food], 3);
    assert_eq!(place.buildings[0].stock[food], 0);
    assert_eq!(place.buildings[1].stock[food], 1);
}

#[test]
fn ck458_meal_opens_partial_units_and_never_eats_expected_food() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let food = rules.goods.iter().position(|g| g.id == "food").unwrap();
    rules.goods[food].kcal = 1000;
    let pop = &mut state.places[0].pops[0];
    pop.stock[food] = 1;
    let eaten = food_energy::eat_kcal(&rules, pop, 600).unwrap();
    assert_eq!(eaten[food], 600);
    assert_eq!(pop.stock[food], 0);
    assert_eq!(pop.consumption.pantry_kcal[food], 400);
    let eaten = food_energy::eat_kcal(&rules, pop, 1000).unwrap();
    assert_eq!(eaten[food], 400);
    assert_eq!(pop.consumption.pantry_kcal[food], 0);
    let eaten = food_energy::eat_kcal(&rules, pop, 500).unwrap();
    assert_eq!(eaten[food], 0);
}

#[test]
fn ck458_payday_records_owner_food_and_stock_wages_in_the_receivers_ring() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let good = rules.goods.iter().position(|g| g.id == "food").unwrap();
    rules.goods[good].kcal = 1000;
    rules.goods[good].pop_limit_milli = 1_000_000;
    let place = &mut state.places[0];
    let n = rules.goods.len();
    let mut ledger = PlaceProductionLedger::new("daily_fixture", n, place.buildings.len());
    let mut output = vec![0; n];
    output[good] = 100;
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let overflow = pay_committed_wages(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings[1],
        definition,
        1,
        &output,
        &[],
        30,
        &[0, 1000],
    )
    .unwrap();
    for (building, good, contributions) in overflow {
        settle_overflow_credited(
            &rules,
            &mut place.pops,
            &mut place.buildings,
            building,
            good,
            &contributions,
            &mut place.counters,
            &mut ledger,
            true,
        )
        .unwrap();
    }
    assert_eq!(
        place.pops[1].consumption.food_history.expected_kcal(),
        100_000
    );
    for _ in 0..11 {
        place.pops[1].consumption.food_history.advance_month();
    }
    let expected = i128::try_from(place.pops[1].consumption.food_history.expected_kcal()).unwrap();
    assert_eq!(
        food_energy::food_target(&rules.food_energy, 200, expected),
        Some(12_000)
    );
    let mut current_output = vec![0; n];
    let mut claims = vec![10_000, 0];
    let mut deferred = Vec::new();
    settle_claim_class(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings[1],
        &mut current_output,
        &mut claims,
        true,
        1,
        &mut deferred,
    )
    .unwrap();
    assert_eq!(
        place.pops[0].consumption.food_history.expected_kcal(),
        10_000
    );
}

#[test]
fn ck519_creditors_take_make_first_and_owners_only_make() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let food = rules.goods.iter().position(|g| g.id == "food").unwrap();
    rules.goods[food].kcal = 1;
    let place = &mut state.places[0];
    place.prices_milli.fill(0);
    place.prices_milli[food] = 1;
    place.buildings[1].stock.fill(0);
    place.buildings[1].stock[food] = 70;
    place.buildings[1]
        .monthly_make
        .insert(u32::try_from(food).unwrap(), 30);
    let mut output = vec![0; rules.goods.len()];
    let mut deferred = Vec::new();
    let mut claims = vec![35, 0];
    settle_claim_class(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings[1],
        &mut output,
        &mut claims,
        true,
        1,
        &mut deferred,
    )
    .unwrap();
    assert_eq!(place.buildings[1].stock[food], 35);
    assert!(place.buildings[1].monthly_make.is_empty());
    let mut owners = vec![0, 10];
    settle_claim_class(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings[1],
        &mut output,
        &mut owners,
        false,
        1,
        &mut deferred,
    )
    .unwrap();
    assert_eq!(owners[1], 10);
    assert_eq!(place.buildings[1].stock[food], 35);

    place.buildings[1].stock[food] = 70;
    place.buildings[1]
        .monthly_make
        .insert(u32::try_from(food).unwrap(), 30);
    let mut claims = vec![20, 0];
    settle_claim_class(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings[1],
        &mut output,
        &mut claims,
        true,
        1,
        &mut deferred,
    )
    .unwrap();
    let mut owners = vec![0, 10];
    let owner_food_before = place.pops[1].consumption.food_history.expected_kcal();
    settle_claim_class(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings[1],
        &mut output,
        &mut owners,
        false,
        1,
        &mut deferred,
    )
    .unwrap();
    assert_eq!(owners[1], 0);
    assert_eq!(
        place.pops[1].consumption.food_history.expected_kcal(),
        owner_food_before
    );
    assert_eq!(place.buildings[1].stock[food], 40);
    assert!(place.buildings[1].monthly_make.is_empty());
}

#[test]
fn ck519_owner_make_in_own_storehouse_account_is_not_a_food_receipt() {
    let rules = fixtures::rules();
    let oats = fixtures::good(&rules, "oats");
    let mut place = fixtures::place(&rules, 2);
    place.pops[0].workers = 100;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    place.pops[0].stock[oats] =
        pop_store_accepts(&rules, 100, &place.pops[0].stock, oats, u64::MAX).unwrap();
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
    swap_tests::own(&mut place, farm, 0, 1);
    let house = swap_tests::storehouse(&rules, &mut place);
    place.buildings[farm].stock[oats] = 5;
    place.buildings[farm]
        .monthly_make
        .insert(u32::try_from(oats).unwrap(), 5);
    let mut prices = vec![0; rules.goods.len()];
    prices[oats] = 1;
    let mut output = vec![0; rules.goods.len()];
    let mut lots = food_credit::output_lots(&rules, None, &output, None).unwrap();
    let mut pending = Vec::new();
    let mut claims = vec![5, 0];
    settle_claim_class_with_locks(
        &rules,
        &prices,
        &mut place.pops,
        &mut place.buildings[farm],
        &mut output,
        &mut claims,
        false,
        farm,
        &mut pending,
        &contracts::PlaceEstateLocks::default(),
        &[1000, 0],
        &mut lots,
    )
    .unwrap();
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    for (building, good, contributions) in pending {
        settle_overflow_credited(
            &rules,
            &mut place.pops,
            &mut place.buildings,
            building,
            good,
            &contributions,
            &mut place.counters,
            &mut ledger,
            true,
        )
        .unwrap();
    }
    assert_eq!(
        place.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0][oats],
        5
    );
    assert_eq!(place.pops[0].consumption.food_history.expected_kcal(), 0);
    assert_eq!(
        place.pops[0].consumption.food_out_history.expected_kcal(),
        0
    );
}

#[test]
fn ck458_held_kcal_counts_storehouse_claim_once_and_owner_share() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let food = rules.goods.iter().position(|g| g.id == "food").unwrap();
    rules.goods[food].kcal = 1000;
    let place = &mut state.places[0];
    place.pops[0].stock[food] = 2;
    place.pops[0].consumption.pantry_kcal = vec![0; rules.goods.len()];
    place.pops[0].consumption.pantry_kcal[food] = 500;
    place.buildings[1].stock[food] = 5;
    let owners = vec![vec![1000, 0], vec![600, 400]];
    assert_eq!(
        food_energy::held_kcal(&rules, place, 0, &owners),
        Some(6500)
    );
}

#[test]
fn building_food_reserve_covers_whole_owner_pops_and_apportions_them_by_positions() {
    let rules = tiny_rules();

    let mut whole_pop = reserve_test_pop(10);
    whole_pop.dependents = 7;
    let whole_pop_orders = daily_market_orders(
        &rules,
        &reserve_test_place(whole_pop, vec![reserve_test_building(1, 1200)]),
    )
    .unwrap();
    assert_eq!(
        whole_pop_orders.sell_units[0], 180,
        "17 people reserve 1020 food units for 60 days"
    );

    let apportioned_orders = daily_market_orders(
        &rules,
        &reserve_test_place(
            reserve_test_pop(20),
            vec![
                reserve_test_building(1, 500),
                reserve_test_building(3, 1100),
            ],
        ),
    )
    .unwrap();
    assert_eq!(
        apportioned_orders.sell_units[0], 500,
        "the sole pop owns each farm wholly, so its people split equally between them"
    );

    let non_divisible_and_unowned = daily_market_orders(
        &rules,
        &reserve_test_place(
            reserve_test_pop(3),
            vec![
                reserve_test_building(1, 100),
                reserve_test_building(1, 70),
                reserve_test_building(0, 30),
            ],
        ),
    )
    .unwrap();
    assert_eq!(
        non_divisible_and_unowned.sell_units[0], 10,
        "the two owned farms reserve 2 and 1 people; the abandoned farm offers nothing"
    );
}

#[test]
fn owner_reserve_vector_matches_the_per_good_food_contract() {
    let shipped = fixtures::shipped();
    let mut direct = shipped.clone();
    for profile in direct.diet_profiles.values_mut() {
        for (class, good) in [("fish", "white_fish"), ("dairy", "cow_milk")] {
            if let Some(share) = profile.remove(class) {
                profile.insert(good.into(), share);
            }
        }
    }
    for rules in [&shipped, &direct] {
        for kind in rules.diet_profiles.keys() {
            for people in [1, 17, 1000] {
                let targets = owner_food_targets(rules, kind, people).unwrap();
                for (good, &target) in targets.iter().enumerate() {
                    assert_eq!(
                        target,
                        food_target_units(rules, kind, people, good, 60).unwrap(),
                        "{kind}, {people}, {}",
                        rules.goods[good].id
                    );
                }
            }
        }
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "This fixture checks the three required food drawing sources in their exact priority order."
)]
fn drawing_uses_the_pop_account_before_owner_stock_and_communal_account() {
    let mut rules = tiny_rules();
    rules.goods[0].pop_limit_milli = 100_000;
    let goods = rules.goods.len();
    let mut pop = PopState {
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
        employment: Vec::new(),
        stock: vec![59],
        consumption: PopConsumption {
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
    };
    pop.employment = vec![
        Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
            workers: 1,
            labour: BTreeMap::new(),
        },
        Employment::default(),
    ];
    let storehouse = BuildingState {
        form: BuildingForm::WattleClay,
        condition: building_condition::StructuralCondition::default(),
        monthly_make: BTreeMap::new(),
        digging: Digging::default(),
        storage: None,
        hire_carries: BTreeMap::new(),
        fuel_hands: BTreeMap::new(),
        records_version: 0,
        planned_move: None,
        paused_owners: BTreeMap::new(),
        resumed: false,
        heir: None,
        opening_owner: None,
        owner_type: None,
        abandoned: false,
        kind: "storehouse".to_owned(),
        levels: 1,
        units: 0,
        method_levels: vec![1, 0, 0],
        level_records: Vec::new(),
        herds: Vec::new(),
        employment: vec![Employment::default()],
        stock: vec![2],
        storehouse_accounts: Some(StorehouseAccounts {
            pops: vec![vec![1]],
            communal: vec![1],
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
    };
    let farm = BuildingState {
        form: BuildingForm::WattleClay,
        condition: building_condition::StructuralCondition::default(),
        monthly_make: BTreeMap::new(),
        digging: Digging::default(),
        storage: None,
        hire_carries: BTreeMap::new(),
        fuel_hands: BTreeMap::new(),
        records_version: 0,
        planned_move: None,
        paused_owners: BTreeMap::new(),
        resumed: false,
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
        }],
        herds: vec![0, 0, 0],
        employment: vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
            workers: 1,
            labour: BTreeMap::new(),
        }],
        stock: vec![1],
        storehouse_accounts: None,
        production_carries: vec![vec![0]],
        method_suitability: vec![vec![1000]],
        herd_birth_carries: vec![0; 3],
        herd_death_carries: vec![0; 3],
        recipe_state: RecipeState::default(),
        herd_product_carries: vec![0],
        herd_grazing_sums: vec![1000; 3],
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
        id: "test".to_owned(),
        pops: vec![pop],
        buildings: vec![farm, storehouse],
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
    };
    let (owners, mut allowances) = daily_ownership(&mut place, goods).unwrap();
    food_energy::draw_kcal(&rules, &mut place, 0, &owners, &mut allowances, 60 * 2400).unwrap();
    assert_eq!(place.pops[0].stock, [60]);
    food_energy::eat_kcal(&rules, &mut place.pops[0], 2400).unwrap();
    assert_eq!(
        place.buildings[1]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0],
        [0]
    );
    assert_eq!(place.buildings[0].stock, [1], "own account has priority");
    assert_eq!(
        place.buildings[1]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .communal,
        [1]
    );
    let (owners, mut allowances) = daily_ownership(&mut place, goods).unwrap();
    food_energy::draw_kcal(&rules, &mut place, 0, &owners, &mut allowances, 60 * 2400).unwrap();
    assert_eq!(place.pops[0].stock, [60]);
    food_energy::eat_kcal(&rules, &mut place.pops[0], 2400).unwrap();
    assert_eq!(
        place.buildings[0].stock,
        [0],
        "owner stock follows its account"
    );
    assert_eq!(
        place.buildings[1]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .communal,
        [1]
    );
    let (owners, mut allowances) = daily_ownership(&mut place, goods).unwrap();
    food_energy::draw_kcal(&rules, &mut place, 0, &owners, &mut allowances, 60 * 2400).unwrap();
    assert_eq!(
        place.buildings[1]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .communal,
        [0]
    );
}
