//! The planner's tests that run whole days, and those that need more than its own crate (CK-915). They came from the planner's unit tests
//! with their entry points and assertions.

use ck_economy_world::*;
use ck_sim::days_in_month;

/// The shared fixtures by the names that they have in the tests of `ck-economy`.
mod tests {
    pub(crate) use ck_economy_world::fixtures::*;
}

#[expect(
    clippy::unwrap_used,
    reason = "test fixtures: a failure to build one is a failing test"
)]
mod daily;
