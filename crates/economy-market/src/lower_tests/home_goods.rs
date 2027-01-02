//! What a home gives out of its store and its accounts (CK-831).

use crate::swap::Exchange;

#[test]
fn what_a_home_supplies_to_its_workshops_leaves_its_accounts_alone() {
    let case = ck_economy_consumption::fixtures::home_stores::Case::new();
    let exchange = Exchange {
        rules: &case.rules,
        estate_locks: Some(&case.locks),
        accounts: false,
        kept: crate::food_plan::Kept::default(),
    };
    let mut place = case.place.clone();
    assert!(exchange.pay_source(&mut place, 0, 0, case.oats, 2).is_err());
    assert_eq!(place, case.place);
    exchange.pay_source(&mut place, 0, 0, case.oats, 1).unwrap();
    assert_eq!(case.left(&place), [0, 3, 4]);
}
