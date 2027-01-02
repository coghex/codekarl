//! Tests for stock capacity.

use crate::food_draw::draw_pop;
use crate::{receive_pop, total_state_stored_goods, volume_used};
use ck_economy::fixtures::{
    daily_accounting_fixture, reserve_test_building, reserve_test_pop, tiny_rules,
};
use ck_economy::internal::market::receive_building;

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
