//! Exact allocation of divisible recipe work against shared inputs.
//!
//! Callers finish work in hand first and supply only eligible, in-season recipes.
//! Whole-head opening and input-pantry accounting remain the caller's responsibility.

use std::collections::BTreeMap;

use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;

#[cfg(test)]
use crate::RecipeFraction;
use crate::{
    BuildingState, BuildingType, DataError, JobPool, RecipeInput, RecipeState, Rules, WorkInHand,
    herd_maximums, herd_standard_level, missing_data,
};

#[cfg(test)]
mod tests;

pub(crate) mod batch_settlement;
mod cutting;
mod goods_settlement;
mod herd_settlement;
mod input_allocation;
pub(crate) mod milk_year;
pub(crate) mod monthly_projection;
pub(crate) mod pooled_settlement;
pub(crate) mod yearly_projection;

pub(crate) use batch_settlement::ForecastTrace;
use batch_settlement::OutputAttribution;
use batch_settlement::carcass_value;
use batch_settlement::credit_recipe_amount;
use batch_settlement::priced_outputs;
use batch_settlement::settle_batch_method;

pub(crate) use cutting::CutYear;
pub(crate) use cutting::Cutting;
use cutting::cut_carcass;
pub(crate) use cutting::cutters;
#[cfg(test)]
pub(crate) use milk_year::milk_food_of_the_whole_year;
pub(crate) use milk_year::{MilkMade, milk_stands_alone, milks};

pub(crate) use goods_settlement::credit_output;
pub(crate) use goods_settlement::net_internal_outputs;
#[cfg(test)]
pub(crate) use goods_settlement::settle_goods;
#[cfg(test)]
pub(crate) use goods_settlement::settle_milk;

use herd_settlement::exact_carcass_output;
use herd_settlement::exact_carcass_work;
#[cfg(test)]
pub(crate) use herd_settlement::settle_butchering;
#[cfg(test)]
pub(crate) use herd_settlement::settle_shearing;
use herd_settlement::spend_carcass_exact;

pub use input_allocation::Candidate;
#[cfg(test)]
pub(crate) use input_allocation::ValuedWork;
pub use input_allocation::allocate;
#[cfg(test)]
use input_allocation::allocation_order;
#[cfg(test)]
pub(crate) use input_allocation::attribute_level_values;
pub use input_allocation::draw_class;
pub(crate) use input_allocation::fraction_value;
pub(crate) use input_allocation::method_uses_input;
#[cfg(test)]
pub(crate) use input_allocation::mixed_inputs;
pub(crate) use input_allocation::split_fraction;
use input_allocation::zero;

pub(crate) use monthly_projection::MonthlyRecipeProjection;
pub(crate) use monthly_projection::clear_primed_milk;
#[cfg(test)]
pub(crate) use monthly_projection::monthly_butcher_values;
#[cfg(test)]
pub(crate) use monthly_projection::monthly_goods_values;
#[cfg(test)]
pub(crate) use monthly_projection::monthly_milk_values;
pub(crate) use monthly_projection::monthly_projection_with_tools;
#[cfg(test)]
pub(crate) use monthly_projection::monthly_recipe_projection;
#[cfg(test)]
pub(crate) use monthly_projection::monthly_recipe_values;
#[cfg(test)]
pub(crate) use monthly_projection::monthly_shearing_values;
pub(crate) use monthly_projection::prime_forecast_milk;
pub(crate) use monthly_projection::workshop_staffing;

#[cfg(test)]
pub(crate) use pooled_settlement::settle_all_exact;
pub(crate) use pooled_settlement::settle_all_exact_with_nominal;

pub use milk_year::projected_milk_food;
pub(crate) use milk_year::projected_milk_food_with_added;
pub(crate) use yearly_projection::BusinessUpkeep;
/// Memoized annual milk food value stored in `place.supply_cache`.
///
/// # Errors
/// Returns an error when saved building or rule dimensions are inconsistent.
pub fn projected_milk_food_cached(
    rules: &Rules,
    place: &crate::PlaceState,
    building_index: usize,
    year: u16,
    month: u8,
) -> Result<u64, DataError> {
    crate::supply::cached_projected_milk_food(rules, place, building_index, year, month)
}
pub(crate) use yearly_projection::yearly_business_value;
#[cfg(test)]
pub(crate) use yearly_projection::yearly_butcher_value;
#[cfg(test)]
pub(crate) use yearly_projection::yearly_goods_value;
#[cfg(test)]
pub(crate) use yearly_projection::yearly_recipe_value;
#[cfg(test)]
pub(crate) use yearly_projection::yearly_shearing_value;
