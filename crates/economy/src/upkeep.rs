//! Exact allocation of a building's remaining inputs to monthly upkeep.

use std::collections::BTreeMap;

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, CanonicalError, Reader};
use num_bigint::{BigInt, Sign};

use crate::{
    BuildingState, BuildingType, DataError, JobPool, Rules, attributed_job_days_exact,
    missing_data, recipe,
};

#[cfg(test)]
mod tests;

mod building_allocation;
mod daily_schedule;
pub(crate) mod daily_tools;
pub(crate) mod level_needs;
pub(crate) mod monthly_forecast;
pub(crate) mod tool_use;
pub(crate) mod year_state;

pub use building_allocation::allocate;
pub use building_allocation::allocate_building;

use daily_schedule::debit_daily_draws;
pub use daily_schedule::finish_daily;
pub use daily_schedule::preview_daily_tool_needs;
pub use daily_schedule::schedule_daily;
pub use daily_schedule::schedule_daily_exact;
pub(crate) use daily_schedule::wears_tools;

pub use daily_tools::DailyAllocation;
pub use daily_tools::DailyNeed;
pub use daily_tools::Need;
pub use daily_tools::ProductionClassDraw;
pub use daily_tools::ProductionToolAllocation;
pub use daily_tools::ProductionToolRequest;
pub use daily_tools::allocate_building_daily;
pub use daily_tools::allocate_building_production_tools;
pub use daily_tools::allocate_daily;
pub use daily_tools::commit_production_tool_draws;
pub(crate) use daily_tools::cutting_speeds;
pub use daily_tools::forestry_own_wood_daily;
pub use daily_tools::plan_production_class_draw;
pub use daily_tools::production_class_capacity;
pub use daily_tools::production_tool_inventory;

pub use level_needs::Allocation;
pub use level_needs::Period;
pub use level_needs::container_need;
pub use level_needs::container_needs;
pub use level_needs::factors_after_own_wood;
pub use level_needs::forestry_own_wood;
pub use level_needs::level_factors;
pub use level_needs::level_tool_needs;
pub use level_needs::level_tool_needs_exact;
use level_needs::need_order;
pub use level_needs::reduce_outputs;
pub use level_needs::schedule_levels_exact;
pub use level_needs::tools_for_days;
pub(crate) use level_needs::tools_goods;

pub(crate) use monthly_forecast::ForecastMonthUpkeep;
pub(crate) use monthly_forecast::forecast_month_upkeep;
pub(crate) use monthly_forecast::forecast_month_upkeep_disposable;
pub(crate) use monthly_forecast::protect_forecast_reserves;

pub use tool_use::ToolUse;

pub use year_state::ShearMonth;
pub use year_state::ShearTools;
pub use year_state::YearToDate;
use year_state::exact_micro_u128;
use year_state::floor_milli_u128;
use year_state::is_negative;
use year_state::is_zero;
use year_state::one_rational;
use year_state::rational_u128;
use year_state::zero_rational;
