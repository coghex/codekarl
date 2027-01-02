//! Structural tool draws, paired tools, and exact production factors.

use super::*;

#[test]
fn ck778_structural_tools_take_iron_first_and_the_rest_from_the_ground() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let stone = crate::fixtures::good(&rules, "stone");
    let wood = crate::fixtures::good(&rules, "hardwood");
    let iron = crate::fixtures::good(&rules, "iron_tools");
    let prices = place.prices_milli.clone();
    let zero = vec![0; rules.goods.len()];
    let locks = vec![crate::state_records::HoldSplit::default(); rules.goods.len()];
    let building = &mut place.buildings[farm];
    // What the store holds of stone and wood is never a tool.
    building.stock[stone] = 1;
    building.stock[wood] = 1;
    let need = R::from_signed(1, 100);
    let before = building.clone();
    let draw = draw_structural_tools(&rules, &prices, building, &need, &zero, &locks).unwrap();
    assert_eq!(draw.iron, R::default());
    assert_eq!(draw.pairs, R::default());
    assert_eq!(*building, before);
    building.local_tools = crate::fixtures::BOTH;
    let draw = draw_structural_tools(&rules, &prices, building, &need, &zero, &locks).unwrap();
    assert_eq!(draw.pairs, need);
    assert_eq!(draw.opened, zero);
    assert_eq!(*building, before);
    building
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 5);
    let draw = draw_structural_tools(&rules, &prices, building, &need, &zero, &locks).unwrap();
    assert_eq!(
        (&draw.iron, &draw.pairs),
        (&R::from_signed(1, 200), &R::from_signed(1, 200))
    );
    assert_eq!(draw.opened, zero);
    building.stock[iron] = 1;
    let draw = draw_structural_tools(&rules, &prices, building, &need, &zero, &locks).unwrap();
    assert_eq!(draw.iron, need);
    assert_eq!(draw.pairs, R::default());
    assert_eq!(draw.opened[iron], 1);
    assert_eq!((building.stock[stone], building.stock[wood]), (1, 1));
}

#[test]
fn ck778_place_upkeep_counts_the_ground_and_values_the_shortfall() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let mut rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    let structural_key = place.buildings[farm].form.key();
    *rules
        .building_costs
        .get_mut("farm")
        .unwrap()
        .get_mut(structural_key)
        .unwrap() = crate::BuildingCost {
        work_days: 1,
        ..crate::BuildingCost::default()
    };
    let stone = crate::fixtures::good(&rules, "stone");
    let wood = crate::fixtures::good(&rules, "hardwood");
    place.buildings[farm].stock[wood] = 1;
    place.buildings[farm].stock[stone] = 1;
    let prices = place.prices_milli.clone();
    let book = crate::contracts::ContractBook::default();
    let mut short = place.clone();
    let missing = prepare_place_structural_upkeep(&rules, &mut short, &book, &prices).unwrap();
    let outcome = missing.outcomes[farm].as_ref().unwrap();
    assert_eq!(outcome.unmet, R::ONE);
    assert_eq!(outcome.iron, R::default());
    assert_eq!(outcome.makeshift, R::default());
    assert_eq!(short.buildings[farm].stock[wood], 1);
    place.buildings[farm].local_tools = crate::fixtures::BOTH;
    let paid = prepare_place_structural_upkeep(&rules, &mut place, &book, &prices).unwrap();
    let outcome = paid.outcomes[farm].as_ref().unwrap();
    assert_eq!(outcome.unmet, R::default());
    assert_eq!(outcome.makeshift, R::ONE);
    assert!(paid.opened.iter().all(|&units| units == 0));
    let mut abandoned = short;
    abandoned.buildings[farm].abandoned = true;
    abandoned.buildings[farm].local_tools = crate::fixtures::BOTH;
    let unpaid = prepare_place_structural_upkeep(&rules, &mut abandoned, &book, &prices).unwrap();
    assert_eq!(unpaid.outcomes[farm].as_ref().unwrap().unmet, R::ONE);
    assert_eq!(unpaid.opened[stone], 0);
    assert_eq!(abandoned.buildings[farm].stock[wood], 1);
}

#[test]
fn ck778_tools_from_the_ground_are_charged_neither_ahead_nor_at_payday() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let mut rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let shop = crate::swap_tests::add_building(&rules, &mut place, "wright", 1);
    place.buildings[shop].units = 5;
    place.buildings[shop].opening_owner = Some(0);
    let key = place.buildings[shop].form.key();
    // Nothing but tools is worn here.
    *rules
        .building_costs
        .get_mut("wright")
        .unwrap()
        .get_mut(key)
        .unwrap() = crate::BuildingCost {
        work_days: 1,
        ..crate::BuildingCost::default()
    };
    let iron = crate::fixtures::good(&rules, "iron_tools");
    let definition = rules.buildings.iter().find(|kind| kind.id == "wright");
    let prices = place.prices_milli.clone();
    // The year's cost ahead and what the first payday takes from the earnings.
    let costs = |tools_milli: u64, local: bool| {
        let mut place = place.clone();
        let building = &mut place.buildings[shop];
        building.stock[iron] = tools_milli / 1000;
        building
            .recipe_state
            .pantry_milli
            .insert("iron_tools".into(), tools_milli % 1000);
        if local {
            building.local_tools = crate::fixtures::BOTH;
        }
        let year = forecast_annual_maintenance_cost(&rules, definition.unwrap(), building, &prices);
        let book = crate::contracts::ContractBook::default();
        prepare_place_structural_upkeep(&rules, &mut place, &book, &prices).unwrap();
        (
            year.unwrap(),
            -ck_economy::internal::herds_tests::figures(&place.buildings[shop].earnings).0,
        )
    };
    let (year, month) = costs(0, false);
    assert!(year > R::ZERO && month > 0);
    assert_eq!(costs(0, true), (R::ZERO, 0));
    // With iron enough it is all charged, wherever the shop stands.
    for local in [false, true] {
        assert_eq!(costs(1000, local), (year.clone(), month));
    }
    // The part of a tool that is left is charged once in the year, and what the ground adds is not.
    let supply = building_class_supply(&rules, &rules.goods[iron], "tools");
    let price = structural_tool_reference_price(&rules, &prices).unwrap();
    let left = R::from_unsigned(supply * 40, 1_000_000) * price;
    assert!(left < year);
    assert_eq!(costs(40, true).0, left);
}

#[test]
fn ck499_tool_shortage_multiplies_the_other_shortage_factor() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let tools = R::from_signed(3, 4);
    assert_eq!(
        combine_production_factors(800, &tools).unwrap(),
        R::from_signed(3, 5)
    );
    assert!(combine_production_factors(1001, &tools).is_err());
    let factor = production_level_factor(800, &R::ONE, &R::ZERO, &R::ONE).unwrap();
    assert_eq!(factor, crate::fractions::Fraction::ratio(3, 5));
}

#[test]
fn ck499_production_tool_factor_uses_exact_mixed_shares() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    assert_eq!(
        production_tool_factor(&q(1, 1), &q(1, 3), &q(1, 3)).unwrap(),
        q(3, 4)
    );
    assert_eq!(
        production_tool_factor(&q(1, 1), &q(0, 1), &q(1, 1)).unwrap(),
        q(3, 4)
    );
    assert_eq!(
        production_tool_factor(&q(1, 1), &q(0, 1), &q(0, 1)).unwrap(),
        q(1, 2)
    );
    assert_eq!(
        production_tool_factor(&q(0, 1), &q(0, 1), &q(0, 1)).unwrap(),
        q(1, 1)
    );
    assert!(production_tool_factor(&q(1, 1), &q(1, 1), &q(1, 1)).is_err());
}

#[test]
fn ck499_tool_alternative_value_comparison_retains_exact_ties() {
    use ck_sim::exact_ratio::ExactRatio as R;
    use std::cmp::Ordering;
    let q = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    let compare = |output| {
        compare_production_tool_alternatives(&q(output, 1), &q(1, 1), &q(30, 1), &q(3, 4), &q(1, 1))
            .unwrap()
    };
    assert_eq!(compare(100), Ordering::Less);
    assert_eq!(compare(116), Ordering::Equal);
    assert_eq!(compare(200), Ordering::Greater);
    assert!(
        compare_production_tool_alternatives(&q(1, 1), &q(2, 1), &q(0, 1), &q(1, 1), &q(0, 1))
            .is_err()
    );
}

#[test]
fn ck778_a_tie_prefers_iron_and_the_ground_covers_the_rest() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    let preferred = preferred_production_tool(&q(100, 1), &q(25, 1)).unwrap();
    assert_eq!(preferred, PreferredTool::Iron);
    let drawn = allocate_production_tools(&q(1, 1), &q(1, 4), true, preferred).unwrap();
    assert_eq!(drawn.iron, q(1, 4));
    assert_eq!(drawn.pairs, q(3, 4));
    assert_eq!(
        preferred_production_tool(&q(100, 1), &q(26, 1)).unwrap(),
        PreferredTool::Pairs
    );
    assert_eq!(
        preferred_production_tool(&q(100, 1), &q(24, 1)).unwrap(),
        PreferredTool::Iron
    );
}

#[test]
fn ck499_upkeep_tool_shares_and_missing_value_remain_exact() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    let mut full = UpkeepValue::default();
    let shares = full
        .add_tools(&q(3, 1), &q(1, 1), &q(2, 1), &q(7, 1))
        .unwrap()
        .unwrap();
    assert_eq!(shares, (q(1, 3), q(2, 3)));
    assert_eq!(full.unmet(), q(0, 1));
    let recovery = update_condition(
        1000,
        &full.unmet(),
        &shares.0,
        &shares.1,
        &q(0, 1),
        &q(0, 1),
    )
    .unwrap();
    assert_eq!(
        (recovery.condition, recovery.recovery_carry),
        (1466, q(2, 3))
    );
    let mut short = UpkeepValue::default();
    assert_eq!(
        short
            .add_tools(&q(3, 1), &q(1, 1), &q(1, 1), &q(7, 1))
            .unwrap(),
        Some((q(1, 3), q(1, 3)))
    );
    assert_eq!(short.unmet(), q(1, 3));
    let before = short.clone();
    assert!(
        short
            .add_tools(&q(1, 1), &q(1, 1), &q(1, 1), &q(7, 1))
            .is_err()
    );
    assert_eq!(short, before);
    assert_eq!(
        short
            .add_tools(&q(0, 1), &q(0, 1), &q(0, 1), &q(7, 1))
            .unwrap(),
        None
    );
}

#[test]
fn ck778_half_the_iron_gives_seven_eighths_on_good_ground_and_three_quarters_on_bare() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    let half = |local, preferred| {
        let got = allocate_production_tools(&q(1, 1), &q(1, 2), local, preferred).unwrap();
        (got.iron, got.pairs, got.missing, got.factor)
    };
    let (iron, pairs) = (PreferredTool::Iron, PreferredTool::Pairs);
    assert_eq!(half(true, iron), (q(1, 2), q(1, 2), q(0, 1), q(7, 8)));
    assert_eq!(half(true, pairs), (q(0, 1), q(1, 1), q(0, 1), q(3, 4)));
    for preferred in [iron, pairs] {
        assert_eq!(half(false, preferred), (q(1, 2), q(0, 1), q(1, 2), q(3, 4)));
    }
}
