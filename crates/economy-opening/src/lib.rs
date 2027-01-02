//! The start of the economy: how the levels of a place's buildings are chosen, who is hired, and what its people and stores begin with.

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
use ck_economy_consumption::internal::opening::*;
use ck_economy_herds_upkeep::{building_footprint, max_buildable_m2};
#[cfg(test)]
use ck_economy_herds_upkeep::{herd_condition, stored_feed};
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the modules keep the names that they had below, through the root of the crate"
    )
)]
use ck_economy_production::*;
#[cfg(test)]
use ck_economy_trade::{
    internal::{
        expedition::advance_opening,
        trade::{count_days_away, start_new_job, start_ready, take_waiting},
    },
    *,
};

// lower modules
use ck_economy::internal::opening::{
    building_records, herd, land_claims, meal_energy, ownership_shares, population_moves, salting,
    storage_capacity, to_order,
};
use ck_economy_consumption::boat_wear;
use ck_economy_consumption::clothing;
use ck_economy_consumption::culture_goods;
use ck_economy_consumption::initialize_cold_coverage;
use ck_economy_consumption::internal::opening::fresh_food;
use ck_economy_market::internal::{market, market_prices::update_daily_prices_selected};
use ck_economy_production::internal::opening::{opening_hands, start_formulas, wage_offers};
use ck_sim::{Date, days_in_month};
use std::collections::BTreeMap;

#[cfg(test)]
use ck_economy::internal::manager_factor;
#[cfg(test)]
use ck_economy::internal::pool_staffing;
#[cfg(test)]
use ck_economy_consumption::internal::storage_keeper_claims_with_days;
#[cfg(test)]
use ck_economy_consumption::internal::testing::*;
#[cfg(test)]
use ck_economy_market::internal::{market_prices::update_daily_prices_at, testing::*};
#[cfg(test)]
use ck_economy_opening_replay::OPENING_STOCKS_RULE_VERSION;

#[doc(hidden)]
pub mod internal;

#[cfg(any(test, feature = "test-fixtures"))]
#[doc(hidden)]
pub mod fixtures;

mod building_condition {
    pub(crate) use ck_economy_herds_upkeep::building_condition::*;
}
mod clientship {
    pub(crate) use ck_economy_contracts::clientship::*;
}
mod contracts {
    pub(crate) use ck_economy_contracts::contracts::*;
    #[cfg(test)]
    pub(crate) use ck_economy_contracts::internal::testing::{draw_good, receive_good};
}
mod security {
    pub(crate) use ck_economy_contracts::security::*;
}
mod daily_recipe {
    pub(crate) use ck_economy_production::daily_recipe::*;
    pub(crate) use ck_economy_production::internal::opening::daily_recipe::*;
}
mod choose {
    pub(crate) use ck_economy_trade::internal::choose::*;
    pub(crate) use ck_economy_trade::{FirstLooks, LookObserver, Party, Ways};
}
mod expedition {
    pub(crate) use ck_economy::internal::opening::expedition::*;
    #[cfg(test)]
    pub(crate) use ck_economy::internal::trade_tests::food_expedition::feed;
    pub(crate) use ck_economy_trade::internal::expedition::*;
}
mod swap {
    pub(crate) use ck_economy_market::internal::swap::*;
}
mod trade {
    pub(crate) use ck_economy::internal::opening::trade::*;
    pub(crate) use ck_economy_trade::internal::trade::*;
}
mod food_energy {
    pub(crate) use ck_economy_consumption::food_energy::*;
}
mod food_plan {
    pub(crate) use ck_economy_consumption::food_plan::*;
}
mod fuel {
    pub(crate) use ck_economy_consumption::fuel::*;
}
mod good_market {
    pub(crate) use ck_economy::good_market::*;
    pub(crate) use ck_economy_market::internal::good_market::*;
}
mod opening_replay {
    pub(crate) use ck_economy_opening_replay::internal::*;
    pub(crate) use ck_economy_opening_replay::*;
}
mod local_employment {
    pub(crate) use ck_economy::internal::opening::local_employment::*;
}
mod recipe {
    pub(crate) use ck_economy_production::internal::opening::recipe::*;
}
mod spoilage {
    pub(crate) use ck_economy::internal::opening::spoilage::*;
    pub(crate) use ck_economy::spoilage::*;
}
mod status {
    pub(crate) use ck_economy_herds_upkeep::internal::opening::status::*;
}
mod supply {
    pub(crate) use ck_economy_production::internal::opening::supply::*;
    pub(crate) use ck_economy_production::supply::*;
}
mod upkeep {
    pub(crate) use ck_economy::internal::opening::upkeep::*;
}
// end of lower modules

/// The clock of the trip tests, which the tests of trade keep.
#[cfg(test)]
#[path = "../../economy-trade/src/expedition_tests/clock.rs"]
mod clock;
#[path = "lib/herd_opening.rs"]
mod herd_opening;
#[cfg(test)]
mod lumber_camp_tests;
#[cfg(test)]
mod noble_tests;
mod opening;
#[path = "lib/opening_buildings.rs"]
mod opening_buildings;
#[path = "lib/opening_employment.rs"]
mod opening_employment;
#[path = "lib/opening_free_ground.rs"]
mod opening_free_ground;
mod opening_fresh_food;
#[path = "lib/opening_house_places.rs"]
mod opening_house_places;
#[path = "lib/opening_level_selection.rs"]
mod opening_level_selection;
#[path = "lib/opening_operations.rs"]
mod opening_operations;
#[path = "lib/opening_population.rs"]
mod opening_population;
#[path = "lib/opening_shearing.rs"]
mod opening_shearing;
#[cfg(test)]
mod opening_tests;
#[cfg(test)]
mod replay_tests;
#[path = "lib/salt_asks.rs"]
mod salt_asks;
mod start_levels;
#[cfg(test)]
mod start_levels_tests;
#[path = "lib/start_requests.rs"]
mod start_requests;
#[path = "lib/starting_state_builder.rs"]
mod starting_state_builder;
#[path = "lib/storage_opening.rs"]
mod storage_opening;
#[cfg(test)]
#[path = "lib/tests.rs"]
mod tests;

#[cfg(test)]
use herd_opening::herd_counts;
use herd_opening::horse_keep_chance;
use herd_opening::opening_herds;
use herd_opening::owned_horse_grazing;
pub use opening::imports::{ImportReport, import_goods};
pub use opening::{OpeningReport, run_opening};
use opening_buildings::assign_opening_owners;
use opening_buildings::place_camp;
use opening_employment::fill_starting_employment;
pub use opening_employment::reconcile_named_staff;
use opening_free_ground::{CampsByNeed, FreeGround, camp_owner, own_level};
use opening_house_places::place_staffing_report;
pub use opening_house_places::{NamedPeople, OpeningPeople, opening_staffing_report};
use opening_level_selection::Placing;
#[cfg(test)]
use opening_level_selection::assign_building_levels;
use opening_level_selection::level_candidates;
use opening_level_selection::{
    Clothing, LaterCamps, divide_clothed, empty_crafts, stands_settled, year_of_wear,
};
use opening_level_selection::{Ground, KeptLevels, Opening, Site, counts_hands};
use opening_level_selection::{
    PlaceNeed, cheapest_pan, divide_place, has_salt_pans, with_dairy_herds,
};
use opening_level_selection::{keeps_sheep, kept_levels};
pub use opening_operations::{complete_stage_a, finalize_opening_cold};
use opening_population::EstateHousehold;
use opening_population::labourer_household_heads;
use opening_shearing::place_opening_shearing;
use opening_shearing::report_unstaffed_shearers;
use opening_shearing::settle_shearers;
use opening_shearing::trade_food_for_opening_shearing;
use start_levels::{Candidate, StartDemand};
pub use start_requests::StartFuelClimate;
pub use start_requests::StartLocation;
use start_requests::first_payday_for_start;
use start_requests::opening_fleece_for_payday;
pub use start_requests::starting_state;
pub use start_requests::starting_state_at;
pub use start_requests::starting_state_at_seed;
pub use start_requests::starting_state_at_seed_with_fuel_climate;
pub use start_requests::{
    build_structural_state, build_structural_state_with_ways, starting_state_for_opening,
};
use starting_state_builder::starting_state_with_payday;
use storage_opening::OpeningTurn;
use storage_opening::opening_storage;
use storage_opening::starting_vacancies;
use storage_opening::storehouse_kinds;
