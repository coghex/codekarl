//! What the tests of `ck-economy-hiring` read of the private parts of this crate, beside what the other surfaces show. It is in no production build.
//!
//! Each function here makes one call of the function that it is named after, with the same arguments, or reads one field.

pub use crate::storage_capacity::{building_target_cap, empty_storehouse_accounts};
pub use crate::trade_data::free_hand_count;

use ck_sim::{CanonicalError, Reader, exact_ratio::ExactRatio};

use crate::{
    BuildingState, CounterBuckets, DataError, ForgottenOwner, PlaceState, Rules,
    away::AwayRow,
    deaths::{Causes, DayPlan, WorkRisk, WorkRiskIndex},
    staffed_production::BorrowedJobPool,
    workshop_earnings::WorkshopEarnings,
};

/// The people taken from each building, and the rows that they travel with.
pub type ReservedHands = (Vec<(u32, u64)>, Vec<AwayRow>);

/// Plans who of a pop would leave for a job, without taking them.
///
/// # Errors
/// Returns an error if too few people are free.
pub fn plan_reserve_hands(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    count: u64,
) -> Result<ReservedHands, DataError> {
    crate::trade_data::plan_reserve_hands(rules, place, pop, count)
}

/// Writes the counters of a place.
///
/// # Errors
/// Returns an error for a value that cannot be saved.
pub fn encode_place_counters(
    counters: &CounterBuckets,
    out: &mut Vec<u8>,
) -> Result<(), CanonicalError> {
    crate::counter_records::encode_place_counters(counters, out)
}

/// Reads the counters of a place.
///
/// # Errors
/// Returns an error for bytes that are no counters.
pub fn decode_place_counters(input: &mut Reader<'_>) -> Result<CounterBuckets, CanonicalError> {
    crate::counter_records::decode_place_counters(input)
}

/// The running quarter, the counted quarters and how many of them are filled, and the store count.
#[must_use]
pub fn figures(earnings: &WorkshopEarnings) -> (i64, [i64; 4], u8, u64) {
    earnings.figures()
}

/// The places of a borrowed pool of jobs.
#[must_use]
pub const fn pool_places(pool: &BorrowedJobPool<'_>) -> u64 {
    pool.places
}

/// What a quiet hour changes in a plan of deaths.
#[must_use]
pub fn preview_hour(
    plan: &DayPlan,
    causes: &Causes,
    cold_index: usize,
    cold: &ExactRatio,
) -> Option<(ExactRatio, Option<ExactRatio>, u8)> {
    plan.preview_hour(causes, cold_index, cold)
}

/// The risk of a job in a method.
#[must_use]
pub fn work_risk<'a>(index: &WorkRiskIndex<'a>, method: &str, job: &str) -> Option<&'a WorkRisk> {
    index.get(method, job)
}

/// Puts the ownership back that a pop without people lost.
pub fn restore_forgotten_owner(
    forgotten: &ForgottenOwner,
    place: &mut PlaceState,
    pop_index: usize,
) {
    forgotten.restore(place, pop_index);
}

/// Charges a workshop with what its workers earned in the month.
///
/// # Errors
/// Returns an error if the sum overflows.
pub fn wages(building: &mut BuildingState, earned_milli: u64) -> Result<(), DataError> {
    crate::workshop_earnings::wages(building, earned_milli)
}
