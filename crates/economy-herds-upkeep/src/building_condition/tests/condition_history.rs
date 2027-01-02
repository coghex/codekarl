//! Saved condition, monthly production value, and upkeep valuation.

use super::*;

#[test]
fn ck499_value_month_opens_without_inventing_a_month_and_closes_clip_first() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let date = |month, day| ck_sim::Date {
        year: 768,
        month,
        day,
        hour: 12,
    };
    let mut ring = ProductionValueRing::default();
    ring.begin_day(date(6, 1)).unwrap();
    assert!(ring.months.is_empty());
    ring.accrue(&R::from(50_000)).unwrap();
    let mut bytes = Vec::new();
    ck_sim::Canonical::encode(&ring, &mut bytes).unwrap();
    let mut ring =
        <ProductionValueRing as ck_sim::Canonical>::decode(&mut ck_sim::Reader::new(&bytes))
            .unwrap();
    ring.begin_day(date(7, 1)).unwrap();
    assert_eq!(ring.months, [50]);
    assert_eq!(ring.current_milli, R::ZERO);
    ring.begin_day(date(8, 1)).unwrap();
    assert_eq!(ring.months, [50, 0]);
}

#[test]
fn ck499_value_ring_floors_month_once_and_keeps_all_twelve_entries() {
    use ck_sim::exact_ratio::ExactRatio as R;
    use ck_sim::{Canonical, Reader};
    let mut ring = ProductionValueRing::default();
    assert_eq!(ring.annual_value(), None);
    ring.accrue(&R::from_signed(2001, 2)).unwrap();
    ring.accrue(&R::from_signed(1999, 2)).unwrap();
    ring.close_month().unwrap();
    assert_eq!(ring.months, [2]);
    assert_eq!(ring.annual_value(), Some(R::from(24)));
    for _ in 0..11 {
        ring.accrue(&R::from(1000)).unwrap();
        ring.close_month().unwrap();
    }
    let mut bytes = Vec::new();
    ring.encode(&mut bytes).unwrap();
    let mut loaded = ProductionValueRing::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(loaded.annual_value(), Some(R::from(13)));
    loaded.close_month().unwrap();
    assert_eq!(loaded.months.len(), 12);
    assert_eq!(loaded.annual_value(), Some(R::from(11)));
}

#[test]
fn ck499_saved_condition_keeps_exact_recovery_through_reload() {
    use ck_sim::exact_ratio::ExactRatio as R;
    use ck_sim::{Canonical, Reader};
    let z = R::ZERO;
    let third = R::from_signed(1, 3);
    let two_thirds = R::from_signed(2, 3);
    let mut state = StructuralCondition {
        value: 0,
        ..Default::default()
    };
    apply_month(&mut state, &z, &third, &two_thirds).unwrap();
    state
        .production_value
        .accrue(&R::from_signed(2001, 2))
        .unwrap();
    state
        .repair_reserve
        .entry(RepairSource::Building)
        .or_default()
        .insert(17, RepairReserveLot::new(3400, 600, 3).unwrap());
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = StructuralCondition::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(
        loaded.production_value.current_milli,
        R::from_signed(2001, 2)
    );
    assert_eq!(
        loaded.repair_reserve[&RepairSource::Building][&17].reserved_milli,
        3400
    );
    for _ in 0..2 {
        apply_month(&mut loaded, &z, &third, &two_thirds).unwrap();
    }
    assert_eq!(loaded.value, 1_400);
    assert_eq!(loaded.recovery_carry, z);
    let invalid = StructuralCondition {
        value: 0,
        fall_carry: third,
        ..Default::default()
    };
    assert!(invalid.encode(&mut Vec::new()).is_err());
}

#[test]
fn ck499_twelve_months_of_makeshift_recovery_survive_reload() {
    use ck_sim::exact_ratio::ExactRatio as R;
    use ck_sim::{Canonical, Reader};
    let zero = R::ZERO;
    let one = R::ONE;
    let mut state = StructuralCondition {
        value: 0,
        ..Default::default()
    };
    for _ in 0..5 {
        assert!(!apply_month(&mut state, &zero, &zero, &one).unwrap());
    }
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = StructuralCondition::decode(&mut Reader::new(&bytes)).unwrap();
    for _ in 0..7 {
        assert!(!apply_month(&mut loaded, &zero, &zero, &one).unwrap());
    }
    assert_eq!(loaded.value, 1_200);
    assert_eq!(loaded.recovery_carry, zero);
}

#[test]
fn ck499_structural_tool_reference_uses_the_cheaper_opening_alternative() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let rules = crate::fixtures::shipped();
    let iron = crate::fixtures::good(&rules, "iron_tools");
    let stone = crate::fixtures::good(&rules, "stone");
    let brush = crate::fixtures::good(&rules, "brushwood");
    let mut prices = vec![1_000_000; rules.goods.len()];
    prices[iron] = 5_000;
    prices[stone] = 1_000;
    prices[brush] = 2_000;
    assert_eq!(
        structural_tool_reference_price(&rules, &prices).unwrap(),
        R::from(3_000)
    );
    prices[iron] = 2_000;
    assert_eq!(
        structural_tool_reference_price(&rules, &prices).unwrap(),
        R::from(2_000)
    );
}

#[test]
fn ck499_upkeep_shortfall_weights_exact_class_values() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let mut value = UpkeepValue::default();
    let r = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    assert_eq!(value.unmet(), r(0, 1));
    value.add(&r(3, 2), &r(1, 2), &r(2, 1)).unwrap();
    value.add(&r(1, 2), &r(1, 2), &r(6, 1)).unwrap();
    assert_eq!(value.unmet(), r(1, 3));
    let before = value.clone();
    assert!(value.add(&r(1, 1), &r(2, 1), &r(1, 1)).is_err());
    assert_eq!(value, before);
}

#[test]
fn ck499_condition_changes_carry_exact_fractions_and_collapse_one_month_later() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let z = R::ZERO;
    let third = R::from_signed(1, 3);
    let two_thirds = R::from_signed(2, 3);
    let half = R::from_signed(1, 2);
    let loss = update_condition(50_000, &half, &z, &z, &z, &z).unwrap();
    assert_eq!(loss.condition, 48_800);
    let recovery = update_condition(1_000, &z, &third, &two_thirds, &z, &z).unwrap();
    assert_eq!(recovery.condition, 1_466);
    assert_eq!(recovery.recovery_carry, two_thirds);
    let next = update_condition(
        recovery.condition,
        &z,
        &third,
        &two_thirds,
        &recovery.fall_carry,
        &recovery.recovery_carry,
    )
    .unwrap();
    assert_eq!(next.condition, 1_933);
    assert_eq!(next.recovery_carry, third);
    let tiny_unmet = R::from_signed(1, 7);
    let first = update_condition(10_000, &tiny_unmet, &z, &z, &z, &z).unwrap();
    let second = update_condition(
        first.condition,
        &tiny_unmet,
        &z,
        &z,
        &first.fall_carry,
        &first.recovery_carry,
    )
    .unwrap();
    assert_eq!(second.condition, 9_315);
    assert_eq!(second.fall_carry, R::from_signed(5, 7));
    let first_zero = update_condition(1, &half, &z, &z, &third, &z).unwrap();
    assert_eq!(first_zero.condition, 0);
    assert_eq!(first_zero.fall_carry, z);
    assert!(!first_zero.collapse);
    assert!(update_condition(0, &half, &z, &z, &z, &z).unwrap().collapse);
    let full = update_condition(119_999, &z, &third, &two_thirds, &z, &third).unwrap();
    assert_eq!(full.condition, 120_000);
    assert_eq!(full.recovery_carry, z);
    assert!(update_condition(100, &z, &two_thirds, &two_thirds, &z, &z).is_err());
}

#[test]
fn ck499_condition_factor_and_storehouse_group_follow_thresholds() {
    use ck_sim::exact_ratio::ExactRatio;
    assert_eq!(
        condition_factor(30_000).unwrap(),
        ExactRatio::from_signed(1, 2)
    );
    assert_eq!(condition_factor(60_000).unwrap(), ExactRatio::ONE);
    assert_eq!(condition_factor(72_000).unwrap(), ExactRatio::ONE);
    assert_eq!(condition_factor(0).unwrap(), ExactRatio::ZERO);
    assert!(condition_factor(120_001).is_err());
    assert_eq!(collapsing_storehouse_group([2, 1, 0]), Some(0));
    assert_eq!(collapsing_storehouse_group([1, 1, 1]), Some(0));
    assert_eq!(collapsing_storehouse_group([0, 2, 2]), Some(1));
    assert_eq!(collapsing_storehouse_group([0, 0, 0]), None);
}
