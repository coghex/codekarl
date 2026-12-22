//! Monthly leave allowance and fractional carry.

#[test]
fn fractional_allowance_accumulates_without_banking_whole_people() {
    let mut carry = 0;
    assert_eq!(crate::accrue_leave(10, 0, 50, &mut carry).unwrap(), 0);
    assert_eq!(carry, 500);
    assert_eq!(crate::accrue_leave(10, 0, 50, &mut carry).unwrap(), 1);
    assert_eq!(carry, 0);
    assert_eq!(crate::accrue_leave(10, 0, 50, &mut carry).unwrap(), 0);
    assert_eq!(carry, 500);
}

#[test]
fn leave_uses_home_workers_and_retains_only_the_fraction() {
    let mut carry = 0;
    assert_eq!(crate::accrue_leave(19, 0, 50, &mut carry).unwrap(), 0);
    assert_eq!(carry, 950);
    assert_eq!(crate::accrue_leave(19, 0, 50, &mut carry).unwrap(), 1);
    assert_eq!(carry, 900);
    assert_eq!(crate::accrue_leave(19, 0, 50, &mut carry).unwrap(), 1);
    assert_eq!(carry, 850);
    carry = 0;
    assert_eq!(crate::accrue_leave(20, 0, 50, &mut carry).unwrap(), 1);
    assert_eq!(carry, 0);
    assert_eq!(crate::accrue_leave(20, 10, 50, &mut carry).unwrap(), 0);
    assert_eq!(carry, 500);
}
