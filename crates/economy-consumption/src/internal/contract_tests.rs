//! The part of `ck_economy::internal::contract_tests` that came here with its modules, and the rest of it.

use ck_economy::PlaceState;
use ck_economy::contracts::{PlaceAssetStage, PlaceEstateLocks};
pub use ck_economy_herds_upkeep::internal::contract_tests::*;

/// What a pop has of a good at its place for a guest's meal.
#[must_use]
pub fn available_good_assets(
    stage: &PlaceAssetStage,
    place: &PlaceState,
    pop_index: usize,
    good: usize,
    locks: &PlaceEstateLocks,
) -> Option<u64> {
    crate::clientship::draws::available_good_assets(stage, place, pop_index, good, locks)
}
