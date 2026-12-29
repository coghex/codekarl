//! Building maintenance classes, stock and pantry draws, and prepaid carry.

use super::*;

#[test]
fn ck499_building_pair_draw_is_atomic_and_uses_open_pantry_first() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let stone = crate::fixtures::good(&rules, "stone");
    let wood = crate::fixtures::good(&rules, "hardwood");
    let building = &mut place.buildings[farm];
    building.stock[stone] = 1;
    building
        .recipe_state
        .stock_spoilage
        .set(u32::try_from(stone).unwrap(), 500_000);
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 990);
    building
        .recipe_state
        .pantry_spoilage
        .set(u32::try_from(wood).unwrap(), 990_000);
    let stone_part = BuildingMaintenanceIngredient {
        good_index: stone,
        good_id: "stone",
        needed_milli: 10,
        free_pantry_milli: 0,
        locks: crate::daily_production::HoldSplit::default(),
    };
    let wood_part = BuildingMaintenanceIngredient {
        good_index: wood,
        good_id: "hardwood",
        needed_milli: 10,
        free_pantry_milli: 990,
        locks: crate::daily_production::HoldSplit::default(),
    };
    let before = building.clone();
    let mut absent = building.clone();
    absent.stock[stone] = 0;
    absent
        .recipe_state
        .stock_spoilage
        .set(u32::try_from(stone).unwrap(), 0);
    let original_absent = absent.clone();
    assert!(
        draw_building_pair(&mut absent, stone_part, wood_part)
            .unwrap()
            .is_none()
    );
    assert_eq!(absent, original_absent);
    let draw = draw_building_pair(building, stone_part, wood_part)
        .unwrap()
        .unwrap();
    assert_eq!((draw[0].opened_units, draw[1].opened_units), (1, 0));
    assert_eq!(building.stock[stone], before.stock[stone] - 1);
    assert_eq!(building.recipe_state.pantry_milli["stone"], 990);
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 980);
    assert_eq!(
        building
            .recipe_state
            .pantry_spoilage
            .get(u32::try_from(stone).unwrap()),
        495_000_000
    );
    assert_eq!(
        building
            .recipe_state
            .pantry_spoilage
            .get(u32::try_from(wood).unwrap()),
        980_000
    );
}

#[test]
fn ck499_straw_upkeep_ceil_carries_prepaid_excess_across_reload() {
    use ck_sim::exact_ratio::ExactRatio as R;
    use ck_sim::{Canonical, Reader};
    let requirement = R::from_signed(142_000, 75);
    let mut carry = UpkeepPrepaid::default();
    assert_eq!(carry.post(&requirement).unwrap(), 1894);
    assert_eq!(carry.0, R::from_signed(2, 3));
    let mut bytes = Vec::new();
    carry.encode(&mut bytes).unwrap();
    let mut carry = UpkeepPrepaid::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(carry.post(&requirement).unwrap(), 1893);
    assert_eq!(carry.0, R::from_signed(1, 3));
    assert_eq!(carry.post(&requirement).unwrap(), 1893);
    assert_eq!(carry.0, R::ZERO);
}

#[test]
fn ck499_place_materials_roll_back_when_a_later_building_is_invalid() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let bad = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].units = 5;
    crate::swap_tests::own(&mut place, farm, 0, 1);
    let straw = crate::fixtures::good(&rules, "straw");
    place.buildings[farm].stock[straw] = 2;
    place.buildings[bad].kind = "invalid fixture".into();
    let before = place.clone();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let book = crate::contracts::ContractBook::default();
    assert!(draw_place_structural_materials(&rules, &mut place, &book, &prices).is_err());
    assert_eq!(place, before);
}

#[test]
fn ck499_place_materials_draw_per_building_and_name_opened_units() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let empty = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    for index in [farm, empty] {
        place.buildings[index].units = 5;
        crate::swap_tests::own(&mut place, index, 0, 1);
    }
    let straw = crate::fixtures::good(&rules, "straw");
    place.buildings[farm].stock[straw] = 2;
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let book = crate::contracts::ContractBook::default();
    let outcome = draw_place_structural_materials(&rules, &mut place, &book, &prices).unwrap();
    assert_eq!(outcome.opened[straw], 2);
    assert_eq!(place.buildings[farm].stock[straw], 0);
    assert!(outcome.values[farm].unmet() < ck_sim::exact_ratio::ExactRatio::ONE);
    assert_eq!(
        outcome.values[empty].unmet(),
        ck_sim::exact_ratio::ExactRatio::ONE
    );
}

#[test]
fn ck499_structural_materials_value_unmet_needs_at_opening_prices() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let straw = crate::fixtures::good(&rules, "straw");
    let wood = crate::fixtures::good(&rules, "hardwood");
    place.buildings[farm].stock[straw] = 1;
    let mut prices = rules
        .goods
        .iter()
        .map(|item| item.base_price * 1000)
        .collect::<Vec<_>>();
    prices[straw] = 2000;
    prices[wood] = 4000;
    prices[crate::fixtures::good(&rules, "brushwood")] = 5000;
    let needs = [("straw".into(), R::ONE), ("wood".into(), R::ONE)];
    let holds = vec![0; rules.goods.len()];
    let locks = vec![crate::daily_production::HoldSplit::default(); rules.goods.len()];
    let draw = draw_building_structural_materials(
        &rules,
        &prices,
        &mut place.buildings[farm],
        &needs,
        &holds,
        &locks,
    )
    .unwrap();
    assert_eq!(draw.opened[straw], 1);
    assert_eq!(draw.value.unmet(), R::from_signed(1000, 2667));
}

#[test]
fn ck499_wattle_wood_upkeep_uses_faggots_without_changing_ordinary_supply() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let brush = crate::fixtures::good(&rules, "brushwood");
    assert_eq!(rules.goods[brush].category_supplied("wood", 1), 0);
    assert_eq!(
        building_class_supply(&rules, &rules.goods[brush], "wood"),
        1000
    );
    let need = rules
        .building_cost("farm", crate::BuildingForm::WattleClay)
        .unwrap()
        .monthly_upkeep("wattle_clay", 5)
        .unwrap()["wood"]
        .clone();
    let stock = u64::try_from(need.ceil().to_integer()).unwrap();
    place.buildings[farm].stock[brush] = stock;
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let holds = vec![0; rules.goods.len()];
    let locks = vec![crate::daily_production::HoldSplit::default(); rules.goods.len()];
    let draw = draw_building_structural_class(
        &rules,
        &prices,
        &mut place.buildings[farm],
        "wood",
        &need,
        &holds,
        &locks,
    )
    .unwrap();
    assert_eq!(draw.supplied, need);
    assert_eq!(draw.opened[brush], stock);
    assert_eq!(place.buildings[farm].stock[brush], 0);
    assert!(draw.supplied > R::ZERO);
}

/// A load weighs 50 kg and a faggot 15, so for walls and tools a load counts as three and a third faggots (CK-825).
#[test]
fn ck825_a_load_of_hardwood_counts_by_its_weight_for_walls_alone() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let rules = crate::fixtures::shipped();
    let brush = crate::fixtures::good(&rules, "brushwood");
    let wood = crate::fixtures::good(&rules, "hardwood");
    let supply = |good: usize| building_class_supply(&rules, &rules.goods[good], "wood");
    assert_eq!((supply(brush), supply(wood)), (1000, 3334));
    let ordinary = |good: usize| rules.goods[good].category_supplied("wood", 1);
    assert_eq!((ordinary(brush), ordinary(wood)), (0, 1000));

    // The cheaper good for its weight goes first.
    let mut prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let ranked = |prices: &[u64]| building_class_ranking(&rules, prices, "wood").unwrap();
    assert_eq!(ranked(&prices), [brush, wood]);
    prices[wood] = 6000;
    assert_eq!(ranked(&prices), [wood, brush]);

    // A quarter of a faggot takes 75 thousandths of a load, and a load held for something else none.
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].stock[wood] = 1;
    let need = R::from_signed(1, 4);
    let holds = vec![0; rules.goods.len()];
    let mut locks = vec![crate::daily_production::HoldSplit::default(); rules.goods.len()];
    for (held, supplied, pantry) in [(1, R::ZERO, None), (0, need.clone(), Some(925))] {
        locks[wood].old = held;
        let building = &mut place.buildings[farm];
        let draw = draw_building_structural_class(
            &rules, &prices, building, "wood", &need, &holds, &locks,
        )
        .unwrap();
        assert_eq!(draw.supplied, supplied);
        assert_eq!(building.stock[wood], held);
        assert_eq!(
            building.recipe_state.pantry_milli.get("hardwood").copied(),
            pantry
        );
    }
}

#[test]
fn ck499_building_classes_include_untagged_goods_and_refuse_overlap() {
    let mut rules = crate::fixtures::shipped();
    for name in ["cut_stone", "lime"] {
        let good = crate::fixtures::good(&rules, name);
        assert_eq!(rules.goods[good].category_supplied(name, 1), 0);
        assert_eq!(
            building_class_supply(&rules, &rules.goods[good], name),
            1000
        );
    }
    let brush = crate::fixtures::good(&rules, "brushwood");
    rules.goods[brush].tags.push("stone".into());
    let error = rules.validate("fixture").unwrap_err();
    assert!(error.entry.contains("brushwood"), "{error:?}");
    assert!(
        error.problem.contains("wood") && error.problem.contains("stone"),
        "{error:?}"
    );
}

#[test]
fn ck499_structural_pair_is_atomic_with_fractional_carries() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let wood = crate::fixtures::good(&rules, "hardwood");
    let stone = crate::fixtures::good(&rules, "stone");
    place.buildings[farm].stock[wood] = 1;
    let item = |index, id| BuildingMaintenanceIngredient {
        good_index: index,
        good_id: id,
        needed_milli: 0,
        free_pantry_milli: 0,
        locks: crate::daily_production::HoldSplit::default(),
    };
    let need = R::from_signed(31, 3);
    let before = place.buildings[farm].clone();
    assert!(
        draw_building_structural_pair(
            &mut place.buildings[farm],
            item(wood, "hardwood"),
            &need,
            item(stone, "stone"),
            &need
        )
        .unwrap()
        .is_none()
    );
    assert_eq!(place.buildings[farm], before);
    place.buildings[farm].stock[stone] = 1;
    let paid = draw_building_structural_pair(
        &mut place.buildings[farm],
        item(wood, "hardwood"),
        &need,
        item(stone, "stone"),
        &need,
    )
    .unwrap()
    .unwrap();
    assert_eq!(paid[0].supplied_milli, need);
    assert_eq!(paid[1].supplied_milli, need);
    assert_eq!(place.buildings[farm].stock[wood], 0);
    assert_eq!(place.buildings[farm].stock[stone], 0);
    assert_eq!(
        place.buildings[farm].condition.upkeep_prepaid[&(u32::try_from(wood).unwrap())].0,
        R::from_signed(2, 3)
    );
    assert_eq!(
        place.buildings[farm].condition.upkeep_prepaid[&(u32::try_from(stone).unwrap())].0,
        R::from_signed(2, 3)
    );
}

#[test]
fn ck499_structural_class_uses_price_ranking_and_respects_held_stock() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let good = crate::fixtures::good(&rules, "straw");
    place.buildings[farm].stock[good] = 3;
    let prices = rules
        .goods
        .iter()
        .map(|item| item.base_price * 1000)
        .collect::<Vec<_>>();
    let pantry_holds = vec![0; rules.goods.len()];
    let mut locks = vec![crate::daily_production::HoldSplit::default(); rules.goods.len()];
    locks[good].old = 1;
    let need = R::from_signed(142, 75);
    let first = draw_building_structural_class(
        &rules,
        &prices,
        &mut place.buildings[farm],
        "straw",
        &need,
        &pantry_holds,
        &locks,
    )
    .unwrap();
    assert_eq!(first.supplied, need);
    assert_eq!(first.opened[good], 2);
    assert_eq!(place.buildings[farm].stock[good], 1);
    let second = draw_building_structural_class(
        &rules,
        &prices,
        &mut place.buildings[farm],
        "straw",
        &need,
        &pantry_holds,
        &locks,
    )
    .unwrap();
    assert_eq!(second.supplied, R::from_signed(8, 75));
    assert_eq!(second.opened[good], 0);
    assert_eq!(place.buildings[farm].stock[good], 1);
}

#[test]
fn ck499_structural_draw_carries_rounding_and_reports_only_paid_need() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let good = crate::fixtures::good(&rules, "straw");
    place.buildings[farm].stock[good] = 2;
    let need = R::from_signed(142_000, 75);
    let item = |pantry| BuildingMaintenanceIngredient {
        good_index: good,
        good_id: "straw",
        needed_milli: 0,
        free_pantry_milli: pantry,
        locks: crate::daily_production::HoldSplit::default(),
    };
    let first =
        draw_building_structural_upkeep(&mut place.buildings[farm], item(0), &need).unwrap();
    assert_eq!(first.supplied_milli, need);
    assert_eq!(first.opened_units, 2);
    assert_eq!(
        place.buildings[farm].recipe_state.pantry_milli["straw"],
        106
    );
    let second =
        draw_building_structural_upkeep(&mut place.buildings[farm], item(106), &need).unwrap();
    assert_eq!(second.supplied_milli, R::from_signed(320, 3));
    assert_eq!(second.opened_units, 0);
    assert!(
        !place.buildings[farm]
            .condition
            .upkeep_prepaid
            .contains_key(&(u32::try_from(good).unwrap()))
    );
}

#[test]
fn ck499_unpaid_upkeep_never_creates_prepaid_credit_or_debt() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let need = R::from_signed(142_000, 75);
    let mut carry = UpkeepPrepaid::default();
    carry.settle(&need, 1000).unwrap();
    assert_eq!(carry.0, R::ZERO);
    let mut preview = carry.clone();
    assert_eq!(preview.post(&need).unwrap(), 1894);
    carry.settle(&need, 1894).unwrap();
    assert_eq!(carry.0, R::from_signed(2, 3));
    let before = carry.clone();
    assert!(carry.settle(&need, 1895).is_err());
    assert_eq!(carry, before);
}
