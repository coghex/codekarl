//! What the tests of `ck-economy-trade` read of the private parts of this crate, beside what the crate itself needs.

pub use crate::local_employment::fill_monthly_hiring;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::local_employment::leave_allowance;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::method_rules::ordinary_places_per_level;
pub use crate::named_population::select_provisional_release;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::population_moves::ensure_pop;
pub use crate::storage_capacity::empty_storehouse_accounts;

pub use crate::ownership_shares::owner_shares_readonly;
pub use crate::stock_ledger::total_stored_goods;
pub use crate::stock_receipts::pop_store_limits;

/// The food of people on a trip.
pub mod food_expedition {
    pub use crate::food_expedition::meals::{feed, feed_one};
}

/// The data of trade.
pub mod trade_data {
    pub use crate::trade_data::{Need, let_go, number_held, take_apart};

    /// The data of trips, and the arithmetic that needs no place.
    pub mod expedition {
        pub use crate::trade_data::expedition::{
            Assigned, OpeningRules, Speed, Term, advance, assign_after_losses, assign_market_load,
            decode_ratio, encode_ratio, ratio,
        };
    }
}

/// Spoilage.
pub mod spoilage {
    pub use crate::spoilage::losses::spoil_expedition;
}

/// The ageing of homes.
pub mod place_ageing {
    /// The jobs of a pop's women and men with those who hold them, or `None` for an inconsistent place.
    #[inline]
    #[must_use]
    pub fn rosters(
        rules: &crate::Rules,
        place: &crate::PlaceState,
        pop: usize,
    ) -> Option<[Vec<crate::population::EmploymentJob>; 2]> {
        crate::place_ageing::rosters(rules, place, pop)
    }
}
