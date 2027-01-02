//! Recipe inputs, named stock debits, and protected reserves.

use crate::daily_stage::{consume_reserved_inputs, reserve_inputs};
use ck_economy::internal::production_tests::state_records;

#[test]
fn ck499_recipe_reservation_cannot_use_repair_backing() {
    let rules = crate::fixtures::rules();
    let good = crate::fixtures::good(&rules, "hardwood");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.stock[good] = 4;
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 600);
    building
        .condition
        .repair_reserve
        .entry(ck_economy::building_condition::RepairSource::Building)
        .or_default()
        .insert(
            u32::try_from(good).unwrap(),
            ck_economy::building_condition::RepairReserveLot::new(3400, 600, 4).unwrap(),
        );
    let holds = ck_economy::contracts::PlaceEstateLocks::snapshot(
        &place,
        &ck_economy::contracts::ContractBook::default(),
    )
    .unwrap();
    let locks = (0..rules.goods.len())
        .map(|i| {
            holds
                .building_good_split(farm, u32::try_from(i).unwrap())
                .unwrap()
        })
        .collect::<Vec<_>>();
    let view = holds.supply_view(&place, &rules).unwrap();
    assert_eq!(view.buildings[farm].stock[good], 1);
    assert!(view.buildings[farm].condition.repair_reserve.is_empty());
    assert!(
        !view.buildings[farm]
            .recipe_state
            .pantry_milli
            .contains_key("hardwood")
    );
    let mut debit = vec![0; rules.goods.len()];
    debit[good] = 1000;
    let reservation = reserve_inputs(&rules, &place.buildings[farm], &locks, &debit).unwrap();
    assert_eq!(
        (reservation.pantry_milli[good], reservation.stock[good]),
        (0, 1)
    );
    debit[good] = 1001;
    assert!(reserve_inputs(&rules, &place.buildings[farm], &locks, &debit).is_err());
}

#[test]
fn ck519_recipe_reservation_uses_pantry_then_unlocked_whole_stock() {
    let rules = crate::fixtures::rules();
    let wood = crate::fixtures::good(&rules, "hardwood");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.stock[wood] = 3;
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 300);
    let mut locks = vec![state_records::HoldSplit::default(); rules.goods.len()];
    locks[wood].old = 1;
    let mut debit = vec![0; rules.goods.len()];
    debit[wood] = 1_801;
    let reservation = reserve_inputs(&rules, building, &locks, &debit).unwrap();
    assert_eq!(
        (reservation.pantry_milli[wood], reservation.stock[wood]),
        (300, 2)
    );
    debit[wood] = 2_301;
    assert!(reserve_inputs(&rules, building, &locks, &debit).is_err());
    assert_eq!(building.stock[wood], 3);
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 300);
}

#[test]
fn ck519_processing_opens_the_reserved_old_and_make_after_receipts() {
    let rules = crate::fixtures::rules();
    let wood = crate::fixtures::good(&rules, "hardwood");
    let id = u32::try_from(wood).unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.stock[wood] = 3;
    building.monthly_make.insert(id, 1);
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 300);
    let mut estate = vec![state_records::HoldSplit::default(); rules.goods.len()];
    estate[wood].old = 1;
    let mut debit = vec![0; rules.goods.len()];
    debit[wood] = 1801;
    let reservation = reserve_inputs(&rules, building, &estate, &debit).unwrap();
    let mut splits = vec![state_records::HoldSplit::default(); rules.goods.len()];
    splits[wood] = state_records::split_hold(3, 1, 1, 0, 2).unwrap();
    building.stock[wood] += 1; // An old receipt, after the reservation.
    building.recipe_state.stock_spoilage.set(id, 1_200_000);
    building.recipe_state.pantry_spoilage.set(id, 150_000_000);
    let mut invalid = debit.clone();
    invalid[wood] += 1000;
    let before = building.clone();
    assert!(
        consume_reserved_inputs(&rules, building, &reservation, &splits, &estate, &invalid)
            .is_err()
    );
    assert_eq!(*building, before);
    consume_reserved_inputs(&rules, building, &reservation, &splits, &estate, &debit).unwrap();
    assert_eq!(building.stock[wood], 2);
    assert!(!building.monthly_make.contains_key(&id));
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 499);
    assert_eq!(building.recipe_state.stock_spoilage.get(id), 600_000);
    assert_eq!(building.recipe_state.pantry_spoilage.get(id), 162_717_392);
}
