//! The replay of the year before the start (Stage A): what the places made, ate, wore out and lost in it is what they begin with.

#![deny(unsafe_code)]

#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the modules keep the names that they had below, through the root of the crate"
    )
)]
use ck_economy::*;
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the modules keep the names that they had below, through the root of the crate"
    )
)]
use ck_economy_consumption::internal::opening_replay::*;
use ck_economy_herds_upkeep::{building_condition, common_grazing, grazing, herd_condition};
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the modules keep the names that they had below, through the root of the crate"
    )
)]
use ck_economy_production::*;

use ck_economy_consumption::{boat_wear, clothing, diet_classes, food_plan, fuel};
use ck_economy_production::internal::stores::LiveCaps;
use ck_sim::Date;

#[cfg(test)]
use ck_economy::internal::replay_testing::volume_used;

#[doc(hidden)]
pub mod internal;

#[cfg(any(test, feature = "test-fixtures"))]
#[doc(hidden)]
pub mod fixtures;

#[cfg(test)]
mod church_light {
    pub(crate) use ck_economy_production::internal::opening_replay::church_light::*;
}
mod daily_recipe {
    pub(crate) use ck_economy_production::daily_recipe::*;
    #[cfg(not(test))]
    pub(crate) use ck_economy_production::internal::opening_replay::daily_recipe::keeping;

    #[cfg(test)]
    pub(crate) mod keeping {
        pub(crate) use ck_economy_production::internal::opening_replay::daily_recipe::keeping::*;
        pub(crate) use ck_economy_production::internal::replay_testing::keeping::*;
    }
}
mod food_energy {
    pub(crate) use ck_economy_consumption::food_energy::*;
    pub(crate) use ck_economy_consumption::internal::opening_replay::food_energy::*;
}
mod spoilage {
    pub(crate) use ck_economy::spoilage::*;
    pub(crate) use ck_economy_production::internal::opening_replay::spoilage::*;
}
mod stored_feed {
    #[cfg(test)]
    pub(crate) use ck_economy::internal::replay_testing::stored_feed::*;
    pub(crate) use ck_economy_consumption::internal::opening_replay::stored_feed::*;
}
mod supply {
    pub(crate) use ck_economy_production::internal::opening_replay::supply::*;
    pub(crate) use ck_economy_production::supply::*;
}

#[cfg_attr(
    not(any(test, feature = "test-fixtures")),
    expect(
        unreachable_pub,
        reason = "the tests of the opening reach these through `internal`, which shows them only with `test-fixtures`"
    )
)]
mod opening_replay;
pub use opening_replay::{
    FoodReadiness, FuelCause, FuelReadiness, Holding, Household, OPENING_STOCKS_RULE_VERSION,
    PlaceLedger, ProductionReadiness, Protection, ReadinessReport, Rows, StageAHandoff,
    StageAInput, StageAPlace, climate_degree_hours, compute_protection, readiness_report,
    replay_place, replay_world, staffed_made_goods, stock_rows,
};
