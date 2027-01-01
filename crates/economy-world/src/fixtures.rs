//! The fixture places and rules of the economy's tests, with those that run whole days. Hidden from the documentation: it is for tests.

pub use ck_economy_test_support::*;

#[expect(
    clippy::unwrap_used,
    reason = "test fixtures: a failure to build one is a failing test"
)]
#[path = "full_day.rs"]
mod full_day;
pub use full_day::{MealMoment, household_meal_life, run_day_on};
