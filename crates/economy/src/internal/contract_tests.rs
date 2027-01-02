//! What the tests of `ck-economy-contracts` read of the private parts of this crate, beside what the other surfaces show. It is in no production build.
//!
//! Each function here makes one call of the function that it is named after, with the same arguments, or reads or sets one field.

use crate::{
    DataError, PlaceState, PopType, Rules,
    contracts::{ContractBook, PlaceAssetStage, PlaceEstateLocks, TermCarry},
};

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

/// The satisfaction that needs, status and security lead to.
#[must_use]
pub fn satisfaction_adjusted(
    pop: &PopType,
    needs: [u16; 3],
    status: Option<&crate::status::Snapshot>,
    status_points: u16,
    security: Option<&crate::security::Snapshot>,
    security_points: u16,
) -> i64 {
    crate::satisfaction::satisfaction_adjusted(
        pop,
        needs,
        status,
        status_points,
        security,
        security_points,
    )
}

/// Brings the good that estates hold in a building in line with what is left after a loss.
///
/// # Errors
/// Refuses an invalid order, hold or number of survivors.
pub fn reconcile_good_locks(
    contracts: &mut ContractBook,
    place: &str,
    building: u32,
    good: u32,
    survivors: u64,
) -> Result<u64, &'static str> {
    crate::ledger_ops::reconcile_good_locks(contracts, place, building, good, survivors)
}

/// Sets the calendar year whose clean-year flags the book holds.
pub const fn set_year(book: &mut ContractBook, year: Option<u16>) {
    book.year = year;
}

/// What a term carries below a whole millionth.
#[must_use]
pub const fn remainder_billionths(carry: &TermCarry) -> u32 {
    carry.remainder_billionths
}

/// What a pop has of a good at its place for a guest's meal.
#[must_use]
pub fn available_good_assets(
    stage: &PlaceAssetStage,
    place: &PlaceState,
    pop_index: usize,
    good: usize,
    locks: &PlaceEstateLocks,
) -> Option<u64> {
    crate::contract_data::draws::available_good_assets(stage, place, pop_index, good, locks)
}
