//! Tests for comfort orders.

use super::*;

#[test]
fn comfort_order_targets_apply_keep_days_to_owner_signed_vectors() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
    rules.validate("economy rules").unwrap();
    let index = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
    // CK-518 r27 §5.1 caps the owner's ordinary targets by keep days.
    let expectations = [("ale", 9), ("apples", 7), ("mead", 22), ("herbs", 11)];
    for (good, target) in expectations {
        assert_eq!(
            tier_target_units(&rules, "clergy", 10, index(good), 1)
                .unwrap()
                .max(tier_target_units(&rules, "clergy", 10, index(good), 2).unwrap()),
            target,
            "clergy {good}"
        );
    }
    for (good, target) in [("ale", 8), ("honey", 18)] {
        assert_eq!(
            tier_target_units(&rules, "labourer", 10, index(good), 1).unwrap(),
            target,
            "labourer {good}"
        );
    }
    assert_eq!(
        tier_target_units(&rules, "peasant", 10, index("ale"), 1),
        Ok(0)
    );

    let mut invalid = rules.clone();
    invalid
        .comfort_profiles
        .get_mut("clergy")
        .unwrap()
        .get_mut("niceties")
        .unwrap()
        .insert("ale".to_owned(), 951);
    assert_eq!(
        invalid.validate("economy rules").unwrap_err().entry,
        "comfort_profiles.clergy.niceties"
    );
    let mut zero_value = rules;
    zero_value
        .comfort_profiles
        .get_mut("clergy")
        .unwrap()
        .get_mut("niceties")
        .unwrap()
        .insert("ale".to_owned(), 676);
    zero_value
        .comfort_profiles
        .get_mut("clergy")
        .unwrap()
        .get_mut("niceties")
        .unwrap()
        .insert("oats".to_owned(), 1);
    assert_eq!(
        zero_value.validate("economy rules").unwrap_err().entry,
        "comfort_profiles.clergy.niceties.oats"
    );
    zero_value.comfort_profiles.remove("peasant");
    assert_eq!(
        zero_value.validate("economy rules").unwrap_err().entry,
        "comfort_profiles.peasant"
    );
}

#[test]
fn luxury_dominant_comfort_want_uses_the_larger_tier_target() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut rules = Rules::load(assets.join("game/economy.toml")).unwrap();
    rules
        .pop_types
        .iter_mut()
        .find(|pop| pop.id == "clergy")
        .unwrap()
        .luxuries_expectation_pm = 500;
    let mead = rules
        .goods
        .iter()
        .position(|good| good.id == "mead")
        .unwrap();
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
        kind: "clergy".to_owned(),
        culture: "connachta".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers: 10,
        dependents: 0,
        employment: Vec::new(),
        stock: vec![0; rules.goods.len()],
        consumption: PopConsumption::default(),
        counters: CounterBuckets::default(),
        short_on_rent: false,
        housed_last: false,
        genetics: PopGenetics::default(),
        pending_births: 0,
        pending_deaths: 0,
    };
    pop.stock[good_at(&rules, "wool")] = 1_000_000;
    let place = PlaceState {
        month_food_reference: None,
        market: good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "luxury_market".to_owned(),
        pops: vec![pop],
        buildings: Vec::new(),
        prices_milli: rules
            .goods
            .iter()
            .map(|good| good.base_price * 1000)
            .collect(),
        prepared_m2: 0,
        development_pm: 0,
        price_drift_carries: vec![0; rules.goods.len()],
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
    assert_eq!(tier_target_units(&rules, "clergy", 10, mead, 1), Ok(22));
    assert_eq!(tier_target_units(&rules, "clergy", 10, mead, 2), Ok(86));
    assert_eq!(
        daily_market_orders(&rules, &place).unwrap().buy_units[mead],
        86
    );
}

#[test]
fn comfort_goods_use_the_same_target_for_pop_buys_and_sells() {
    let mut rules = direct_diet_fixture();
    let ale = rules
        .goods
        .iter()
        .position(|good| good.id == "ale")
        .unwrap();
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    rules.goods[ale].hunger_centi = 102;
    let monk_diet = rules.diet_profiles.get_mut("clergy").unwrap();
    monk_diet.insert("oats".to_owned(), 329);
    monk_diet.insert("ale".to_owned(), 21);
    assert_eq!(food_target_units(&rules, "clergy", 10, ale, 240), Ok(68));
    // CK-518 r27 §5.1 caps ale's comfort target at its keep days.
    assert_eq!(
        tier_target_units(&rules, "clergy", 10, ale, 1)
            .unwrap()
            .max(tier_target_units(&rules, "clergy", 10, ale, 2).unwrap()),
        9
    );
    let place_with = |ale_holding| {
        let mut stock = vec![0; rules.goods.len()];
        stock[ale] = ale_holding;
        stock[good_at(&rules, "wool")] = 1_000_000;
        let mut place = PlaceState {
            month_food_reference: None,
            market: good_market::Market::default(),
            month_opening_prices_milli: Vec::new(),
            supply_cache: supply::Cache::default(),
            supply_year: 768,
            now: ck_sim::GameTime::from_hours(24),
            id: "comfort_order".to_owned(),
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
                kind: "clergy".to_owned(),
                culture: "connachta".to_owned(),
                religion: "christianity".to_owned(),
                literacy_pm: 0,
                workers: 10,
                dependents: 0,
                employment: Vec::new(),
                stock,
                consumption: PopConsumption::default(),
                counters: CounterBuckets::default(),
                short_on_rent: false,
                housed_last: false,
                genetics: PopGenetics::default(),
                pending_births: 0,
                pending_deaths: 0,
            }],
            buildings: Vec::new(),
            prices_milli: vec![0; rules.goods.len()],
            prepared_m2: 0,
            development_pm: 0,
            price_drift_carries: vec![0; rules.goods.len()],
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
        place.pops[0].cells.men.adults = 10;
        let oats_target = live_food_target_units(&rules, &place, 0, oats).unwrap();
        place.pops[0].stock[oats] = u64::try_from(oats_target + 7).unwrap();
        place
    };

    let below_target = daily_market_orders(&rules, &place_with(4)).unwrap();
    assert_eq!(below_target.buy_units[ale], 5);
    assert_eq!(below_target.sell_units[ale], 0);
    assert_eq!(
        below_target.sell_units[oats], 7,
        "food outside comfort still sells above its food target"
    );

    let above_target = daily_market_orders(&rules, &place_with(12)).unwrap();
    assert_eq!(above_target.buy_units[ale], 0);
    assert_eq!(above_target.sell_units[ale], 3);
}

fn assert_account_order_targets(rules: &Rules, place: &PlaceState) {
    let index = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
    let orders = daily_market_orders(rules, place).unwrap();
    assert_eq!(
        orders.buy_units[index("apples")],
        25,
        "the kcal food target 40 wins over comfort target 16, less 16 held"
    );
    for good in ["ale", "mead", "herbs"] {
        assert_eq!(
            orders.buy_units[index(good)],
            0,
            "held {good} target is satisfied"
        );
    }
    assert_eq!(
        pop_market_holding(place, 0, index("apples")).unwrap(),
        16,
        "the pop account, rather than duplicate storehouse stock, supplies its holding"
    );
    assert_eq!(
        orders.sell_units[index("apples")],
        0,
        "the owner counts on the building's 20 apples, so it keeps them; storehouse physical stock is not counted again"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture spells out one full pop state, which now carries the rent flags."
)]
fn pop_comfort_orders_subtract_pop_storehouse_accounts_once() {
    let mut rules = direct_diet_fixture();
    // These synthetic dual-purpose goods isolate account double-counting;
    // fresh-food keep-day behavior is checked separately.
    for id in ["ale", "apples"] {
        let index = good_at(&rules, id);
        rules.goods[index].spoil_ppm = 0;
    }
    rules
        .diet_profiles
        .get_mut("clergy")
        .unwrap()
        .insert("oats".to_owned(), 250);
    rules
        .diet_profiles
        .get_mut("clergy")
        .unwrap()
        .insert("apples".to_owned(), 100);
    let index = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
    let mut account = vec![0; rules.goods.len()];
    for (good, amount) in [("ale", 213), ("apples", 16), ("mead", 22), ("herbs", 11)] {
        account[index(good)] = amount;
    }
    let communal = vec![0; rules.goods.len()];
    let accounts = StorehouseAccounts {
        pops: vec![account.clone()],
        communal,
    };
    let physical = storehouse_physical_stock(&rules, &accounts);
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
        kind: "clergy".to_owned(),
        culture: "connachta".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers: 10,
        dependents: 0,
        employment: vec![Employment::default(); 2],
        stock: vec![0; rules.goods.len()],
        consumption: PopConsumption::default(),
        counters: CounterBuckets::default(),
        short_on_rent: false,
        housed_last: false,
        genetics: PopGenetics::default(),
        pending_births: 0,
        pending_deaths: 0,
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
        stock: physical,
        storehouse_accounts: Some(accounts),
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

        fee_pending: vec![0; rules.goods.len()],
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![0; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        labour_days: BTreeMap::new(),
        earnings: workshop_earnings::WorkshopEarnings::default(),
    };
    let mut farm_stock = vec![0; rules.goods.len()];
    farm_stock[index("apples")] = 20;
    let farm_methods = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .len();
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
        method_levels: (0..farm_methods)
            .map(|method| u32::from(method == 0))
            .collect(),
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
        herds: vec![0; 3],
        employment: vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
            workers: 1,
            labour: BTreeMap::new(),
        }],
        stock: farm_stock,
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

        fee_pending: vec![0; rules.goods.len()],
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![0; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        labour_days: BTreeMap::new(),
        earnings: workshop_earnings::WorkshopEarnings::default(),
    };
    let mut pop = pop;
    pop.cells.men.adults = 10;
    pop.stock[index("wool")] = 1_000_000;
    pop.employment[1] = farm.employment[0].clone();
    let place = PlaceState {
        month_food_reference: None,
        market: good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "market_fixture".to_owned(),
        pops: vec![pop],
        buildings: vec![storehouse, farm],
        prices_milli: rules
            .goods
            .iter()
            .map(|good| good.base_price * 1000)
            .collect(),
        prepared_m2: 0,
        development_pm: 0,
        price_drift_carries: vec![0; rules.goods.len()],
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
    assert_account_order_targets(&rules, &place);
}
