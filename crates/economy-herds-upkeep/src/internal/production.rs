//! What `ck-economy-production` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

pub use crate::herd_capacity::herding_care_exact;
pub use ck_economy::internal::production::*;

/// Of `building_condition`.
pub mod building_condition {
    pub use crate::building_condition::building_class_ranking_with_supply;
    pub use crate::building_condition::cheapest_building_class_member;
    pub use crate::building_condition::compare_class_rate;
    pub use crate::building_condition::forecast_annual_maintenance_cost;
    pub use crate::building_condition::repair_economics::standing_units;
    pub use crate::building_condition::reserved_building_pantry;
    pub use ck_economy::internal::production::building_condition::*;
}

/// Of `herd_condition`.
pub mod herd_condition {
    pub use crate::herd_condition::carcass_milli;
    pub use crate::herd_condition::milk_share;
    pub use crate::herd_condition::net_births;
    pub use crate::herd_condition::take_heads;
    pub use crate::herd_condition::worth;
    pub use ck_economy::internal::production::herd_condition::*;
}

/// Of `upkeep`.
pub mod upkeep {
    pub use crate::upkeep::level_needs::Period;
    pub use crate::upkeep::level_needs::container_needs;
    pub use crate::upkeep::level_needs::schedule_levels_exact;
    pub use crate::upkeep::monthly_forecast::ForecastMonthUpkeep;
    pub use crate::upkeep::monthly_forecast::forecast_month_upkeep;
    pub use crate::upkeep::monthly_forecast::forecast_month_upkeep_disposable;
    pub use crate::upkeep::monthly_forecast::protect_forecast_reserves;
    pub use crate::upkeep::tool_use::ToolUse;
}
