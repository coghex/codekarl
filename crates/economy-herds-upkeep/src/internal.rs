//! What the crates above this one need of its private parts. It is no interface for other callers, and `ck-economy-world` does not pass it on.
//!
//! A module here has the name of the module whose items it opens. What `ck-economy` opens is shown along with it.

pub mod consumption;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod consumption_tests;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod contract_tests;
pub mod contracts;
pub mod hiring;
pub mod market;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod market_tests;
pub mod opening;
pub mod opening_replay;
pub mod production;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod production_tests;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod testing;
pub mod trade;
pub mod trade_tests;

pub use ck_economy::internal::*;

pub use crate::herd_capacity::herding_care;

/// Repair work.
pub mod building_condition {
    pub use crate::building_condition::repair_economics::producer_pool_indices;
    pub use crate::building_condition::take_daily_repair_work;
}

/// The grass of the day.
pub mod common_grazing {
    /// Give out a day's grass at all places: to each its own ground, and then the common ground among those that still lack some.
    ///
    /// # Errors
    /// Returns an error for levels, species or owners that do not fit the rules.
    #[inline]
    pub fn allot(
        rules: &crate::Rules,
        places: &[crate::PlaceState],
        lands: &std::collections::BTreeMap<String, crate::LandCounts>,
        date: ck_sim::Date,
        access: &crate::grazing::GrazingAccess,
    ) -> Result<Vec<crate::grazing::Grass>, crate::DataError> {
        crate::common_grazing::allot(rules, places, lands, date, access)
    }
}

/// The condition of animals.
pub mod herd_condition {
    pub use crate::herd_condition::net_births;
    pub use ck_economy::internal::herd_condition::*;

    /// Of `before` animals some have died of another cause, and the deaths by starvation that they owed go with them.
    #[inline]
    pub fn retire(
        conditions: &mut crate::herd_condition::Conditions,
        species: usize,
        before: u64,
        dead: u64,
        left: u64,
    ) {
        crate::herd_condition::retire(conditions, species, before, dead, left);
    }
}

/// The standing of homes.
pub mod status {
    /// Sample all parts of every pop's status before the day's other phases.
    ///
    /// # Errors
    /// Returns an error for invalid holdings or an invalid profile.
    #[inline]
    pub fn sample_place(
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        book: &crate::contracts::ContractBook,
    ) -> Result<(), crate::DataError> {
        crate::status::sample_place(rules, place, book)
    }
}

/// Feed from the stores.
pub mod stored_feed {
    /// The noon is over: the next day divides what there is anew.
    #[inline]
    pub fn forget(place: &mut crate::PlaceState) {
        crate::stored_feed::forget(place);
    }
}

/// Tools and upkeep.
pub mod upkeep {
    pub use crate::upkeep::daily_tools::{cutting_speeds, tools_compete};
    pub use crate::upkeep::level_needs::{Period, level_tool_needs, schedule_levels_exact};
    pub use crate::upkeep::monthly_forecast::forecast_month_upkeep;
    pub use crate::upkeep::monthly_forecast::protect_forecast_reserves;
    pub use crate::upkeep::tool_use::ToolUse;
    pub use crate::upkeep::{ProductionToolRequest, allocate_building_production_tools};
    pub use ck_economy::internal::upkeep::*;
}
