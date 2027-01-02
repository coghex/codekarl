//! Starts, camps and imports for the tests of the opening and of `ck-economy-world`. Hidden from the documentation: it is for tests only.

#![expect(
    missing_docs,
    clippy::must_use_candidate,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures: a failure to build one is a failing test"
)]

pub mod caps;
pub mod coast_starts;
pub mod imports;
pub mod level_starts;
pub mod lumber_camps;
pub mod method_starts;

#[cfg(test)]
pub use ck_economy_test_support::*;
