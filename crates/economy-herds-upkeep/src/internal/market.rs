//! What `ck-economy-market` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

pub use crate::herd_capacity::herd_levels;
pub use crate::herd_capacity::herd_wants_with_status;
pub use ck_economy::internal::market::*;

/// What goods a place has and can use.
pub mod resident_signals {
    pub use crate::resident_signals::resident_signals_with_estates;
    pub use ck_economy::internal::market::market_data::*;

    /// The goods that are present in a place, and those that its people want, without its estates.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn resident_signals(
        rules: &crate::Rules,
        place: &crate::PlaceState,
    ) -> Option<(Vec<bool>, Vec<bool>)> {
        crate::resident_signals::resident_signals(rules, place)
    }
}

/// The standing of homes.
pub mod status {
    pub use crate::status::{funded_status_rows, herd_plan_with_locks};
}

/// Feed from the stores.
pub mod stored_feed {
    pub use crate::stored_feed::parts_of;
}
