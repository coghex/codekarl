//! What the crates above this one need of its private parts to run a day. It is no interface for other callers: `ck-economy-world` does
//! not pass it on, and an item leaves it once the module that holds it has moved to a crate of its own.
//!
//! A module here has the name of the module whose items it opens, beside what that one shows to everyone.

pub mod consumption;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod consumption_tests;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod contract_tests;
pub mod contracts;
pub mod day;
pub mod hiring;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod hiring_tests;
pub mod market;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod market_tests;
pub mod trade;
pub mod trade_tests;

pub use crate::building_records::WAGE_HISTORY_MONTHS;
pub use crate::counter_records::{
    add_counter_units, prepare_place_counters, roll_counter_month,
    roll_counter_month_preserving_demography,
};
pub use crate::herd_capacity::herding_care;
pub use crate::herd_capacity::{herd_standard_level, herding_soft_maximums_exact};
pub use crate::ledger_ops::no_building_fuel_reserves;
pub use crate::level_records::{method_suitability_pm, seasonal_accounts};
pub use crate::method_rules::production_season;
pub use crate::overflow_settlement::settle_overflow;
pub use crate::overflow_settlement::settle_overflow_credited;
pub use crate::ownership_shares::record_workshop_owners;
pub use crate::ownership_shares::{is_craft_workshop, owner_pop_kind};
pub use crate::rules_data::missing_data;
pub use crate::staffed_production::{manager_factor, pool_staffing};
pub use crate::state_records::moves::PendingOverflow;
pub use crate::stock_ledger::{reconcile_intervening_stock, total_herds, total_stored_goods};

pub mod opening;
pub mod opening_replay;
pub mod production;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod production_tests;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod replay_testing;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod testing;

/// What the strength of workers does to their output.
pub mod body {
    pub use crate::body::production_factors_for;

    /// The exact output factor of each of a building's job pools for the morning, or `None` for an inconsistent building.
    #[inline]
    pub fn production_factors(
        rules: &crate::Rules,
        place: &crate::PlaceState,
        building_index: usize,
        pools: &[crate::JobPool],
        crews: &crate::ledger_ops::PresentCrews,
    ) -> Option<Vec<ck_sim::exact_ratio::ExactRatio>> {
        crate::body::production_factors(rules, place, building_index, pools, crews)
    }
}

/// The calendar and the food of a year, as the start and the planner both reckon them.
pub mod start_formulas {
    pub use crate::method_rules::KEEPS_DAYS;
}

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

/// The day's stock movements.
pub mod daily_ledger {
    pub use crate::daily_ledger::*;

    /// Assemble a day once every required phase is present.
    ///
    /// # Errors
    /// Returns an error if the phases do not join or a total overflows.
    #[inline]
    pub fn finish_day(
        ledger: &mut crate::ProductionLedger,
        segments: Vec<Vec<Segment>>,
        spoilage: Vec<Vec<SpoilageEntry>>,
        first_of_month: bool,
    ) -> Result<(), crate::DataError> {
        crate::daily_ledger::finish_day(ledger, segments, spoilage, first_of_month)
    }
}

/// The workers present in the morning.
pub mod daily_production {
    pub use crate::ledger_ops::level_staffed_micro;
}

/// Health by diet.
pub mod diet_rows {
    /// Disable those whose condition comes to it today, and give their jobs. `next` may be partly changed on an error.
    ///
    /// # Errors
    /// Returns an error for an inconsistent census or condition.
    #[inline]
    pub fn disability_day_in_place(
        rules: &crate::Rules,
        next: &mut crate::PlaceState,
        named: &[crate::population::Population],
    ) -> Result<crate::lost_jobs::LostJobs, crate::DataError> {
        crate::diet_rows::disability_day_in_place(rules, next, named)
    }
}

/// The food worth of recipe goods.
pub mod food_credit {
    pub use crate::food_credit::building_recipe_rates;
}

/// The homes' shares of stored food.
pub mod food_lots {
    pub use crate::state_records::food::FoodLots;
}

/// The food plans of homes.
pub mod food_plan {
    pub use crate::state_records::food::AlmsDay;
}

/// Fuel for homes, and what it leaves for work.
pub mod fuel {
    pub use crate::ledger_ops::fuel_year_target;
    pub use crate::rules_data::class_ranking;
    pub use crate::rules_data::is_home_fuel;
    pub use crate::rules_data::is_zero_procurement_input;
    pub use crate::state_records::fuel::{LookFuel, SpareFuel, SpareTallow};

    /// The fuel that homes can spare for work.
    pub mod after_homes {
        pub use crate::ledger_ops::fuel_margin_allows;
        pub use crate::ledger_ops::held;
        pub use crate::ledger_ops::set_weighed;
        pub use crate::state_records::fuel::SpareFuel;
        pub use crate::state_records::fuel::{LookFuel, Spare};
    }
}

/// The monthly step of a herd.
pub mod herd {
    pub use crate::herd::{Step, grow_fleece, step};
}

/// The condition of animals.
pub mod herd_condition {
    pub use crate::herd_condition::{Give, share_pm};
    pub use crate::herd_condition::{carcasses, net_births};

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

/// Claims on local ore.
pub mod ore_claims {
    pub use crate::ore_claims::OreHolders;

    /// The holders of ore ground as the levels stand, in scenario order, or `None` if two hold the same.
    #[inline]
    pub fn standing_holders(
        places: &[crate::PlaceState],
        lands: &std::collections::BTreeMap<String, crate::LandCounts>,
    ) -> Option<OreHolders> {
        crate::ore_claims::standing_holders(places, lands)
    }
}

/// Spoilage.
pub mod spoilage {
    pub use crate::spoilage::keep_days;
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

/// Work to order.
pub mod to_order {
    pub use crate::ledger_ops::levels;
    pub use crate::method_rules::{judged, judging};
}

/// The data of trade.
pub mod trade_data {
    pub use crate::trade_data::PlaceTrade;
    pub use crate::trade_data::last_hour;
    pub use crate::trade_data::market_report::refresh_market_reports;
    pub use crate::trade_data::{Hands, Job, JobKind, TradeCounters};
}

/// Tools and upkeep.
pub mod upkeep {
    pub use crate::upkeep::daily_tools::{cutting_speeds, tools_compete};
    pub use crate::upkeep::level_needs::{Period, level_tool_needs, schedule_levels_exact};
    pub use crate::upkeep::monthly_forecast::forecast_month_upkeep;
    pub use crate::upkeep::monthly_forecast::protect_forecast_reserves;
    pub use crate::upkeep::tool_use::ToolUse;
    pub use crate::upkeep::year_state::YearToDate;
    pub use crate::upkeep::{
        ProductionToolRequest, ShearMonth, allocate_building_production_tools,
    };
}

/// The plenty of waters.
pub mod water {
    pub use crate::water::abundance;
    pub use crate::water::annual_mean;
}

/// The earnings of workshops.
pub mod workshop_earnings {
    /// On the first day of a quarter, count the quarter just ended if it was full, and begin the next.
    ///
    /// # Errors
    /// Returns an error if a total overflows.
    #[inline]
    pub fn close_quarters(
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        date: ck_sim::Date,
    ) -> Result<(), crate::DataError> {
        crate::workshop_earnings::close_quarters(rules, place, date)
    }

    /// Charge the materials that a workshop took from stock into its work, but not its own products.
    ///
    /// # Errors
    /// Returns an error if a total overflows.
    #[inline]
    pub fn materials(
        rules: &crate::Rules,
        building: &mut crate::BuildingState,
        opened: &[u64],
        prices_milli: &[u64],
    ) -> Result<(), crate::DataError> {
        crate::workshop_earnings::materials(rules, building, opened, prices_milli)
    }
}

/// Claims on the land of a place.
pub mod land_claims {
    pub use crate::land_claims::{MATERIALS, MaterialClaims, TerrainClaims};
}

/// The staffing of job pools.
pub mod staffed_production {
    pub use crate::staffed_production::definition;
}

/// The salting of meat and fish.
pub mod salting {
    pub use crate::method_rules::salts;
    pub use crate::rules_data::GOOD;
    pub use crate::rules_data::good;
}

/// The ground that levels may use.
pub mod ground_capacity {
    pub use crate::ground_capacity::{
        Usage, capacity_grounds, cells_of, free_capacity, target_ground,
    };
}

/// The ground that is free for levels.
pub mod free_ground {
    pub use crate::free_ground::{
        claims_after, cutting_reach, joint_budget, level_claim, own_ground_across, own_ground_fits,
        release_saved_sources, saved_cuts,
    };
    pub use crate::free_ground::{overdrawn_ground, planned_ore_claims};
}

/// Exact amounts.
pub mod fractions {
    pub use crate::fractions::{amount, as_rational};
}

/// The jobs that an operation took somebody from.
pub mod lost_jobs {
    pub use crate::lost_jobs::LostJobs;
}

/// The room of stores.
pub mod storage_capacity {
    pub use crate::storage_capacity::{store_capacity_ml, volume_used};
}
