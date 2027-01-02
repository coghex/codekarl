//! Tests for construction.

use crate::live_caps::{building_good_cap, receive_building};
use crate::{fixtures, fixtures as swap_tests};
use std::collections::BTreeMap;

#[test]
fn ck499_maintenance_cap_includes_upkeep_and_outstanding_repair() {
    let rules = fixtures::shipped();
    let mut place = fixtures::place(&rules, 1);
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
    let straw = fixtures::good(&rules, "straw");
    place.buildings[farm].units = 5;
    place.buildings[farm].condition.repair_intent =
        Some(ck_economy::building_condition::RepairIntent {
            target: 120_000,
            remaining_materials: BTreeMap::from([(
                "straw".into(),
                ck_economy::building_condition::RepairAmount(
                    ck_sim::exact_ratio::ExactRatio::from(12),
                ),
            )]),
            plan: None,
        });
    assert_eq!(
        building_good_cap(&rules, &place.buildings[farm], straw).unwrap(),
        35
    );
    assert_eq!(
        receive_building(&rules, &mut place.buildings[farm], straw, 36).unwrap(),
        1
    );
    assert_eq!(place.buildings[farm].stock[straw], 35);
}
