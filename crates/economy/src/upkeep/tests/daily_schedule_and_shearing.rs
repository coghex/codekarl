//! Daily schedule, container needs, and shearing month upkeep tests.

use super::*;

#[test]
fn ck499_monthly_forecast_shares_tool_choice_and_keeps_repair_holds() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
    place.buildings[farm].method_levels[0] = 2;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let iron = crate::fixtures::good(&rules, "iron_tools");
    let stone = crate::fixtures::good(&rules, "stone");
    let wood = crate::fixtures::good(&rules, "hardwood");
    let mut prices = vec![100_000; rules.goods.len()];
    prices[iron] = 14_000;
    prices[stone] = 1500;
    prices[wood] = 1500;
    let base = &mut place.buildings[farm];
    base.stock[iron] = 1;
    base.stock[stone] = 1;
    base.stock[wood] = 1;
    let needs = (0..2)
        .map(|level| Need {
            level,
            class: "tools".into(),
            amount: ExactRatio::from_signed(1, 2),
        })
        .collect::<Vec<_>>();
    let gross = [ExactRatio::from(30_000), ExactRatio::from(10_000)];
    let mut paired = base.clone();
    let result = forecast_month_upkeep(&rules, &prices, &mut paired, &needs, &gross).unwrap();
    assert_eq!(result.factors, vec![ExactRatio::from_signed(3, 4); 2]);
    assert_eq!(
        (paired.stock[iron], paired.stock[stone], paired.stock[wood]),
        (1, 0, 0)
    );
    assert_eq!(
        result.costs.iter().cloned().sum::<ExactRatio>(),
        ExactRatio::from(3000)
    );
    // A prior forecast recipe may consume pantry stock without advancing its
    // spoilage age. That stale projected age must not alter the tool forecast.
    let mut projected = base.clone();
    let wood_key = u32::try_from(wood).unwrap();
    projected
        .recipe_state
        .pantry_spoilage
        .set(wood_key, 250_000);
    let with_stale_age =
        forecast_month_upkeep(&rules, &prices, &mut projected, &needs, &gross).unwrap();
    assert_eq!(with_stale_age.factors, result.factors);
    assert_eq!(with_stale_age.costs, result.costs);
    assert_eq!(projected.stock, paired.stock);
    assert_eq!(base.recipe_state.pantry_spoilage.get(wood_key), 0);
    let mut held = base.clone();
    held.condition
        .repair_reserve
        .entry(crate::building_condition::RepairSource::Building)
        .or_default()
        .insert(
            u32::try_from(stone).unwrap(),
            crate::building_condition::RepairReserveLot::new(1000, 0, 1).unwrap(),
        );
    let mut reserved_copy = held.clone();
    protect_forecast_reserves(&rules, &mut reserved_copy, &vec![0; rules.goods.len()]).unwrap();
    assert_eq!(reserved_copy.stock[stone], 0);
    assert!(reserved_copy.condition.repair_reserve.is_empty());
    let mut survival_copy = held.clone();
    let mut survival = vec![0; rules.goods.len()];
    survival[stone] = 1;
    protect_forecast_reserves(&rules, &mut survival_copy, &survival).unwrap();
    assert_eq!(survival_copy.stock[stone], 0);
    let result = forecast_month_upkeep(&rules, &prices, &mut held, &needs, &gross).unwrap();
    assert_eq!(result.factors, vec![ExactRatio::ONE; 2]);
    assert_eq!(
        (held.stock[iron], held.stock[stone], held.stock[wood]),
        (0, 1, 1)
    );
}

/// The monthly look finds a whole pair in three tenths of an opened load, and leaves the wood alone where the stone is missing (CK-825).
#[test]
fn ck825_the_look_takes_three_tenths_of_a_load_for_a_pair_or_nothing() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels[0] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let stone = crate::fixtures::good(&rules, "stone");
    let mut prices = vec![100_000; rules.goods.len()];
    prices[stone] = 1500;
    prices[crate::fixtures::good(&rules, "hardwood")] = 1500;
    let needs = [Need {
        level: 0,
        class: "tools".into(),
        amount: ExactRatio::ONE,
    }];
    let gross = [ExactRatio::from(30_000)];
    let look = |stones: u64, opened: u64| {
        let mut farm = place.buildings[farm].clone();
        farm.stock[stone] = stones;
        farm.recipe_state
            .pantry_milli
            .insert("hardwood".into(), opened);
        let result = forecast_month_upkeep(&rules, &prices, &mut farm, &needs, &gross).unwrap();
        let left = farm.recipe_state.pantry_milli.get("hardwood").copied();
        (result.factors, result.costs, left.unwrap_or(0))
    };
    let (none, _, _) = look(0, 0);
    let (factors, costs, left) = look(1, 300);
    assert!(factors[0] > none[0]);
    assert_eq!((costs, left), (vec![ExactRatio::from(1500)], 0));
    let (factors, costs, left) = look(0, 300);
    assert_eq!(factors, none);
    assert_eq!((costs, left), (vec![ExactRatio::ZERO], 300));
}

#[test]
fn ck499_daily_tool_choice_and_shares_are_building_wide() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 10);
    place.buildings[farm].method_levels[0] = 2;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let iron = crate::fixtures::good(&rules, "iron_tools");
    let stone = crate::fixtures::good(&rules, "stone");
    let wood = crate::fixtures::good(&rules, "hardwood");
    let mut prices = vec![20_000; rules.goods.len()];
    prices[iron] = 6000;
    prices[stone] = 1000;
    // The part of a load that a pair takes costs 1,000 (CK-825).
    prices[wood] = 3334;
    place.buildings[farm].stock[iron] = 1;
    place.buildings[farm].stock[stone] = 1;
    place.buildings[farm].stock[wood] = 1;
    let original = place.buildings[farm].clone();
    let zero = vec![0; rules.goods.len()];
    let locks = vec![crate::daily_production::HoldSplit::default(); rules.goods.len()];
    let needs = [250, 750];
    let run = |building: &mut BuildingState, output: i64| {
        let value = ExactRatio::from(output);
        allocate_building_production_tools(
            &rules,
            building,
            &ProductionToolRequest {
                prices: &prices,
                reserved: &zero,
                reserved_pantry: &zero,
                locks: &locks,
                needs_milli: &needs,
                output_value_milli: &value,
            },
        )
        .unwrap()
    };
    let mut rich = original.clone();
    let choice = run(&mut rich, 40_000);
    assert_eq!(choice.opened[iron], 1);
    assert_eq!(choice.levels[0].iron, ExactRatio::from_signed(1, 4));
    assert_eq!(choice.levels[1].iron, ExactRatio::from_signed(3, 4));
    assert_eq!(rich.stock[stone], 1);
    let mut tie = original.clone();
    assert_eq!(run(&mut tie, 16_000).opened[iron], 1);
    let mut witness_prices = prices.clone();
    witness_prices[iron] = 14_000;
    witness_prices[stone] = 1500;
    witness_prices[wood] = 5001;
    let witness_value = ExactRatio::from(40_000);
    let witness_needs = [500, 500];
    let mut witness = original.clone();
    let paired = allocate_building_production_tools(
        &rules,
        &mut witness,
        &ProductionToolRequest {
            prices: &witness_prices,
            reserved: &zero,
            reserved_pantry: &zero,
            locks: &locks,
            needs_milli: &witness_needs,
            output_value_milli: &witness_value,
        },
    )
    .unwrap();
    assert_eq!((paired.opened[stone], paired.opened[wood]), (1, 1));
    assert!(
        paired
            .levels
            .iter()
            .all(|level| level.factor == ExactRatio::from_signed(3, 4))
    );
    let mut mixed = original.clone();
    mixed.stock[iron] = 0;
    mixed
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 250);
    let choice = run(&mut mixed, 40_000);
    assert_eq!(choice.levels[0].iron, ExactRatio::from_signed(1, 16));
    assert_eq!(choice.levels[1].iron, ExactRatio::from_signed(3, 16));
    assert_eq!(choice.levels[0].factor, ExactRatio::from_signed(13, 16));
    assert_eq!(choice.levels[1].factor, choice.levels[0].factor);
    let mut low = original;
    let choice = run(&mut low, 0);
    assert_eq!((choice.opened[stone], choice.opened[wood]), (1, 1));
    assert_eq!(choice.levels[0].factor, ExactRatio::from_signed(3, 4));
    assert_eq!(choice.levels[1].factor, choice.levels[0].factor);
    assert_eq!(low.stock[iron], 1);
}

#[test]
fn ck499_daily_schedule_uses_exact_work_after_repair() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let index = crate::swap_tests::add_building(&rules, &mut place, "farm", 5);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "mixed_farming")
        .unwrap();
    place.buildings[index].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[index]);
    let building = &mut place.buildings[index];
    let levels = crate::working_method_levels(building).unwrap();
    let pools = crate::level_job_pools(definition, &levels).unwrap();
    let days = vec![ExactRatio::from_signed(1, 3); pools.len()];
    let before = building.clone();
    let preview = preview_daily_tool_needs(definition, building, &pools, &days, 365).unwrap();
    assert_eq!(*building, before);
    let scheduled = schedule_daily_exact(definition, building, &pools, &days, 365).unwrap();
    let mut actual = vec![0; building.level_records.len()];
    for need in scheduled.iter().filter(|need| need.class == "tools") {
        actual[need.level] = need.milli;
    }
    assert_eq!(preview, actual);
    let year = &building.level_records[0].upkeep_year["tools"];
    assert_eq!(year.worker_days_micro, 333_333);
    assert_eq!(year.worker_days_fraction, ExactRatio::from_signed(1, 3));
    for _ in 0..10 {
        let before = building.clone();
        let preview = preview_daily_tool_needs(definition, building, &pools, &days, 365).unwrap();
        assert_eq!(*building, before);
        let scheduled = schedule_daily_exact(definition, building, &pools, &days, 365).unwrap();
        let mut actual = vec![0; building.level_records.len()];
        for need in scheduled.iter().filter(|need| need.class == "tools") {
            actual[need.level] = need.milli;
        }
        assert_eq!(preview, actual);
    }
}

#[test]
fn ck499_upkeep_schedule_keeps_fractional_repair_remainder_across_reload() {
    let mut year = YearToDate::default();
    let day = ExactRatio::from_signed(1, 3_000_000);
    let mut scheduled = Vec::new();
    for index in 0..3 {
        year.add_day_exact(&day).unwrap();
        scheduled.push(year.schedule(1000, 1, 365).unwrap());
        if index == 0 {
            let mut bytes = Vec::new();
            year.encode(&mut bytes).unwrap();
            year = YearToDate::decode(&mut Reader::new(&bytes)).unwrap();
        }
    }
    assert_eq!(scheduled, [1, 0, 0]);
    assert_eq!(year.worker_days_micro, 1);
    assert_eq!(year.worker_days_fraction, ExactRatio::ZERO);
}

#[test]
fn tool_need_follows_staffed_days_and_the_calendar() {
    assert_eq!(tools_for_days(&q(3650, 1), 365).unwrap(), q(1, 1));
    assert_eq!(tools_for_days(&q(3660, 1), 366).unwrap(), q(1, 1));
    assert_eq!(tools_for_days(&q(155, 1), 365).unwrap(), q(31, 730));
    assert!(tools_for_days(&q(1, 1), 0).is_err());
}

#[test]
fn containers_round_after_the_recipe_and_find_only_what_remains() {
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
    // A 63.5-milli recipe commitment has rounded up to all 64 milli in the pantry.
    let rounded_fuel = q(64, 1000);
    let available = q(64, 1000);
    stock[wood] = available - rounded_fuel;
    let need = container_need(&q(1, 1), &q(1, 2000)).unwrap();
    assert_eq!(need, q(1, 1000));
    let result = allocate(
        &rules,
        &prices,
        &mut stock,
        &[Need {
            level: 0,
            class: "container".into(),
            amount: need,
        }],
    )
    .unwrap();
    assert_eq!(result[0].factor, q(4, 5));
    stock[wood] = q(1, 1000);
    let needs = [
        Need {
            level: 0,
            class: "tools".into(),
            amount: q(1, 2000),
        },
        Need {
            level: 0,
            class: "container".into(),
            amount: q(1, 1000),
        },
    ];
    let result = allocate(&rules, &prices, &mut stock, &needs).unwrap();
    assert_eq!(result[0].drawn[wood], q(1, 1000));
    assert_eq!(result[0].factor, q(1, 1));
    assert_eq!(result[1].factor, q(4, 5));
}

#[test]
fn containers_use_nominal_output_and_outputs_round_per_level() {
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
    let butter = definition
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    building.level_records[0].method = u32::try_from(butter).unwrap();
    let nominal = vec![BTreeMap::from([("butter".to_owned(), q(501, 1000))])];
    let need = container_needs(definition, building, &nominal).unwrap();
    assert_eq!(need[0].amount, q(1, 1000));
    let totals = reduce_outputs(&nominal, &[q(4, 5)]).unwrap();
    assert_eq!(totals["butter"], 400);
    let two = vec![BTreeMap::from([("butter".to_owned(), q(1, 2000))]); 2];
    assert_eq!(
        reduce_outputs(&two, &[q(1, 1), q(1, 1)]).unwrap()["butter"],
        0
    );
}

#[test]
fn scheduled_tool_needs_sum_to_a_year_without_shortage_arrears() {
    let mut year = YearToDate::default();
    let mut needs = Vec::new();
    for days in [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        year.add_month(&q(10 * days, 1)).unwrap();
        needs.push(year.schedule(1000, 10, 365).unwrap());
    }
    assert_eq!(needs, [85, 77, 85, 82, 85, 82, 85, 85, 82, 85, 83, 84]);
    assert_eq!(year.scheduled_milli, 1000);
    let mut shared = YearToDate::default();
    shared.add_month(&q(1, 1)).unwrap();
    assert_eq!(shared.worker_days_micro, 1_000_000);
    shared.add_month(&q(1, 3)).unwrap();
    assert_eq!(shared.worker_days_micro, 1_333_333);
    let mut shortage = YearToDate::default();
    shortage.add_month(&q(310, 1)).unwrap();
    assert_eq!(shortage.schedule(1000, 10, 365).unwrap(), 85);
    shortage.add_month(&q(280, 1)).unwrap();
    assert_eq!(shortage.schedule(1000, 10, 365).unwrap(), 77);
}

#[test]
fn ck519_daily_upkeep_uses_effective_staffed_days_and_survives_reload() {
    let mut year = YearToDate::default();
    for day in 1..=10 {
        year.add_day_micro(500_000).unwrap();
        assert_eq!(year.schedule(365_000, 1, 365).unwrap(), 500, "day {day}");
        if day == 5 {
            let mut bytes = Vec::new();
            year.encode(&mut bytes).unwrap();
            year = YearToDate::decode(&mut Reader::new(&bytes)).unwrap();
        }
    }
    assert_eq!(year.worker_days_micro, 5_000_000);
    assert_eq!(year.scheduled_milli, 5_000);
}

#[test]
fn ck499_shearing_tool_shares_keep_exact_monthly_basis_across_reload() {
    let mut month = ShearMonth::default();
    let third = ExactRatio::from_signed(1, 3);
    let ninth = ExactRatio::from_signed(1, 9);
    month.exact_tools.add_day(&third, &ninth, &ninth).unwrap();
    let mut bytes = Vec::new();
    month.encode(&mut bytes).unwrap();
    month = ShearMonth::decode(&mut Reader::new(&bytes)).unwrap();
    month
        .exact_tools
        .add_day(&third, &ExactRatio::default(), &third)
        .unwrap();
    assert_eq!(
        month.exact_tools.factor().unwrap(),
        ExactRatio::from_signed(3, 4)
    );
    let saved = month.clone();
    assert!(month.exact_tools.add_day(&third, &third, &third).is_err());
    assert_eq!(month, saved);
}

#[test]
fn ck519_shearing_month_uses_all_supplied_days_and_survives_reload() {
    let mut month = ShearMonth::default();
    assert_eq!(month.factor_pm(), Some(1000));
    month.add_day(4, 4000).unwrap();
    month.add_day(6, 4000).unwrap();
    month.add_day(0, 0).unwrap();
    month
        .add_work(&crate::switching::Fraction::ratio(1, 3))
        .unwrap();
    let mut bytes = Vec::new();
    month.encode(&mut bytes).unwrap();
    let loaded = ShearMonth::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(loaded, month);
    assert_eq!(loaded.factor_pm(), Some(800));
    assert_eq!(loaded.work(), Some(crate::switching::Fraction::ratio(1, 3)));
    assert!(month.add_day(1, 2000).is_err());
    assert_eq!(month, loaded);
    assert_eq!(
        ShearMonth {
            needed_milli: 10,
            supplied_micro: 9000,
            ..ShearMonth::default()
        }
        .factor_pm(),
        Some(900)
    );
}

#[test]
fn ck519_shearing_keeps_fractional_daily_supply_until_month_end() {
    let mut rules = crate::fixtures::rules();
    generic_test_wood_tool(&mut rules);
    let wood = crate::fixtures::good(&rules, "hardwood");
    rules.goods[wood].supplies.insert("tools".into(), 1700);
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let needs = [DailyNeed {
        level: 0,
        class: "tools".into(),
        milli: 2,
        own_supply_micro: 0,
    }];
    let mut month = ShearMonth::default();
    for day in 1..=30 {
        let mut available = vec![0; rules.goods.len()];
        available[wood] = 1;
        let allocation = allocate_daily(&rules, &prices, &mut available, &needs).unwrap();
        assert_eq!(allocation[0].supplied_micro, 1700);
        month.add_day(2, allocation[0].supplied_micro).unwrap();
        if day == 15 {
            let mut bytes = Vec::new();
            month.encode(&mut bytes).unwrap();
            month = ShearMonth::decode(&mut Reader::new(&bytes)).unwrap();
        }
    }
    assert_eq!(month.supplied_micro / 1000, 51);
    assert_eq!(month.needed_milli, 60);
    assert_eq!(month.factor_pm(), Some(850));
}
