//! Energy and nutrient arithmetic for the food ledger (CK-458).
//!
//! Values remain rational until the caller commits them with its saved carry.
use ck_sim::Canonical;
use serde::Deserialize;
use std::collections::BTreeMap;

#[cfg(any(test, feature = "test-fixtures"))]
#[cfg_attr(
    all(not(test), feature = "test-fixtures"),
    expect(
        clippy::wildcard_imports,
        reason = "test-fixture module shared with integration tests"
    )
)]
mod tests;

/// Shared unit-level food-energy test assertions called by integration witnesses.
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) mod test_checks {
    pub(crate) use super::tests::system_and_meal_checks::*;
}

pub(crate) mod rules_and_ledgers;
pub use crate::state_records::body::StaffedActivity;
pub use crate::state_records::body::nearest;
pub use crate::state_records::body::pooled_activity;
pub use crate::state_records::food::daily_burn;

pub use crate::state_records::body::delivery_effects;
pub use crate::state_records::body::scurvy_onset;
pub use crate::state_records::body::{vulnerability, vulnerability_validated};
pub use crate::state_records::ledgers::CellEnergy;
pub use rules_and_ledgers::FULL_STORE;
pub use rules_and_ledgers::FoodEnergyRules;
pub use rules_and_ledgers::FoodHistory;
pub use rules_and_ledgers::NutrientStatus;
pub use rules_and_ledgers::YearFood;
pub(crate) use rules_and_ledgers::saved_millionths;
