//! What only the tests of the crates above this one need of its private parts. It is in no production build.

use crate::contracts::PlaceEstateLocks;
use crate::{DataError, Date, PlaceState, Rules};
pub use ck_economy::internal::testing::*;

/// The animals that each pop wants for each building, with those it wants for its status.
///
/// # Errors
/// Returns an error for herds that do not fit the rules.
pub fn herd_wants_with_status(
    rules: &Rules,
    place: &PlaceState,
    locks: &PlaceEstateLocks,
) -> Result<Vec<Vec<Vec<u64>>>, DataError> {
    crate::herd_capacity::herd_wants_with_status(rules, place, locks)
}

/// The day's number, as herds count the days since they were fed.
#[must_use]
pub fn day_number(date: Date) -> u32 {
    crate::herd_condition::day_number(date)
}
