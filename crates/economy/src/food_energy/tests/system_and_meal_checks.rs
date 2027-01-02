//! Tests for burn, weight, stores, single meals, salt credit, history, and rules data.

use super::*;

/// Runs the shared expired-bucket history replacement and roundtrip check.
#[expect(
    clippy::unwrap_used,
    reason = "test-fixture check shared via test-fixtures"
)]
pub(crate) fn history_replaces_one_expired_bucket_and_roundtrips() {
    let mut history = FoodHistory::seeded(1200);
    history.advance_month();
    assert!(history.receive(250));
    assert_eq!(history.expected_kcal(), 1350);
    assert_eq!(
        history.forecast_months()[0],
        100,
        "current receipts do not erase last year's same month"
    );
    let mut bytes = Vec::new();
    history.encode(&mut bytes).unwrap();
    let mut copy = FoodHistory::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
    assert_eq!(copy.forecast_months(), history.forecast_months());
    for _ in 0..11 {
        copy.advance_month();
    }
    assert_eq!(copy.expected_kcal(), 250);
    copy.advance_month();
    assert_eq!(copy.expected_kcal(), 0);
}

/// Runs the shared removed hunger/necessities field refusal check.
#[expect(
    clippy::unwrap_used,
    reason = "test-fixture check shared via test-fixtures"
)]
pub(crate) fn food_data_refuses_the_removed_hunger_and_necessities_fields() {
    let source = include_str!("../../../../../assets/game/economy.toml");
    let old_hunger = source.replacen("id=\"oats\"", "id=\"oats\"\nhunger_centi=1", 1);
    assert!(toml::from_str::<crate::Rules>(&old_hunger).is_err());
    let old_necessities = source.replacen("id=\"oats\"", "id=\"oats\"\nnecessities_centi=1", 1);
    let rules = toml::from_str::<crate::Rules>(&old_necessities).unwrap();
    assert!(rules.validate("fixture").is_err());
}
