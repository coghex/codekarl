//! What `ck-economy-opening` needs of the private parts of this crate. It is no interface for other callers: `ck-economy-world` does not
//! pass it on.

pub use crate::opening_replay::{seen_by, without_pans, year_before, year_clip};

// What its tests need beside that.
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::opening_replay::caps::{BuildingCapSource, BuildingCaps, CapTable};
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::opening_replay::consumption::Households;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::opening_replay::food_made::FoodMade;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::opening_replay::food_pay::FoodPay;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::opening_replay::production::Production;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::opening_replay::receipts::Receipts;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::opening_replay::recipes::household_need;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::opening_replay::stage_a::{
    carry_goods, export_surplus, persist_balances, validate_holdings,
};
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::opening_replay::workers_part::WorkersPart as ReplayWorkersPart;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::opening_replay::{ReplayEnd, error, replay_place_inner};

/// The books of a place before its year.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn new_place_ledger(
    rules: &crate::Rules,
    place: &crate::PlaceState,
) -> Result<crate::PlaceLedger, crate::DataError> {
    crate::PlaceLedger::new(rules, place)
}

/// Close the ledger of one replay of Stage A, which began with these goods beside the structural herds.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn finish_checkpoint(
    ledger: &mut crate::PlaceLedger,
    rules: &crate::Rules,
    place: &crate::PlaceState,
    begun: &[u64],
) -> Result<(), crate::DataError> {
    ledger.finish_checkpoint(rules, place, begun)
}
