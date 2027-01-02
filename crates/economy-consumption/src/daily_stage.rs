//! Building-local daily raw output and upkeep before the noon exchange.

use crate::{BuildingState, BuildingType, DataError, Rules, daily_production, upkeep};
use std::collections::BTreeMap;

pub(crate) mod feeding;
pub(crate) mod morning_planning;
mod raw_building;
pub(crate) mod raw_place;
mod recipe_output;
pub(crate) mod work_to_order;

pub use ck_economy_production::daily_stage::*;

pub use morning_planning::BuildingMorning;
use morning_planning::exact_recipe_work;
#[cfg(test)]
pub(crate) use morning_planning::plan_place_morning;
pub(crate) use morning_planning::work_evening;
pub use raw_place::PreparedDailyInputs;
pub use raw_place::RawBuildingDay;
pub use raw_place::RawBuildingResult;
pub use raw_place::RawPlaceDay;
pub use raw_place::RawPlaceResult;
use raw_place::valid_production_tools;
use recipe_output::finish_recipe_output;
use recipe_output::valid_tool_factors;

#[cfg(test)]
mod tests;
