//! Tests for fuel storage.

use crate::fixtures::{flatten_pasture, good_at, shipped_production_fixture, shipped_rules};
use crate::live_caps::receive_storehouse;
use ck_economy::internal::production_tests::storage_capacity::empty_storehouse_accounts;

#[test]
fn storehouse_refuses_private_fuel_but_accepts_communal_upkeep_wood() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut building = shipped_production_fixture(&rules)
        .places
        .remove(0)
        .buildings
        .remove(0);
    // A storehouse has no production-method records; use real accounts.
    building.kind = "storehouse".into();
    building.level_records.clear();
    building.method_levels.clear();
    building.stock.fill(0);
    building.storehouse_accounts = Some(empty_storehouse_accounts(&rules, 1));
    let before = building.stock.clone();
    for id in ["hardwood", "peat"] {
        assert_eq!(
            receive_storehouse(&rules, &mut building, Some(0), good_at(&rules, id), 3).unwrap(),
            3
        );
        assert_eq!(building.stock, before);
    }
    let wood = good_at(&rules, "hardwood");
    assert_eq!(
        receive_storehouse(&rules, &mut building, None, wood, 1).unwrap(),
        0
    );
    assert_eq!(
        building.storehouse_accounts.as_ref().unwrap().communal[wood],
        1
    );
    assert_eq!(
        receive_storehouse(&rules, &mut building, None, good_at(&rules, "peat"), 1).unwrap(),
        1
    );
}
