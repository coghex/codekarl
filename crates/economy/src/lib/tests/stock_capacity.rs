//! Tests for stock capacity.

use super::*;

#[test]
fn outside_stacks_obey_caps_but_do_not_fill_stores() {
    let mut rules = tiny_rules();
    rules.goods[0].volume_ml = 720_000;
    rules.goods[0].pop_limit_milli = 10_000;
    let mut fuel = rules.goods[0].clone();
    fuel.id = "hardwood".into();
    fuel.volume_ml = 100_000;
    fuel.pop_limit_milli = 2_000;
    fuel.stacked_outside = true;
    rules.goods.push(fuel);
    let mut pop = reserve_test_pop(1);
    pop.stock = vec![1, 0];
    assert_eq!(receive_pop(&rules, &mut pop, 1, 3).unwrap(), 1);
    assert_eq!(receive_pop(&rules, &mut pop, 0, 1).unwrap(), 1);
    assert_eq!(volume_used(&rules, &pop.stock, None).unwrap(), 720_000);
    rules.goods[0].volume_ml = 800_000;
    let mut building = reserve_test_building(1, 0);
    building.stock = vec![1, 0];
    building.employment[0].workers = 8;
    assert_eq!(receive_building(&rules, &mut building, 1, 3).unwrap(), 1);
    assert_eq!(volume_used(&rules, &building.stock, None).unwrap(), 800_000);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The receipt regression compares all three storage routes and their limits together."
)]
fn pop_building_and_storehouse_receipts_obey_good_and_volume_limits() {
    let mut rules = tiny_rules();
    rules.buildings[0].methods[0].jobs[0].places = 1;
    rules.goods[0].id = "oats".to_owned();
    rules.goods[0].volume_ml = 100_000;
    rules.goods[0].pop_limit_milli = 1000;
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
        culture: "ulaid".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers: 1,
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
    };
    assert_eq!(receive_pop(&rules, &mut pop, 0, 4).unwrap(), 3);
    assert_eq!(pop.stock, [1]);

    rules.goods[0].pop_limit_milli = 1_000_000;
    let mut farm = BuildingState {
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

            workers: 1,
            labour: BTreeMap::new(),
        }],
        stock: vec![0],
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
    assert_eq!(receive_building(&rules, &mut farm, 0, 4).unwrap(), 3);
    assert_eq!(
        farm.stock,
        [1],
        "the 100 L volume cap binds before the good cap"
    );

    let mut storehouse = BuildingState {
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
    };
    assert_eq!(
        receive_storehouse(&rules, &mut storehouse, Some(0), 0, 8).unwrap(),
        0
    );
    assert_eq!(storehouse.stock, [8]);
    assert_eq!(
        storehouse.storehouse_accounts.as_ref().unwrap().pops[0],
        [8]
    );
}

#[test]
fn monastery_receipt_uses_standing_capacity_and_overflows_one_unit_past_it() {
    let mut rules = tiny_rules();
    rules.goods[0].id = "oats".to_owned();
    rules.goods[0].volume_ml = 100_000;
    rules.goods[0].pop_limit_milli = 1_000_000;
    let mut definition = rules.buildings[0].clone();
    definition.id = "monastery".into();
    definition.methods[0].jobs[0].places = 10;
    rules.buildings.push(definition);
    let mut monastery = BuildingState {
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
        method_levels: vec![1],
        level_records: LevelRecords::default(),
        herds: Vec::new(),
        employment: vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::new(),

            workers: 10,
            labour: BTreeMap::new(),
        }],
        stock: vec![0],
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
    assert_eq!(store_capacity_ml(&rules, &monastery).unwrap(), 11_700_000);
    assert!(building_good_cap(&rules, &monastery, 0).unwrap() >= 118);
    assert_eq!(receive_building(&rules, &mut monastery, 0, 118).unwrap(), 1);
    assert_eq!(
        monastery.stock,
        [117],
        "the 11,700 L standing capacity accepts 117 units and refuses the next"
    );
}

#[test]
fn a_butter_building_can_hold_a_year_of_salt_within_its_physical_volume() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let butter = farm
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let building = &mut state.places[0].buildings[0];
    building.level_records[0].method = u32::try_from(butter).unwrap();
    building.level_records[0].paused = true;
    let salt = rules
        .goods
        .iter()
        .position(|good| good.id == "sea_salt")
        .unwrap();
    assert!(building_good_cap(&rules, building, salt).unwrap() >= 286);
}

#[test]
fn drawing_respects_per_good_cap_without_changing_the_goods_total() {
    let (rules, mut state) = daily_accounting_fixture();
    let food = rules
        .goods
        .iter()
        .position(|good| good.id == "food")
        .unwrap();
    state.places[0].pops[0].stock[food] = 1;
    state.places[0].buildings[0].stock[food] = 2;
    state.places[0].buildings[0]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .pops[0][food] = 2;
    let before = total_state_stored_goods(&rules, &state).unwrap();
    draw_pop(&rules, &mut state.places[0], 0).unwrap();
    let after = total_state_stored_goods(&rules, &state).unwrap();
    assert_eq!(
        before, after,
        "drawing transfers rather than consumes units"
    );
    assert_eq!(state.places[0].pops[0].stock[food], 1);
    assert_eq!(
        state.places[0].buildings[0]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0][food],
        2,
        "the full per-good cap leaves the refused source units in the account"
    );
}

#[test]
fn overflow_split_redistributes_full_buildings_in_order() {
    assert_eq!(
        split_with_caps(12, &[1, 1, 1], &[1, 20, 20]).unwrap(),
        vec![1, 6, 5]
    );
    assert_eq!(
        split_with_caps(2, &[1, 1, 1], &[10, 10, 10]).unwrap(),
        vec![1, 1, 0]
    );
    assert_eq!(split_with_caps(12, &[1, 1], &[1, 2]).unwrap(), vec![1, 2]);
}

#[test]
fn largest_remainder_is_deterministic_and_conserves_the_total() {
    assert_eq!(largest_remainder(7, &[1, 1, 1]), Ok(vec![3, 2, 2]));
    assert_eq!(largest_remainder(0, &[1, 2]), Ok(vec![0, 0]));
}
