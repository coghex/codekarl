//! Workshops of the year before the start, for the tests of this crate and of `ck-economy-world`. Hidden from the documentation: it is for tests only.

#![expect(
    missing_docs,
    clippy::must_use_candidate,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures: a failure to build one is a failing test"
)]

pub mod camp_side;
pub mod material_makers;

#[cfg(test)]
pub use ck_economy_test_support::*;
