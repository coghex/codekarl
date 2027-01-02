//! What the crates above this one need of its private parts. It is no interface for other callers, and `ck-economy-world` does not pass it
//! on.
//!
//! A module here has the name of the module whose items it opens.

/// The day's contract stage and the pay of keepers.
pub mod contracts {
    pub use crate::contracts::keeper_payments::{pay_keeper_debts_traced, pay_keeper_wages_traced};
    pub use crate::contracts::noon_stage::run_noon_stage_owned;
}

#[cfg(any(test, feature = "test-fixtures"))]
pub mod testing;
