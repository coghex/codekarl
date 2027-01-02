//! Loan dates, repeats, and fractional instalments.

use super::*;

#[test]
fn monthly_first_due_respects_one_month_and_year_end() {
    assert_eq!(first_monthly_due(date(768, 11, 1)), Some(date(768, 12, 1)));
    assert_eq!(first_monthly_due(date(768, 11, 9)), Some(date(769, 1, 1)));
    assert_eq!(next_monthly_due(date(768, 12, 1)), Some(date(769, 1, 1)));
    assert_eq!(first_monthly_due(date(9999, 12, 1)), None);
    assert_eq!(first_monthly_due(date(768, 2, 30)), None);
}

#[test]
fn interest_carry_survives_reload_and_rounds_only_at_the_end() {
    let mut carry = TermCarry::default();
    let mut paid = 0;
    for _ in 0..6 {
        paid += carry.accrue(10_000_000, 10, false).unwrap();
    }
    carry = TermCarry::from_bytes(&carry.to_bytes().unwrap()).unwrap();
    for period in 6..12 {
        paid += carry.accrue(10_000_000, 10, period == 11).unwrap();
    }
    assert_eq!(paid, 1);
    assert_eq!(carry, TermCarry::default());
    let mut half = TermCarry::default();
    assert_eq!(half.accrue(1_000_000, 500, true), Some(1));
    assert!(TermCarry::from_bytes(&1_000_000_000_u32.to_le_bytes()).is_err());
}

#[test]
fn opening_loan_replay_preserves_the_next_due_and_carry() {
    let mut schedule = Schedule::new(date(768, 4, 1), Period::Monthly, Some(12)).unwrap();
    let mut carry = TermCarry::default();
    let mut deemed_paid = 0;
    for month in 5..=10 {
        assert_eq!(schedule.take_due(date(768, month, 1)), Ok(Some(false)));
        deemed_paid += carry.accrue(40_000_000, 10, false).unwrap();
    }
    assert_eq!(deemed_paid, 2);
    assert_eq!(carry.remainder_billionths, 400_000_000);
    schedule = Schedule::from_bytes(&schedule.to_bytes().unwrap()).unwrap();
    carry = TermCarry::from_bytes(&carry.to_bytes().unwrap()).unwrap();
    assert_eq!(schedule.take_due(date(768, 11, 1)), Ok(Some(false)));
    assert_eq!(carry.accrue(40_000_000, 10, false), Some(0));
    assert_eq!(carry.remainder_billionths, 800_000_000);
    assert_eq!(schedule.take_due(date(768, 12, 1)), Ok(Some(false)));
    assert_eq!(carry.accrue(40_000_000, 10, false), Some(1));
    assert_eq!(carry.remainder_billionths, 200_000_000);
}

#[test]
fn fractional_base_carries_in_billionths_without_early_payment() {
    let mut carry = TermCarry::default();
    for _ in 0..150 {
        assert_eq!(carry.accrue(333_333, 20, false), Some(0));
    }
    assert_eq!(carry.remainder_billionths, 999_999_000);
    assert_eq!(carry.accrue(333_333, 20, false), Some(1));
    let mut delayed = TermCarry::default();
    for _ in 0..3 {
        assert_eq!(delayed.accrue(33_333_333, 10, false), Some(0));
    }
    assert_eq!(delayed.accrue(33_333_333, 10, false), Some(1));
}
