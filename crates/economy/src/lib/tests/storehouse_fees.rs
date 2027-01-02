//! Tests for storehouse fees.

use super::*;

#[test]
fn stale_recorded_closing_rejects_a_larger_fee_debit() {
    let mut ledger = PlaceProductionLedger::new("fixture", 1, 0);
    ledger.stock_after[0] = 2;
    let error = record_stock_change(&mut ledger, &[3], &[0], "fee").unwrap_err();
    assert_eq!(error.entry, "ledger.stock");
    assert_eq!(ledger.stock_after, [2]);
}
