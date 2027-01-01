//! Whole-integer pooled planning for one day's stock-backed recipe.

use crate::{DataError, Rules, missing_data, supply::Input, switching::Fraction};
use std::cmp::Ordering;

#[cfg(test)]
mod tests;

mod carcass_and_slaughter;
pub(crate) mod keeping;
mod morning_allocation;
mod planning_and_recipes;
mod rates_milk_and_shear;
mod rounding_and_work;

pub use carcass_and_slaughter::SlaughterPass;
pub(crate) use carcass_and_slaughter::add_fleece;
pub use carcass_and_slaughter::commit_carcass;
pub use carcass_and_slaughter::slaughter_pass;
pub use carcass_and_slaughter::spend_in_hand;
pub use carcass_and_slaughter::spoil_in_hand;

pub(crate) use morning_allocation::MilkLot;
pub use morning_allocation::MorningPlan;
pub use morning_allocation::MorningRecipe;
pub(crate) use morning_allocation::SharedMorning;
pub(crate) use morning_allocation::allocate_shared_morning;

pub use planning_and_recipes::plan;
pub(crate) use planning_and_recipes::plan_after;
pub use planning_and_recipes::plan_morning;
pub use planning_and_recipes::plan_recipe;
pub use planning_and_recipes::requirements;
use planning_and_recipes::{
    allowed_stock, left_in_store, measure, plan_recipe_prepaid, spend_fuel,
};

pub use rates_milk_and_shear::accrue_milk;
pub use rates_milk_and_shear::recipe_credit_rates;
pub use rates_milk_and_shear::shear_close;
pub use rates_milk_and_shear::shear_close_with_exact_tools;

pub(crate) use rounding_and_work::CuttingSpeeds;
pub use rounding_and_work::Plan;
pub use rounding_and_work::Requirement;
use rounding_and_work::attribute_cut;
pub use rounding_and_work::attribute_outputs;
pub(crate) use rounding_and_work::cutting_capacity;
pub use rounding_and_work::level_work;
pub use rounding_and_work::level_work_exact;
pub use rounding_and_work::recipe_order;
pub(crate) use rounding_and_work::record_full_condition_value;
pub use rounding_and_work::record_full_condition_value_exact;
pub use rounding_and_work::round_container_needs;
pub use rounding_and_work::round_level_outputs;
pub use rounding_and_work::round_level_outputs_exact;
pub(crate) use rounding_and_work::saved_quantity;
pub(crate) use rounding_and_work::split_saved;
