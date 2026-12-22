//! Structural tool draws, paired tools, and exact production factors.

use super::*;

#[test]
fn ck499_structural_tools_choose_iron_then_commit_only_complete_pairs() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let stone = crate::fixtures::good(&rules, "stone");
    let wood = crate::fixtures::good(&rules, "hardwood");
    let iron = crate::fixtures::good(&rules, "iron_tools");
    let prices = place.prices_milli.clone();
    let zero = vec![0; rules.goods.len()];
    let locks = vec![crate::daily_production::HoldSplit::default(); rules.goods.len()];
    let building = &mut place.buildings[farm];
    building.stock[wood] = 1;
    let need = R::from_signed(1, 100);
    let before = building.clone();
    let draw = draw_structural_tools(&rules, &prices, building, &need, &zero, &locks).unwrap();
    assert_eq!(draw.iron, R::default());
    assert_eq!(draw.pairs, R::default());
    assert_eq!(*building, before);
    building.stock[stone] = 1;
    let draw = draw_structural_tools(&rules, &prices, building, &need, &zero, &locks).unwrap();
    assert_eq!(draw.pairs, need);
    assert_eq!((draw.opened[stone], draw.opened[wood]), (1, 1));
    assert_eq!(building.recipe_state.pantry_milli["stone"], 990);
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 990);
    building.stock[iron] = 1;
    let draw = draw_structural_tools(&rules, &prices, building, &need, &zero, &locks).unwrap();
    assert_eq!(draw.iron, need);
    assert_eq!(draw.pairs, R::default());
    assert_eq!(draw.opened[iron], 1);
    assert_eq!(building.recipe_state.pantry_milli["stone"], 990);
}

#[test]
fn ck499_place_upkeep_values_the_actual_tool_pair_and_shortfall() {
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
    let prices = place.prices_milli.clone();
    let book = crate::contracts::ContractBook::default();
    let mut short = place.clone();
    let missing = prepare_place_structural_upkeep(&rules, &mut short, &book, &prices).unwrap();
    let outcome = missing.outcomes[farm].as_ref().unwrap();
    assert_eq!(outcome.unmet, R::ONE);
    assert_eq!(outcome.iron, R::default());
    assert_eq!(outcome.makeshift, R::default());
    assert_eq!(short.buildings[farm].stock[wood], 1);
    place.buildings[farm].stock[stone] = 1;
    let paid = prepare_place_structural_upkeep(&rules, &mut place, &book, &prices).unwrap();
    let outcome = paid.outcomes[farm].as_ref().unwrap();
    assert_eq!(outcome.unmet, R::default());
    assert_eq!(outcome.makeshift, R::ONE);
    assert_eq!((paid.opened[stone], paid.opened[wood]), (1, 1));
    let mut abandoned = short;
    abandoned.buildings[farm].abandoned = true;
    abandoned.buildings[farm].stock[stone] = 1;
    let unpaid = prepare_place_structural_upkeep(&rules, &mut abandoned, &book, &prices).unwrap();
    assert_eq!(unpaid.outcomes[farm].as_ref().unwrap().unmet, R::ONE);
    assert_eq!(unpaid.opened[stone], 0);
    assert_eq!(abandoned.buildings[farm].stock[wood], 1);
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
    assert_eq!(factor, crate::switching::Fraction::ratio(3, 5));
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
fn ck499_nominal_tool_alternative_tie_prefers_iron_then_falls_back() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    let preferred = preferred_production_tool(&q(100, 1), &q(30, 1), &q(5, 1)).unwrap();
    assert_eq!(preferred, PreferredTool::Iron);
    let drawn =
        allocate_production_tools(&q(1, 1), &q(1, 4), &q(1, 1), &q(1, 1), preferred).unwrap();
    assert_eq!(drawn.iron, q(1, 4));
    assert_eq!(drawn.pairs, q(3, 4));
    assert_eq!(
        preferred_production_tool(&q(100, 1), &q(31, 1), &q(5, 1)).unwrap(),
        PreferredTool::Pairs
    );
    assert_eq!(
        preferred_production_tool(&q(100, 1), &q(29, 1), &q(5, 1)).unwrap(),
        PreferredTool::Iron
    );
}

#[test]
fn ck499_production_tools_draw_both_pair_ingredients_or_neither() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    let allocation =
        allocate_production_tools(&q(1, 1), &q(2, 5), &q(3, 10), &q(1, 5), PreferredTool::Iron)
            .unwrap();
    assert_eq!(
        (
            allocation.iron,
            allocation.pairs,
            allocation.missing,
            allocation.factor
        ),
        (q(2, 5), q(1, 5), q(2, 5), q(3, 4))
    );
    let no_wood =
        allocate_production_tools(&q(1, 1), &q(2, 5), &q(1, 1), &q(0, 1), PreferredTool::Pairs)
            .unwrap();
    assert_eq!(no_wood.pairs, q(0, 1));
    assert_eq!(no_wood.iron, q(2, 5));
    assert_eq!(no_wood.missing, q(3, 5));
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
