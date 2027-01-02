//! What the tests of `ck-economy-contracts` read of the private parts of this crate, beside what the other surfaces show. It is in no production build.

use crate::contracts::ContractBook;
use crate::{DataError, PlaceState, Rules};
pub use ck_economy::internal::contract_tests::*;

/// Carries out the repair that a building has planned.
///
/// # Errors
/// Returns an error for a plan that does not fit the building's stock.
pub fn commit_repair_building(
    rules: &Rules,
    place: &mut PlaceState,
    book: &ContractBook,
    building_index: usize,
) -> Result<Vec<u64>, DataError> {
    crate::building_condition::commit_repair_building(rules, place, book, building_index)
}
