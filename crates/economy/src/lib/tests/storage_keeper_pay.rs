//! Tests for storage keeper pay.

use super::*;

#[test]
fn shipped_keeper_debt_is_forced_open_ended_and_not_tradable() {
    let rules = shipped_rules();
    let debt = rules
        .contract_kinds
        .iter()
        .find(|kind| kind.id == "debt")
        .unwrap();
    assert_eq!(debt.sides, ["creditor", "debtor"]);
    assert_eq!(debt.seeking_rule, "never");
    assert!(debt.active_limits.is_empty() && debt.new_limits.is_empty());
    assert_eq!(debt.range_m, None);
    assert_eq!(debt.breakable_sides, [false, false]);
    assert_eq!(debt.tradable_sides, [false, false]);
    assert_eq!(debt.duration_periods, None);
    assert!(debt.allow_open_ended);
    assert_eq!(debt.rate_pm, 0);
}
