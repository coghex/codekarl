//! Tests for food receipts.

use super::*;

#[test]
fn ck458_rules_require_a_food_with_kcal() {
    let mut rules = tiny_rules();
    for good in &mut rules.goods {
        good.kcal = 0;
    }
    let error = rules.validate("fixture").unwrap_err();
    assert_eq!(error.entry, "goods.food_reference");
}
