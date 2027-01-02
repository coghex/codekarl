//! What the tests of `ck-economy-trade` read of the private parts of this crate, beside what the crate itself needs.

pub use ck_economy_herds_upkeep::internal::trade_tests::*;
/// The workers present in the morning.
pub mod daily_production {
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::daily_production::holds_debits_and_attendance::sample_attendance;
}
