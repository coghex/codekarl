//! Energy and nutrient arithmetic for the food ledger (CK-458).
//!
//! Values remain rational until the caller commits them with its saved carry.

use crate::population::{Sex, Stage};
use ck_sim::exact_ratio::ExactRatio;

pub(crate) mod burn_and_staffing;
pub(crate) mod draws_intake_and_targets;
mod fetch;
pub(crate) mod food_ahead;
mod from_stores;
pub(crate) mod last_helping;
pub(crate) mod last_resort;
pub(crate) mod meals_and_nutrients;
pub(crate) mod mends;
pub(crate) mod plate;
mod recipe_food;
pub(crate) mod supper;

pub use ck_economy::food_energy::*;
pub(crate) use ck_economy::internal::consumption::food_energy::rules_and_ledgers;

pub use burn_and_staffing::FeedingCell;
pub use burn_and_staffing::HouseholdBurn;
pub use burn_and_staffing::all_home_burn;
pub use burn_and_staffing::apply_weight;
pub(crate) use burn_and_staffing::ceil_div;
pub use burn_and_staffing::cohort_burn;
pub(crate) use burn_and_staffing::floor_div;
pub use burn_and_staffing::household_burn;
pub use burn_and_staffing::household_staffing;
pub use burn_and_staffing::requested_intake;
pub use burn_and_staffing::sustainability;
pub use draws_intake_and_targets::MealPlaceCache;
pub use draws_intake_and_targets::PlaceFoodContext;
pub use draws_intake_and_targets::draw_kcal;
pub(crate) use draws_intake_and_targets::draw_kcal_in_place;
use draws_intake_and_targets::draw_kcal_in_turn_cached;
pub use draws_intake_and_targets::drawable_kcal;
pub use draws_intake_and_targets::eat_kcal;
pub(crate) use draws_intake_and_targets::eat_kcal_with_diet;
pub(crate) use draws_intake_and_targets::eat_kcal_with_locks;
pub use draws_intake_and_targets::food_target;
pub use draws_intake_and_targets::held_kcal;
pub(crate) use draws_intake_and_targets::held_kcal_at_prices;
use draws_intake_and_targets::held_kcal_with_protected;
pub use draws_intake_and_targets::household_target;
use draws_intake_and_targets::kcal_at_home;
pub(crate) use draws_intake_and_targets::meal_diet;
pub use draws_intake_and_targets::minimum_food_month;
pub use draws_intake_and_targets::target_units;
pub use draws_intake_and_targets::year_projection;
use draws_intake_and_targets::{MealDiet, Store, take};
use draws_intake_and_targets::{brings_food_home, cargo_kcal};
pub(crate) use fetch::Errand;
pub use food_ahead::{FoodAhead, Leanest};
pub(crate) use food_ahead::{harvest_month_end, holds_milled, runs};
pub use meals_and_nutrients::MealNutrients;
pub use meals_and_nutrients::NoonMeal;
pub use meals_and_nutrients::apply_meal_nutrients;
pub(crate) use meals_and_nutrients::cell_energies;
pub use meals_and_nutrients::feed_noon;
pub(crate) use meals_and_nutrients::feed_noon_at_prices_in_place;
pub use meals_and_nutrients::household_needs;
pub use meals_and_nutrients::is_table_salt;
pub use meals_and_nutrients::meal_nutrients;
pub use meals_and_nutrients::necessities;
pub use meals_and_nutrients::open_kcal;
pub(crate) use meals_and_nutrients::record_meal_exposure;
pub use meals_and_nutrients::shortage;
pub use meals_and_nutrients::sun_millionths;
pub use meals_and_nutrients::surplus_niceties_pm;
pub use meals_and_nutrients::table_salt_for_a_year;
pub(crate) use meals_and_nutrients::use_household_salt;
use meals_and_nutrients::{Eaten, Ready, count_opened, no_meal, prepare_meal, settle_meal};

#[cfg(any(test, feature = "test-fixtures"))]
mod tests;

/// Shared unit-level food-energy test assertions called by integration witnesses.
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) mod test_checks {
    pub(crate) use super::tests::system_and_meal_checks::*;
}
