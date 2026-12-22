//! Daily production-tool class draws, pantry reservations, and rounding tests.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness checks repair and recipe holds for both preview and debit."
)]
fn ck499_daily_tools_cannot_use_repair_stock_or_pantry() {
    let mut rules = crate::fixtures::rules();
    let good = crate::fixtures::good(&rules, "iron_tools");
    rules.goods[good].supplies.insert("tools".into(), 1000);
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].stock[good] = 1;
    place.buildings[farm]
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 10);
    place.buildings[farm]
        .condition
        .repair_reserve
        .entry(crate::building_condition::RepairSource::Building)
        .or_default()
        .insert(
            u32::try_from(good).unwrap(),
            crate::building_condition::RepairReserveLot::new(1010, 10, 1).unwrap(),
        );
    let holds = crate::contracts::PlaceEstateLocks::snapshot(
        &place,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    let locks = (0..rules.goods.len())
        .map(|i| {
            holds
                .building_good_split(farm, u32::try_from(i).unwrap())
                .unwrap()
        })
        .collect::<Vec<_>>();
    let needs = [DailyNeed {
        level: 0,
        class: "tools".into(),
        milli: 10,
        own_supply_micro: 0,
    }];
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let zeros = vec![0; rules.goods.len()];
    let mut baseline = place.buildings[farm].clone();
    baseline.condition.repair_reserve.clear();
    let open_locks = vec![crate::daily_production::HoldSplit::default(); rules.goods.len()];
    assert_eq!(
        production_tool_inventory(&rules, &baseline, &zeros, &zeros, &open_locks).unwrap()[good],
        1010
    );
    let available =
        production_tool_inventory(&rules, &baseline, &zeros, &zeros, &open_locks).unwrap();
    let mut quality_rules = rules.clone();
    quality_rules.goods[good]
        .supplies
        .insert("tools".into(), 1700);
    assert_eq!(
        production_class_capacity(&quality_rules, &prices, &available, "tools").unwrap(),
        ExactRatio::from(1717)
    );
    let wanted = ExactRatio::from_signed(1000, 3);
    let draw =
        plan_production_class_draw(&quality_rules, &prices, &available, "tools", &wanted).unwrap();
    assert_eq!(draw.drawn_milli[good], 197);
    assert_eq!(draw.supplied, wanted);
    assert_eq!(
        draw.cost_milli,
        ExactRatio::from_signed(i128::from(197 * prices[good]), 1000)
    );
    assert_eq!(
        production_tool_inventory(&rules, &place.buildings[farm], &zeros, &zeros, &locks).unwrap()
            [good],
        0
    );
    let mut recipe_stock = zeros.clone();
    let mut recipe_pantry = zeros.clone();
    recipe_stock[good] = 1;
    recipe_pantry[good] = 5;
    assert_eq!(
        production_tool_inventory(
            &rules,
            &baseline,
            &recipe_stock,
            &recipe_pantry,
            &open_locks
        )
        .unwrap()[good],
        5
    );
    let mut planned = baseline.clone();
    let mut debit = zeros.clone();
    debit[good] = 6;
    assert!(
        commit_production_tool_draws(
            &rules,
            &mut planned,
            &recipe_stock,
            &recipe_pantry,
            &open_locks,
            &debit
        )
        .is_err()
    );
    assert_eq!(planned, baseline);
    debit[good] = 5;
    let opened = commit_production_tool_draws(
        &rules,
        &mut planned,
        &recipe_stock,
        &recipe_pantry,
        &open_locks,
        &debit,
    )
    .unwrap();
    assert_eq!(opened[good], 0);
    assert_eq!(planned.stock[good], 1);
    assert_eq!(planned.recipe_state.pantry_milli["iron_tools"], 5);
    let (unheld, _) = allocate_building_daily(
        &rules,
        &prices,
        &mut baseline,
        &zeros,
        &zeros,
        &open_locks,
        &needs,
    )
    .unwrap();
    assert!(unheld[0].supplied_micro > 0);
    let (held, opened) = allocate_building_daily(
        &rules,
        &prices,
        &mut place.buildings[farm],
        &zeros,
        &zeros,
        &locks,
        &needs,
    )
    .unwrap();
    assert_eq!(held[0].supplied_micro, 0);
    assert_eq!(opened[good], 0);
    assert_eq!(place.buildings[farm].stock[good], 1);
    assert_eq!(
        place.buildings[farm].recipe_state.pantry_milli["iron_tools"],
        10
    );
}

#[test]
fn ck499_class_draw_uses_ranked_goods_and_charges_the_opening_price() {
    let mut rules = crate::fixtures::rules();
    let wood = crate::fixtures::good(&rules, "hardwood");
    let iron = crate::fixtures::good(&rules, "iron_tools");
    rules.goods[wood].tags = vec!["tools".into()];
    rules.goods[wood].supplies.insert("tools".into(), 1700);
    let mut prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    prices[wood] = 3400;
    prices[iron] = 1000;
    let mut inventory = vec![0; rules.goods.len()];
    inventory[wood] = 1000;
    inventory[iron] = 500;
    let draw = plan_production_class_draw(
        &rules,
        &prices,
        &inventory,
        "tools",
        &ExactRatio::from(1000),
    )
    .unwrap();
    assert_eq!((draw.drawn_milli[iron], draw.drawn_milli[wood]), (500, 295));
    assert_eq!(draw.supplied, ExactRatio::from(1000));
    assert_eq!(draw.cost_milli, ExactRatio::from(1503));
    assert_eq!((inventory[iron], inventory[wood]), (500, 1000));
}

#[test]
fn ck499_tool_pair_debit_is_atomic_and_keeps_opened_balances() {
    let rules = crate::fixtures::rules();
    let wood = crate::fixtures::good(&rules, "hardwood");
    let stone = crate::fixtures::good(&rules, "stone");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.stock[wood] = 1;
    building.stock[stone] = 0;
    let zeros = vec![0; rules.goods.len()];
    let locks = vec![crate::daily_production::HoldSplit::default(); rules.goods.len()];
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let wanted = ExactRatio::from(10);
    let inventory = production_tool_inventory(&rules, building, &zeros, &zeros, &locks).unwrap();
    assert!(
        try_ranked_production_pair(&rules, &prices, &inventory, "wood", "stone", &wanted)
            .unwrap()
            .is_none()
    );
    let mut used = zeros.clone();
    used[wood] = 10;
    used[stone] = 10;
    let before = building.clone();
    assert!(commit_production_tool_draws(&rules, building, &zeros, &zeros, &locks, &used).is_err());
    assert_eq!(*building, before);
    building.stock[stone] = 1;
    let inventory = production_tool_inventory(&rules, building, &zeros, &zeros, &locks).unwrap();
    let plan = try_ranked_production_pair(&rules, &prices, &inventory, "wood", "stone", &wanted)
        .unwrap()
        .unwrap();
    assert_eq!(plan.drawn_milli, used);
    assert_eq!(plan.supplied, wanted);
    let mut overlap_rules = rules.clone();
    overlap_rules.goods[stone].tags.push("wood".into());
    overlap_rules.goods[stone]
        .supplies
        .insert("wood".into(), 1000);
    let mut shared = zeros.clone();
    shared[stone] = 1000;
    assert!(
        try_ranked_production_pair(
            &overlap_rules,
            &prices,
            &shared,
            "wood",
            "stone",
            &ExactRatio::from(600)
        )
        .unwrap()
        .is_none()
    );
    assert_eq!(shared[stone], 1000);
    let opened =
        commit_production_tool_draws(&rules, building, &zeros, &zeros, &locks, &used).unwrap();
    assert_eq!((opened[wood], opened[stone]), (1, 1));
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 990);
    assert_eq!(building.recipe_state.pantry_milli["stone"], 990);
}

#[test]
fn ck499_pair_attempt_failure_does_not_prove_alternative_is_infeasible() {
    let mut rules = crate::fixtures::rules();
    let wood = crate::fixtures::good(&rules, "hardwood");
    let stone = crate::fixtures::good(&rules, "stone");
    rules.goods[stone].tags.push("wood".into());
    rules.goods[stone].supplies.insert("wood".into(), 1000);
    let mut prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    prices[stone] = 1;
    prices[wood] = 1000;
    let mut inventory = vec![0; rules.goods.len()];
    inventory[stone] = 1000;
    inventory[wood] = 1000;
    let wanted = ExactRatio::from(600);
    assert!(
        try_ranked_production_pair(&rules, &prices, &inventory, "wood", "stone", &wanted)
            .unwrap()
            .is_none()
    );
    let alternative =
        try_ranked_production_pair(&rules, &prices, &inventory, "stone", "wood", &wanted)
            .unwrap()
            .unwrap();
    assert_eq!(
        (
            alternative.drawn_milli[stone],
            alternative.drawn_milli[wood]
        ),
        (1000, 200)
    );
}

#[test]
fn ck519_daily_tools_use_the_existing_class_order_and_shortage_factor() {
    let mut rules = crate::fixtures::rules();
    generic_test_wood_tool(&mut rules);
    let wood = crate::fixtures::good(&rules, "hardwood");
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let needs = vec![
        DailyNeed {
            level: 1,
            class: "tools".into(),
            milli: 4,
            own_supply_micro: 0,
        },
        DailyNeed {
            level: 0,
            class: "tools".into(),
            milli: 3,
            own_supply_micro: 0,
        },
    ];
    let reference = needs
        .iter()
        .map(|need| Need {
            level: need.level,
            class: need.class.clone(),
            amount: q(i64::try_from(need.milli).unwrap(), 1000),
        })
        .collect::<Vec<_>>();
    let mut whole = vec![0; rules.goods.len()];
    whole[wood] = 4;
    let mut exact = whole
        .iter()
        .map(|&value| q(i64::try_from(value).unwrap(), 1000))
        .collect::<Vec<_>>();
    let daily = allocate_daily(&rules, &prices, &mut whole, &needs).unwrap();
    let monthly = allocate(&rules, &prices, &mut exact, &reference).unwrap();
    assert_eq!(daily[1].drawn_milli[wood], 3);
    assert_eq!(daily[0].drawn_milli[wood], 1);
    assert_eq!(daily[0].factor_pm, 800);
    for (actual, expected) in daily.iter().zip(monthly) {
        assert_eq!(q(i64::from(actual.factor_pm), 1000), expected.factor);
        assert_eq!(
            q(i64::try_from(actual.drawn_milli[wood]).unwrap(), 1000),
            expected.drawn[wood]
        );
    }
    assert_eq!(whole[wood], 0);
}

#[test]
fn ck519_forestry_uses_own_output_before_unreserved_stock() {
    let mut rules = crate::fixtures::shipped();
    generic_test_wood_tool(&mut rules);
    let wood = crate::fixtures::good(&rules, "hardwood");
    rules.goods[wood].supplies.insert("tools".into(), 1700);
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "lumber_camp", 1);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "lumber_camp")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "woodcutting")
        .unwrap();
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    crate::tests::sync_levels(&rules, building);
    let mut needs = [DailyNeed {
        level: 0,
        class: "tools".into(),
        milli: 2,
        own_supply_micro: 0,
    }];
    let mut nominal = vec![vec![0; rules.goods.len()]];
    nominal[0][wood] = 1;
    assert_eq!(
        forestry_own_wood_daily(&rules, definition, building, &nominal, &mut needs).unwrap(),
        nominal
    );
    assert_eq!(needs[0].own_supply_micro, 1700);
    let mut stock = vec![0; rules.goods.len()];
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let allocation = allocate_daily(&rules, &prices, &mut stock, &needs).unwrap();
    assert_eq!(allocation[0].supplied_micro, 1700);
    assert_eq!(allocation[0].factor_pm, 850);
    assert!(allocation[0].drawn_milli.iter().all(|&amount| amount == 0));
}

#[test]
fn ck519_upkeep_keeps_reserved_pantry_and_locked_old_stock() {
    let mut rules = crate::fixtures::rules();
    generic_test_wood_tool(&mut rules);
    let wood = crate::fixtures::good(&rules, "hardwood");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.stock[wood] = 2;
    building
        .monthly_make
        .insert(u32::try_from(wood).unwrap(), 1);
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 300);
    let mut locks = vec![crate::daily_production::HoldSplit::default(); rules.goods.len()];
    locks[wood].old = 1;
    let mut pantry_reserved = vec![0; rules.goods.len()];
    pantry_reserved[wood] = 300;
    let reserved = vec![0; rules.goods.len()];
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let needs = [DailyNeed {
        level: 0,
        class: "tools".into(),
        milli: 500,
        own_supply_micro: 0,
    }];
    let (allocation, opened) = allocate_building_daily(
        &rules,
        &prices,
        building,
        &reserved,
        &pantry_reserved,
        &locks,
        &needs,
    )
    .unwrap();
    assert_eq!(allocation[0].factor_pm, 1000);
    assert_eq!(opened[wood], 1);
    assert_eq!(building.stock[wood], 1);
    assert!(
        !building
            .monthly_make
            .contains_key(&u32::try_from(wood).unwrap())
    );
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 800);
    let needs = [DailyNeed {
        level: 0,
        class: "tools".into(),
        milli: 200,
        own_supply_micro: 0,
    }];
    let (_, opened) = allocate_building_daily(
        &rules,
        &prices,
        building,
        &reserved,
        &pantry_reserved,
        &locks,
        &needs,
    )
    .unwrap();
    assert_eq!(opened[wood], 0);
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 600);
}

#[test]
fn ck519_reserved_and_upkeep_pantry_survives_reload() {
    use ck_sim::Canonical;

    let mut rules = crate::fixtures::rules();
    generic_test_wood_tool(&mut rules);
    let wood = crate::fixtures::good(&rules, "hardwood");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.stock[wood] = 1;
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 900);
    let mut reserved_pantry = vec![0; rules.goods.len()];
    reserved_pantry[wood] = 900;
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let needs = [DailyNeed {
        level: 0,
        class: "tools".into(),
        milli: 200,
        own_supply_micro: 0,
    }];
    let (_, opened) = allocate_building_daily(
        &rules,
        &prices,
        building,
        &vec![0; rules.goods.len()],
        &reserved_pantry,
        &vec![crate::daily_production::HoldSplit::default(); rules.goods.len()],
        &needs,
    )
    .unwrap();
    assert_eq!(opened[wood], 1);
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 1700);
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    crate::check_recipe_state(&rules, definition, building, "farm").unwrap();
    let world = crate::fixtures::world(vec![place]);
    let loaded = crate::EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    let loaded_building = &loaded.places[0].buildings[farm];
    assert_eq!(loaded_building.recipe_state.pantry_milli["hardwood"], 1700);
    crate::check_recipe_state(&rules, definition, loaded_building, "farm").unwrap();
    let mut invalid = loaded_building.clone();
    invalid
        .recipe_state
        .output_milli
        .insert("hardwood".into(), 1000);
    assert!(crate::check_recipe_state(&rules, definition, &invalid, "farm").is_err());
}

#[test]
fn ck519_upkeep_draws_make_without_consuming_reserved_old_stock() {
    let mut rules = crate::fixtures::rules();
    generic_test_wood_tool(&mut rules);
    let wood = crate::fixtures::good(&rules, "hardwood");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.stock[wood] = 15;
    building
        .monthly_make
        .insert(u32::try_from(wood).unwrap(), 5);
    let mut reserved = vec![0; rules.goods.len()];
    reserved[wood] = 10;
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let needs = [DailyNeed {
        level: 0,
        class: "tools".into(),
        milli: 500,
        own_supply_micro: 0,
    }];
    let (_, opened) = allocate_building_daily(
        &rules,
        &prices,
        building,
        &reserved,
        &vec![0; rules.goods.len()],
        &vec![crate::daily_production::HoldSplit::default(); rules.goods.len()],
        &needs,
    )
    .unwrap();
    assert_eq!(opened[wood], 1);
    assert_eq!(building.stock[wood], 14);
    assert_eq!(building.monthly_make[&u32::try_from(wood).unwrap()], 4);
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 500);
}

#[test]
fn ck519_daily_tools_build_shearing_month_basis_and_fix_factor() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "shearing")
        .unwrap();
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    crate::tests::sync_levels(&rules, building);
    let needs = [DailyNeed {
        level: 0,
        class: "tools".into(),
        milli: 10,
        own_supply_micro: 0,
    }];
    let allocations = [DailyAllocation {
        drawn_milli: vec![0; rules.goods.len()],
        supplied_micro: 8000,
        factor_pm: 800,
    }];
    assert_eq!(
        finish_daily(definition, building, &needs, &allocations).unwrap(),
        vec![800]
    );
    assert_eq!(building.level_records[0].shear_month.factor_pm(), Some(800));
    assert_eq!(
        finish_daily(definition, building, &[], &[]).unwrap(),
        vec![1000]
    );
    assert_eq!(building.level_records[0].shear_month.factor_pm(), Some(800));
}

#[test]
fn ck519_daily_tools_preserve_ck524_single_rounding() {
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[0];
    let definition = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == building.kind)
        .unwrap();
    let method = usize::try_from(building.level_records[0].method).unwrap();
    definition.methods[method]
        .gear_annual_milli
        .insert("tools".into(), 1000);
    building.level_records[0].ore_factor_pm = 400;
    let pools = crate::building_job_pools(definition, &building.method_levels).unwrap();
    let mut tool_total = 0;
    for _ in 0..61 {
        let needs = schedule_daily(definition, building, &pools, &[10_000_000], 365).unwrap();
        tool_total += needs
            .iter()
            .filter(|need| need.class == "tools")
            .map(|need| need.milli)
            .sum::<u64>();
    }
    // 1,000 fixed gear milliunits plus 400 worker milliunits, for 61/365 year.
    assert_eq!(tool_total, 234);
}
