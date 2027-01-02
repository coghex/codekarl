//! What the crates above need of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.
//!
//! A module here has the name of the module whose items it opens. What `ck-economy` opens is shown along with it.

#[cfg(any(test, feature = "test-fixtures"))]
pub mod contract_tests;
pub mod contracts;
pub mod day;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod day_tests;
pub mod hiring;
pub mod market;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod market_tests;
pub mod opening;
pub mod opening_replay;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod testing;
pub mod trade;
pub mod trade_tests;

pub use crate::culture_targets::culture_populations;
pub use crate::culture_targets::record_trial_contacts;
pub use crate::liquidation_payday::liquidate_insolvent_with_locks;
pub use crate::storehouse_payments::storage_keeper_claims_with_days;
pub use ck_economy_production::internal::*;

/// The wear of boats.
pub mod boat_wear {
    pub use crate::boat_wear::owes;

    /// Work out the ways still missing in the places whose land is given.
    ///
    /// # Errors
    /// Returns an error for a boat that does not fit its level or its land.
    #[inline]
    pub fn fill_ways(
        rules: &ck_economy::Rules,
        land_by_place: &std::collections::BTreeMap<String, ck_economy::LandCounts>,
        state: &mut ck_economy::EconomyState,
    ) -> Result<(), ck_economy::DataError> {
        crate::boat_wear::fill_ways(rules, land_by_place, state)
    }

    /// Pay the wear that is due on the 1st, and add what it took to `taken`.
    ///
    /// # Errors
    /// Returns an error for wear or stock that does not fit the rules.
    #[inline]
    pub fn settle(
        rules: &ck_economy::Rules,
        place: &mut ck_economy::PlaceState,
        locks: &ck_economy::contracts::PlaceEstateLocks,
        taken: &mut [u64],
    ) -> Result<(), ck_economy::DataError> {
        crate::boat_wear::settle(rules, place, locks, taken)
    }
}

/// The steps of a day's production.
pub mod daily_stage {
    pub use ck_economy_production::internal::daily_stage::*;

    pub use crate::daily_stage::feeding::{feed_place, release_starved};
    pub use crate::daily_stage::morning_planning::{PlaceMorning, has_process_input};
    pub use crate::daily_stage::raw_place::{RawBuildingDay, RawPlaceDay};
    pub use crate::daily_stage::work_to_order::work_orders;
}

/// Work left for the evening.
pub mod evening_keeping {
    pub use crate::evening_keeping::work_left;
}

/// The homes' shares of stored food.
pub mod food_lots {
    pub use ck_economy::internal::food_lots::*;

    pub use crate::food_lots::FoodStore;
}

/// The food plans of homes.
pub mod food_plan {
    pub use ck_economy::internal::food_plan::*;

    pub use crate::food_plan::alms::alms_day_of;
    pub use crate::food_plan::work::{renew, tell};
}

/// Fuel for homes, and what it leaves for work.
pub mod fuel {
    pub use ck_economy_production::internal::fuel::*;

    /// Set the warmth beyond need that each home of a place can afford from what the locks leave it.
    ///
    /// # Errors
    /// Returns an error for inconsistent stock or fuel rules.
    #[inline]
    pub fn assign_comfort_with_locks(
        rules: &ck_economy::Rules,
        place: &mut ck_economy::PlaceState,
        locks: &ck_economy::contracts::PlaceEstateLocks,
    ) -> Result<(), ck_economy::DataError> {
        crate::fuel::assign_comfort_with_locks(rules, place, locks)
    }
}

/// The fresh food of the homes.
pub mod fresh_food {
    pub use crate::fresh_food::{FreshWants, household_wants};
}

/// What homes want in a year.
pub mod food_targets {
    pub use crate::food_targets::projected_pop_orders;
}

/// The hiring of one place as tests use it.
#[cfg(any(test, feature = "test-fixtures"))]
pub mod local_employment {
    pub use crate::moved_workers::fill_local_hiring;
}

/// What homes lack over a year, and what would mend it.
pub mod pop_diets {
    pub use crate::pop_diets::YearNeeds;
}
