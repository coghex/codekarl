//! Tests for construction.

use crate::live_caps::{building_good_cap, receive_building};
use crate::{EconomyState, fixtures, fixtures as swap_tests};
use ck_sim::Canonical;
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

#[test]
fn ck499_storehouse_maintenance_receipts_use_communal_account_without_group_volume() {
    let rules = fixtures::shipped();
    let mut place = fixtures::place(&rules, 1);
    let house = swap_tests::storehouse(&rules, &mut place);
    swap_tests::own(&mut place, house, 0, 1);
    let iron = fixtures::good(&rules, "iron_tools");
    let straw = fixtures::good(&rules, "straw");
    let oats = fixtures::good(&rules, "oats");
    swap_tests::account(&mut place, house, 0, oats, 4);
    let before = place.buildings[house]
        .storehouse_accounts
        .as_ref()
        .unwrap()
        .pops
        .clone();
    assert_eq!(
        receive_building(&rules, &mut place.buildings[house], iron, 1).unwrap(),
        0
    );
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.pops, before);
    assert_eq!(accounts.communal[iron], 1);
    assert_eq!(place.buildings[house].stock[iron], 1);
    assert_eq!(
        receive_building(&rules, &mut place.buildings[house], straw, 10).unwrap(),
        0
    );
    let prices = place.prices_milli.clone();
    let upkeep = ck_economy::building_condition::prepare_place_structural_upkeep(
        &rules,
        &mut place,
        &ck_economy::contracts::ContractBook::default(),
        &prices,
    )
    .unwrap();
    assert!(upkeep.opened[iron] > 0);
    assert!(upkeep.opened[straw] > 0);
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.pops, before);
    let saved = fixtures::world(vec![place]);
    let restored = EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
    assert_eq!(
        restored.places[0].buildings[house].storehouse_accounts,
        saved.places[0].buildings[house].storehouse_accounts
    );
}
