//! Households with tallow for light and heat (CK-724, CK-728).

#![expect(
    clippy::unwrap_used,
    reason = "test fixtures: a failure to build one is a failing test"
)]

use crate::fixtures::meals::daily_consumption::run_daily_consumption_with_ledger;
use ck_economy::{DailyConsumptionLedger, EconomyState, Rules};
use ck_sim::Date;

pub fn noon(rules: &Rules, state: &mut EconomyState) -> DailyConsumptionLedger {
    let noon = Date {
        year: 768,
        month: 1,
        day: 2,
        hour: 12,
    };
    run_daily_consumption_with_ledger(rules, state, noon)
        .unwrap()
        .1
}
