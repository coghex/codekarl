//! Stacks that stand outside a store.

use crate::fixtures::{reserve_test_building, reserve_test_pop, tiny_rules};
use crate::live_caps::receive_building;
use ck_economy::internal::consumption::{receive_pop, volume_used};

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
