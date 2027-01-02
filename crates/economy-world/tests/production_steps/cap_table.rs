//! The kept caps of the replay beside caps reckoned anew.

use ck_economy_opening::fixtures::caps::{held, live};
use ck_economy_opening_replay::internal::CapTable;
use ck_economy_world::fixtures::replay::farm;
use ck_economy_world::fixtures::{good, shipped};

#[test]
fn condition_value_invalidates_warm_perishable_target() {
    // The shipped spoilage modifiers belong to storage buildings. Give a
    // brewing farm a grain input that keeps for less than a year even in good condition.
    let mut rules = shipped();
    let barley = good(&rules, "barley");
    rules.goods[barley].spoil_ppm = 10_000;
    rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap()
        .spoil_pm
        .goods
        .insert("barley".into(), 500);
    let mut building = farm(&rules, &[("brewing", 1)], "pasture");
    let table = CapTable::default();
    let old = held(&table, &rules, 0, &building, barley);
    assert_eq!(old, live(&rules, &building, barley));
    building.condition.value = 0;
    let expected = live(&rules, &building, barley);
    assert_ne!(old.0, expected.0);
    assert_eq!(held(&table, &rules, 0, &building, barley), expected);
}
