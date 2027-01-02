//! Forecast, payer selection, and allocation of scarce stock.

use super::*;

#[test]
fn a_fractional_tool_shortfall_orders_a_whole_load() {
    let rules = rules();
    let wood = rules
        .goods
        .iter()
        .position(|good| good.id == "iron_tools")
        .unwrap();
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let input = class("tools", q(1, 10)).input;
    assert_eq!(
        order(&rules, &prices, &input, &q(1, 10)).unwrap(),
        Some((wood, 1))
    );
    assert_eq!(order(&rules, &prices, &input, &q(0, 1)).unwrap(), None);
}

#[test]
fn a_building_row_has_one_owner_selected_by_remaining_budget() {
    assert_eq!(choose_payer(&[500, 500, 0], &[5, 5, 100]).unwrap(), Some(0));
    assert_eq!(
        choose_payer(&[500, 500, 0], &[5, 12, 100]).unwrap(),
        Some(1)
    );
    assert_eq!(choose_payer(&[0, 0], &[10, 10]).unwrap(), None);
    assert!(choose_payer(&[1], &[]).is_err());
}

#[test]
fn forecast_charges_exhausted_substitutes_and_not_opened_pantry_twice() {
    let rules = rules();
    let hemp = rules
        .goods
        .iter()
        .position(|good| good.id == "hemp")
        .unwrap();
    let linen = rules
        .goods
        .iter()
        .position(|good| good.id == "linen")
        .unwrap();
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let mut stock = vec![0; rules.goods.len()];
    let mut pantry = vec![q(0, 1); rules.goods.len()];
    stock[hemp] = 1;
    stock[linen] = 1;
    let (drawn, cost) = forecast_draw(
        &rules,
        &prices,
        &mut stock,
        &mut pantry,
        "cordage",
        &BTreeMap::new(),
        &q(2, 1),
    )
    .unwrap();
    assert_eq!(
        (drawn[hemp].clone(), drawn[linen].clone(), cost),
        (q(1, 1), q(1, 1), 325)
    );
    stock[hemp] = 1;
    let (_, first) = forecast_draw(
        &rules,
        &prices,
        &mut stock,
        &mut pantry,
        "cordage",
        &BTreeMap::new(),
        &q(1, 10),
    )
    .unwrap();
    let (_, second) = forecast_draw(
        &rules,
        &prices,
        &mut stock,
        &mut pantry,
        "cordage",
        &BTreeMap::new(),
        &q(1, 10),
    )
    .unwrap();
    assert_eq!((first, second), (50, 0));
    pantry[hemp] = q(9996, 10000);
    stock[hemp] = 1;
    let (_, rounded_cost) = forecast_draw(
        &rules,
        &prices,
        &mut stock,
        &mut pantry,
        "cordage",
        &BTreeMap::new(),
        &q(9991, 10000),
    )
    .unwrap();
    assert_eq!(rounded_cost, 50);
}

#[test]
fn a_paused_butter_level_keeps_full_staffing_annual_targets() {
    let mut rules = rules();
    crate::fixtures::flatten_pasture(&mut rules);
    let mut state = crate::fixtures::shipped_production_fixture(&rules);
    let definition = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let butter = definition
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let building = &mut state.places[0].buildings[0];
    building.level_records[0].method = u32::try_from(butter).unwrap();
    building.level_records[0].paused = true;
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let targets = annual_targets(&rules, definition, building, 769, &prices).unwrap();
    let target = |class: &str| {
        targets
            .iter()
            .find(|purpose| matches!(&purpose.input, Input::Class { id, .. } if id == class))
            .unwrap()
            .target
            .clone()
    };
    assert_eq!(target("milk"), q(45625, 4));
    assert_eq!(target("salt"), q(1825, 4) / q(8, 5));
    // CK-499 §3.3 adds 0.12 tools a year for the standing level.
    assert_eq!(target("tools"), q(11, 50));
    assert_eq!(target("container"), q(73, 16));
}

#[test]
fn a_load_is_reserved_once_even_if_the_target_needs_only_part() {
    let rules = rules();
    let wood = rules
        .goods
        .iter()
        .position(|good| good.id == "hardwood")
        .unwrap();
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let mut stock = vec![0; rules.goods.len()];
    let mut pantry = vec![q(0, 1); rules.goods.len()];
    stock[wood] = 2;
    let assigned = assign(
        &rules,
        &prices,
        &mut stock,
        &mut pantry,
        &[
            class("fuel", q(1, 2)),
            class("fuel", q(1, 1)),
            class("tools", q(1, 1)),
        ],
    )
    .unwrap();
    assert_eq!(
        (
            assigned[0].stock[wood],
            assigned[1].stock[wood],
            assigned[2].stock[wood]
        ),
        (1, 1, 0)
    );
    assert_eq!(assigned[2].shortfall, q(1, 1));
}

#[test]
fn recipe_input_claims_stock_before_tools_without_a_fuel_reserve() {
    let mut rules = rules();
    generic_test_wood_tool(&mut rules);
    crate::fixtures::flatten_pasture(&mut rules);
    let mut state = crate::fixtures::shipped_production_fixture(&rules);
    let wood = rules
        .goods
        .iter()
        .position(|good| good.id == "hardwood")
        .unwrap();
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let building = &mut state.places[0].buildings[0];
    building.stock.fill(0);
    building.stock[wood] = 1;
    let result = plan_stock(
        &rules,
        building,
        &prices,
        &[class("fuel", q(1, 1)), class("tools", q(1, 1))],
    )
    .unwrap();
    assert_eq!((result.protected[wood], result.wants[wood]), (1, 1));
}

#[test]
fn direct_milk_is_not_also_reserved_for_butter() {
    let rules = rules();
    let cow = rules
        .goods
        .iter()
        .position(|good| good.id == "cow_milk")
        .unwrap();
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let mut stock = vec![0; rules.goods.len()];
    let mut pantry = vec![q(0, 1); rules.goods.len()];
    stock[cow] = 1;
    let assigned = assign(
        &rules,
        &prices,
        &mut stock,
        &mut pantry,
        &[
            Purpose {
                input: Input::Good(cow),
                target: q(1, 1),
                daily_use: None,
                backed: BTreeMap::new(),
                makes: Vec::new(),
            },
            class("milk", q(1, 1)),
        ],
    )
    .unwrap();
    assert_eq!(assigned[0].stock[cow], 1);
    assert_eq!(assigned[1].shortfall, q(1, 1));
}
