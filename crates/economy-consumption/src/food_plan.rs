//! One plan of the food that a place's homes can count on by each day, and of their grain (CK-894).
//!
//! Grain for people may be marked in the data by naming its food value as `unmilled_kcal` instead of `kcal`. It is then no meal until it is
//! milled: it feeds nobody at an ordinary supper, pays no wage as food and fills no provisions, though it keeps its food value for the last
//! resort and its price for trade. With no good marked nothing here is active, and all food works as it did.

pub(crate) mod alms;
mod cover;
mod hold;
pub(crate) mod home;
mod joint;
pub(crate) mod short;
pub(crate) mod work;

pub use ck_economy::food_plan::*;
pub(crate) use ck_economy::internal::consumption::food_plan::{HomeWork, runs};

#[cfg(test)]
pub(crate) use home::kept_at;
pub use home::kept_with;
pub use home::rate_in;
pub(crate) use home::{keep_grain, kept_after, line};
pub(crate) use short::{short_of_food, short_of_food_at_with_deductions};
pub use work::{renew, tell};

#[cfg(test)]
pub(crate) mod reader_tests;
