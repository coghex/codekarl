//! What the tests of `ck-economy-contracts` read of the private parts of this crate, beside what the other surfaces show. It is in no production build.
//!
//! Each function here makes one call of the function that it is named after, with the same arguments, or reads or sets one field.

use crate::PopType;
use crate::contracts::{ContractBook, TermCarry};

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
