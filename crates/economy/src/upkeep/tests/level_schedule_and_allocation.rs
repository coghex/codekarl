//! Monthly level scheduling, staffing shares, and building allocation tests.

use super::*;

#[test]
fn level_tool_need_uses_the_actual_staffed_share() {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    crate::tests::flatten_pasture(&mut rules);
    let state = crate::tests::shipped_production_fixture(&rules);
    let building = &state.places[0].buildings[0];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .unwrap();
    let pools = crate::building_job_pools(definition, &building.method_levels).unwrap();
    assert_eq!(pools.len(), 1);
    let full = level_tool_needs(definition, building, &pools, &[10], 1, 31, 365).unwrap();
    let half = level_tool_needs(definition, building, &pools, &[5], 1, 31, 365).unwrap();
    assert_eq!(full[0].amount, q(31, 365));
    assert_eq!(half[0].amount, q(31, 730));
}

#[test]
fn ore_carry_factor_scales_tools_before_the_single_rounding() {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[0];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .unwrap();
    building.level_records[0].ore_factor_pm = 400;
    let pools = crate::building_job_pools(definition, &building.method_levels).unwrap();
    let exact = level_tool_needs(definition, building, &pools, &[10], 1, 31, 365).unwrap();
    assert_eq!(exact[0].amount, q(62, 1825));
    let scheduled = schedule_levels_exact(
        definition,
        building,
        &pools,
        &[q(10, 1)],
        Period {
            day_scale: 1,
            month_days: 61,
            year_days: 365,
            closes_year: false,
        },
    )
    .unwrap();
    assert_eq!(scheduled[0].amount, q(67, 1000));
}

#[test]
fn projected_fractional_staffing_uses_the_same_monthly_baseline() {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[0];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .unwrap();
    let pools = crate::building_job_pools(definition, &building.method_levels).unwrap();
    let needs = schedule_levels_exact(
        definition,
        building,
        &pools,
        &[q(1, 3)],
        Period {
            day_scale: 1,
            month_days: 31,
            year_days: 365,
            closes_year: false,
        },
    )
    .unwrap();
    assert_eq!(needs[0].amount, q(3, 1000));
    assert_eq!(
        building.level_records[0].upkeep_year["tools"].worker_days_micro,
        10_333_333
    );
}

#[test]
fn paused_level_adds_no_need_and_retains_its_scheduled_baseline() {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[0];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .unwrap();
    let pools = crate::building_job_pools(definition, &building.method_levels).unwrap();
    schedule_levels_exact(
        definition,
        building,
        &pools,
        &[q(10, 1)],
        Period {
            day_scale: 1,
            month_days: 31,
            year_days: 365,
            closes_year: false,
        },
    )
    .unwrap();
    let baseline = building.level_records[0].upkeep_year["tools"].clone();
    building.level_records[0].paused = true;
    let working = crate::working_method_levels(building).unwrap();
    let paused_pools = crate::building_job_pools(definition, &working).unwrap();
    let paused_staff = vec![q(0, 1); paused_pools.len()];
    let needs = schedule_levels_exact(
        definition,
        building,
        &paused_pools,
        &paused_staff,
        Period {
            day_scale: 1,
            month_days: 28,
            year_days: 365,
            closes_year: false,
        },
    )
    .unwrap();
    assert_eq!(needs[0].amount, q(0, 1));
    assert_eq!(building.level_records[0].upkeep_year["tools"], baseline);
}

#[test]
fn scheduled_levels_keep_the_year_baseline_until_december_settles() {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[0];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .unwrap();
    let pools = crate::building_job_pools(definition, &building.method_levels).unwrap();
    let january = schedule_levels_exact(
        definition,
        building,
        &pools,
        &[q(10, 1)],
        Period {
            day_scale: 1,
            month_days: 31,
            year_days: 365,
            closes_year: false,
        },
    )
    .unwrap();
    assert_eq!(january[0].amount, q(85, 1000));
    let february = schedule_levels_exact(
        definition,
        building,
        &pools,
        &[q(10, 1)],
        Period {
            day_scale: 1,
            month_days: 28,
            year_days: 365,
            closes_year: false,
        },
    )
    .unwrap();
    assert_eq!(february[0].amount, q(77, 1000));
    schedule_levels_exact(
        definition,
        building,
        &pools,
        &[q(10, 1)],
        Period {
            day_scale: 1,
            month_days: 31,
            year_days: 365,
            closes_year: true,
        },
    )
    .unwrap();
    assert!(building.level_records[0].upkeep_year.is_empty());
}

#[test]
fn a_sea_fishing_crew_schedules_tools_and_cordage() {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[0];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .unwrap();
    let sea = definition
        .methods
        .iter()
        .position(|method| method.id == "sea_fishing")
        .unwrap();
    building.method_levels.fill(0);
    building.method_levels[sea] = 1;
    building.level_records[0].method = u32::try_from(sea).unwrap();
    building.level_records[0].ground = None;
    let pools = crate::building_job_pools(definition, &building.method_levels).unwrap();
    let needs = schedule_levels_exact(
        definition,
        building,
        &pools,
        &[q(6, 1)],
        Period {
            day_scale: 1,
            month_days: 31,
            year_days: 365,
            closes_year: false,
        },
    )
    .unwrap();
    assert_eq!(
        needs
            .iter()
            .find(|need| need.class == "tools")
            .unwrap()
            .amount,
        q(306, 1000)
    );
    assert_eq!(
        needs
            .iter()
            .find(|need| need.class == "cordage")
            .unwrap()
            .amount,
        q(1699, 1000)
    );
}

#[test]
fn tools_take_remaining_stock_first_and_shortage_has_a_floor() {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    generic_test_wood_tool(&mut rules);
    let wood = rules
        .goods
        .iter()
        .position(|good| good.id == "hardwood")
        .unwrap();
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let mut stock = vec![q(0, 1); rules.goods.len()];
    // The recipe has already taken 0.6 of the only load.
    stock[wood] = q(2, 5);
    let needs = [
        Need {
            level: 0,
            class: "container".into(),
            amount: q(1, 10),
        },
        Need {
            level: 1,
            class: "tools".into(),
            amount: q(1, 2),
        },
    ];
    let allocation = allocate(&rules, &prices, &mut stock, &needs).unwrap();
    assert_eq!(allocation[1].drawn[wood], q(2, 5));
    assert_eq!(allocation[1].factor, q(4, 5));
    assert_eq!(allocation[0].drawn[wood], q(0, 1));
    assert_eq!(allocation[0].factor, q(4, 5));
    assert_eq!(
        level_factors(2, &needs, &allocation).unwrap(),
        [q(4, 5), q(4, 5)]
    );
    stock[wood] = q(2, 5);
    let exact = allocate(
        &rules,
        &prices,
        &mut stock,
        &[Need {
            level: 0,
            class: "tools".into(),
            amount: q(2, 5),
        }],
    )
    .unwrap();
    assert_eq!(exact[0].factor, q(1, 1));
    stock[wood] = q(8999, 10000);
    let partial = allocate(
        &rules,
        &prices,
        &mut stock,
        &[Need {
            level: 0,
            class: "tools".into(),
            amount: q(1, 1),
        }],
    )
    .unwrap();
    assert_eq!(partial[0].factor, q(899, 1000));
}

#[test]
fn daily_tool_debit_removes_age_with_the_last_pantry_units() {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[0];
    let wood = rules
        .goods
        .iter()
        .position(|good| good.id == "hardwood")
        .unwrap();
    let key = u32::try_from(wood).unwrap();
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 500);
    building.recipe_state.pantry_spoilage.set(key, 250_000);
    let count = rules.goods.len();
    let mut used = vec![0; count];
    used[wood] = 500;
    debit_daily_draws(
        &rules,
        building,
        &vec![0; count],
        &used,
        &vec![crate::daily_production::HoldSplit::default(); count],
        &used,
    )
    .unwrap();
    assert_eq!(building.recipe_state.pantry_milli.get("hardwood"), None);
    assert_eq!(building.recipe_state.pantry_spoilage.get(key), 0);
}

#[test]
fn building_allocation_uses_the_pantry_and_preserves_survival_stock() {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    generic_test_wood_tool(&mut rules);
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[0];
    let wood = rules
        .goods
        .iter()
        .position(|good| good.id == "hardwood")
        .unwrap();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    building.stock.fill(0);
    building.stock[wood] = 2;
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 400);
    let mut reserved = vec![0; rules.goods.len()];
    reserved[wood] = 1;
    let needs = [Need {
        level: 0,
        class: "tools".into(),
        amount: q(1, 2),
    }];
    let result = allocate_building(&rules, &prices, building, &reserved, &needs).unwrap();
    assert_eq!(result[0].factor, q(1, 1));
    assert_eq!(building.stock[wood], 1);
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 900);
    let result = allocate_building(&rules, &prices, building, &reserved, &needs).unwrap();
    assert_eq!(result[0].factor, q(1, 1));
    assert_eq!(building.stock[wood], 1);
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 400);
    let result = allocate_building(&rules, &prices, building, &reserved, &needs).unwrap();
    assert_eq!(result[0].factor, q(4, 5));
    assert_eq!(building.stock[wood], 1);
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 0);
    building.stock[wood] = 2;
    let two = [
        Need {
            level: 1,
            class: "tools".into(),
            amount: q(2, 5),
        },
        Need {
            level: 0,
            class: "tools".into(),
            amount: q(2, 5),
        },
    ];
    let result = allocate_building(&rules, &prices, building, &reserved, &two).unwrap();
    assert_eq!((result[0].opened[wood], result[1].opened[wood]), (0, 1));
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 200);
}
