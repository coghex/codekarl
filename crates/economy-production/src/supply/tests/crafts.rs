//! CK-813: a workshop asks for the material that leaves the most for a day's work.

use super::*;
use crate::swap_tests::{add_building, good};

/// A farm that only weaves or only tans, at base prices, holding this.
fn craft(rules: &Rules, method: &str, held: &[(&str, u64)]) -> (crate::PlaceState, usize) {
    let mut place = crate::swap_tests::place(rules, 1);
    place.supply_year = 769;
    let farm = add_building(rules, &mut place, "farm", 1);
    let mut kinds = rules.buildings.iter();
    let kind = kinds.find(|kind| kind.id == "farm").unwrap();
    let method = kind.methods.iter().position(|item| item.id == method);
    place.buildings[farm].method_levels[method.unwrap()] = 1;
    crate::fixtures::sync_levels(rules, &mut place.buildings[farm]);
    for &(id, units) in held {
        place.buildings[farm].stock[good(rules, id)] = units;
    }
    for (price, item) in place.prices_milli.iter_mut().zip(&rules.goods) {
        *price = item.base_price * 1000;
    }
    (place, farm)
}

/// What the workshop asks for of these goods, the fresh plan and the remembered one being the same.
fn asked<const N: usize>(
    rules: &Rules,
    (place, farm): &(crate::PlaceState, usize),
    ids: [&str; N],
) -> [u64; N] {
    let prices = &place.prices_milli;
    let kept = cached_plan(rules, place, *farm, prices, "test").unwrap();
    let building = &place.buildings[*farm];
    let fresh = plan_order_view_with_reserve(rules, building, building, 769, prices);
    assert_eq!(kept.wants, fresh.unwrap().wants);
    ids.map(|id| kept.wants[good(rules, id)])
}

const YARNS: [&str; 3] = ["wool", "flax", "hemp"];
const SKINS: [&str; 2] = ["hides", "sheepskins"];

#[test]
fn ck813_an_empty_workshop_asks_for_what_leaves_the_most() {
    let rules = rules();
    // 365 days of work are 37.76 pounds of wool or 182.5 hides.
    let weaver = craft(&rules, "weaving", &[]);
    assert_eq!(asked(&rules, &weaver, YARNS), [38, 0, 0]);
    let tanner = craft(&rules, "tanning", &[]);
    assert_eq!(asked(&rules, &tanner, SKINS), [183, 0]);
    // The four skins in store are two days of the year.
    let tanner = craft(&rules, "tanning", &[("sheepskins", 4)]);
    assert_eq!(asked(&rules, &tanner, SKINS), [182, 0]);
    // A full year of skins leaves nothing to ask for.
    let tanner = craft(&rules, "tanning", &[("sheepskins", 730)]);
    assert_eq!(asked(&rules, &tanner, SKINS), [0, 0]);
}

#[test]
fn ck813_the_price_of_the_product_decides_even_at_a_loss() {
    let rules = rules();
    for (leather, expected) in [(25, [183, 0]), (20, [0, 730]), (19, [0, 730])] {
        let mut tanner = craft(&rules, "tanning", &[]);
        tanner.0.prices_milli[good(&rules, "leather")] = leather * 1000;
        assert_eq!(asked(&rules, &tanner, SKINS), expected, "{leather}");
    }
}

#[test]
fn ck813_the_alternatives_are_one_need_in_days_of_work() {
    let rules = rules();
    let (place, farm) = craft(&rules, "tanning", &[("sheepskins", 4)]);
    let plan = cached_plan(&rules, &place, farm, &place.prices_milli, "test").unwrap();
    let [choice] = plan.choices.as_slice() else {
        panic!("one choice");
    };
    assert_eq!(choice.need, q(363, 1));
    let members = choice.members.iter();
    let members: Vec<_> = members
        .map(|m| (m.good, m.supply.clone(), m.wanted))
        .collect();
    let [hides, skins] = SKINS.map(|id| good(&rules, id));
    assert_eq!(members, [(hides, q(2, 1), 182), (skins, q(1, 2), 0)]);
    let (place, farm) = craft(&rules, "weaving", &[]);
    let plan = cached_plan(&rules, &place, farm, &place.prices_milli, "test").unwrap();
    let members = plan.choices[0].members.iter();
    let members: Vec<_> = members.map(|m| (m.good, m.supply.clone())).collect();
    let [wool, flax, hemp] = YARNS.map(|id| good(&rules, id));
    let days = [q(29, 3), q(81_175, 4000), q(187, 10)];
    let [of_wool, of_flax, of_hemp] = days;
    assert_eq!(members, [(wool, of_wool), (flax, of_flax), (hemp, of_hemp)]);
    // Each material is ordered for what is made of it, and the order stands in the choice alone (CK-789).
    let makes = plan.choices[0].members.iter();
    let makes: Vec<_> = makes.map(|m| m.makes.clone()).collect();
    let [cloth, linen] = ["woollen_cloth", "linen"].map(|id| good(&rules, id));
    assert_eq!(makes, [[cloth], [linen], [linen]]);
    assert!(plan.lots.is_empty());
}

#[test]
fn ck813_recipes_with_more_than_one_input_and_goods_that_spoil_are_no_choice() {
    let (rules, place, farm, prices) = cheese_plan_fixture();
    let cheese = cached_plan(&rules, &place, farm, &prices, "fixture").unwrap();
    assert!(cheese.choices.is_empty());
    let mut rules = rules;
    let skins = good(&rules, "sheepskins");
    rules.goods[skins].spoil_ppm = 70_000;
    let rules = rules.clone();
    let (place, farm) = craft(&rules, "tanning", &[]);
    let plan = cached_plan(&rules, &place, farm, &place.prices_milli, "test").unwrap();
    assert!(plan.choices.is_empty());
    // Without a choice the order is an ordinary lot of its recipe.
    let [hides, leather] = ["hides", "leather"].map(|id| good(&rules, id));
    let lots = plan.lots.iter();
    let lots: Vec<_> = lots
        .map(|lot| (lot.good, lot.units, lot.makes.clone()))
        .collect();
    assert_eq!(lots, [(hides, plan.wants[hides], vec![leather])]);
}
