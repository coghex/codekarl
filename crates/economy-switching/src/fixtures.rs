//! Farms that the planner looks at, for the tests of this crate and of `ck-economy-world`. Hidden from the documentation: it is for tests only.

#![expect(
    missing_docs,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures: a failure to build one is a failing test"
)]

pub mod camp_pause;
pub mod mill_looks;

#[cfg(test)]
pub use ck_economy_test_support::*;
