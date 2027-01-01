//! Building-local daily raw output and upkeep before the noon exchange.

use std::collections::BTreeMap;

use crate::{BuildingState, BuildingType, DataError, Rules, daily_production, upkeep};

#[cfg(test)]
mod tests;

mod feeding;
mod morning_planning;
mod production_ledger;
mod raw_building;
mod raw_place;
mod recipe_output;
mod reservations;
mod work_to_order;

pub(crate) use feeding::{feed_place, release_starved};
pub use morning_planning::BuildingMorning;
pub(crate) use morning_planning::PlaceMorning;
use morning_planning::exact_recipe_work;
pub(crate) use morning_planning::has_process_input;
#[cfg(test)]
pub(crate) use morning_planning::plan_place_morning;
#[cfg(test)]
pub(crate) use morning_planning::plan_place_morning_at;
#[cfg(test)]
pub(crate) use morning_planning::plan_place_morning_with_exact;
pub(crate) use morning_planning::work_evening;
pub(crate) use work_to_order::work_orders;

pub use production_ledger::StructuralMonth;
pub(crate) use production_ledger::add_production;
pub(crate) use production_ledger::production_snapshots;
pub use production_ledger::structural_month;

pub use raw_place::PreparedDailyInputs;
pub use raw_place::RawBuildingDay;
pub use raw_place::RawBuildingResult;
pub use raw_place::RawPlaceDay;
pub use raw_place::RawPlaceResult;
#[cfg(test)]
use raw_place::raw_unstaffed_and_idle;
use raw_place::valid_production_tools;

use recipe_output::finish_recipe_output;
use recipe_output::valid_tool_factors;

pub use reservations::InputReservation;
pub use reservations::consume_reserved_inputs;
pub use reservations::reserve_inputs;
