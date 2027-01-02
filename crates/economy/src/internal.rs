//! What the crates above this one need of its private parts to run a day. It is no interface for other callers: `ck-economy-world` does
//! not pass it on, and an item leaves it once the module that holds it has moved to a crate of its own.
//!
//! A module here has the name of the module whose items it opens, beside what that one shows to everyone.

pub mod trade;
pub mod trade_tests;

pub use crate::building_orders::no_building_fuel_reserves;
pub use crate::counter_records::{
    add_counter_units, prepare_place_counters, roll_counter_month,
    roll_counter_month_preserving_demography,
};
pub use crate::culture_targets::culture_populations;
pub use crate::culture_targets::record_trial_contacts;
pub use crate::daily_consumption::{ConsumptionError, run_noon_consumption_in_transaction};
pub use crate::herd_capacity::herding_care;
pub use crate::herd_capacity::{herd_standard_level, herding_soft_maximums_exact};
pub use crate::liquidation_payday::liquidate_insolvent_with_locks;
pub use crate::market_prices::{update_daily_prices_at, validate_saved_prices_for_step};
pub use crate::overflow_settlement::settle_overflow;
pub use crate::overflow_settlement::settle_overflow_credited;
pub use crate::ownership_shares::record_workshop_owners;
pub use crate::ownership_shares::{is_craft_workshop, owner_pop_kind};
pub use crate::payday_credits::PendingOverflow;
pub use crate::rules_data::missing_data;
pub use crate::seasonal_accounts::{method_suitability_pm, production_season, seasonal_accounts};
pub use crate::staffed_production::{manager_factor, pool_staffing};
pub use crate::stock_ledger::{reconcile_intervening_stock, total_herds, total_stored_goods};
pub use crate::storehouse_payments::storage_keeper_claims_with_days;
pub use crate::wage_payments::{WAGE_HISTORY_MONTHS, pay_committed_wages_with_locks};

pub mod opening;
pub mod opening_replay;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod replay_testing;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod testing;

/// The wear of boats.
pub mod boat_wear {
    pub use crate::boat_wear::owes;

    /// Work out the ways still missing in the places whose land is given.
    ///
    /// # Errors
    /// Returns an error for a boat that does not fit its level or its land.
    #[inline]
    pub fn fill_ways(
        rules: &crate::Rules,
        land_by_place: &std::collections::BTreeMap<String, crate::LandCounts>,
        state: &mut crate::EconomyState,
    ) -> Result<(), crate::DataError> {
        crate::boat_wear::fill_ways(rules, land_by_place, state)
    }

    /// Pay the wear that is due on the 1st, and add what it took to `taken`.
    ///
    /// # Errors
    /// Returns an error for wear or stock that does not fit the rules.
    #[inline]
    pub fn settle(
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        locks: &crate::contracts::PlaceEstateLocks,
        taken: &mut [u64],
    ) -> Result<(), crate::DataError> {
        crate::boat_wear::settle(rules, place, locks, taken)
    }
}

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
        crews: &crate::daily_production::PresentCrews,
    ) -> Option<Vec<ck_sim::exact_ratio::ExactRatio>> {
        crate::body::production_factors(rules, place, building_index, pools, crews)
    }
}

/// The calendar and the food of a year, as the start and the planner both reckon them.
pub mod start_formulas {
    pub use crate::start_formulas::{Food, FoodYear, KEEPS_DAYS, Room, YEAR_KCAL, foods};
}

/// Repair work.
pub mod building_condition {
    pub use crate::building_condition::repair_economics::producer_pool_indices;
    pub use crate::building_condition::take_daily_repair_work;
}

/// The lamps of churches.
pub mod church_light {
    pub use crate::church_light::lamps;
}

/// Labour owed to lords.
pub mod clientship {
    pub use crate::clientship::labour::release_finished_labour;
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

/// Contracts, and the goods and animals they hold.
pub mod contracts {
    pub use crate::contracts::keeper_payments::{pay_keeper_debts_traced, pay_keeper_wages_traced};
    pub use crate::contracts::noon_stage::run_noon_stage_owned;
    pub use crate::contracts::{PlaceEstateLocks, month_food_reference};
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
    pub use crate::daily_production::carry_and_day_yields::TICKS_PER_UNIT;
    pub use crate::daily_production::holds_debits_and_attendance::sample_attendance_crews;
    pub use crate::daily_production::pooled_effective_days;
    pub use crate::daily_production::raw_accrual_and_staffing::{
        accrue_raw_good, accrue_raw_pooled, accrue_raw_pooled_exact, level_staffed_micro,
    };
}

/// The steps of a day's production.
pub mod daily_stage {
    pub use crate::daily_stage::feeding::{feed_place, release_starved};
    pub use crate::daily_stage::morning_planning::{PlaceMorning, has_process_input};
    pub use crate::daily_stage::production_ledger::{add_production, production_snapshots};
    pub use crate::daily_stage::work_to_order::work_orders;
    pub use crate::daily_stage::{RawBuildingDay, RawPlaceDay};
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

/// Work left for the evening.
pub mod evening_keeping {
    pub use crate::evening_keeping::work_left;
}

/// The food worth of recipe goods.
pub mod food_credit {
    pub use crate::food_credit::building_recipe_rates;
}

/// The homes' shares of stored food.
pub mod food_lots {
    pub use crate::food_lots::{FoodLots, FoodStore};
}

/// The food plans of homes.
pub mod food_plan {
    pub use crate::food_plan::alms::AlmsDay;
    pub use crate::food_plan::work::{renew, tell};
}

/// Fuel for homes, and what it leaves for work.
pub mod fuel {
    pub use crate::fuel::after_homes::{LookFuel, SpareFuel, SpareTallow};
    pub use crate::fuel::after_homes::{is_zero_procurement_input, only_spare_fuel};
    pub use crate::fuel::class_ranking;
    pub use crate::fuel::fuel_year_target;
    pub use crate::fuel::surplus::is_home_fuel;

    /// Set the warmth beyond need that each home of a place can afford from what the locks leave it.
    ///
    /// # Errors
    /// Returns an error for inconsistent stock or fuel rules.
    #[inline]
    pub fn assign_comfort_with_locks(
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        locks: &crate::contracts::PlaceEstateLocks,
    ) -> Result<(), crate::DataError> {
        crate::fuel::assign_comfort_with_locks(rules, place, locks)
    }

    /// The fuel that homes can spare for work.
    pub mod after_homes {
        pub use crate::fuel::after_homes::{LookFuel, Spare, set_weighed, weighed};
        pub use crate::fuel::after_homes::{
            SpareFuel, any_spare, ask_in_the_morning, forget, held, keep_for_the_looks,
            spend_upkeep, to_ask,
        };
        pub use crate::fuel::after_homes::{asked, fuel_margin_allows};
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

/// The days on which buildings look at their work.
pub mod look_days {
    pub use crate::look_days::look_on_day;
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::look_days::own_look_place_id;
    pub use crate::look_days::weighed_today;
}

/// The noon market.
pub mod market {
    pub use crate::market::opening_and_dispatch::{DUG, NoonDay};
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

/// What a building keeps at payday.
pub mod payday_plan {
    pub use crate::payday_plan::month_of_inputs;
}

/// Births, ageing, sickness and death.
pub mod place_demography {
    pub use crate::place_demography::Inputs;

    /// Apply the noon transitions to a private copy, which the caller discards on an error.
    ///
    /// # Errors
    /// Returns an error for an inconsistent census, place or map input.
    #[inline]
    pub fn apply_in_transaction(
        rules: &crate::Rules,
        next: &mut crate::EconomyState,
        inputs: &Inputs<'_>,
    ) -> Result<(), crate::DataError> {
        crate::place_demography::apply_in_transaction(rules, next, inputs)
    }
}

/// The month of hiring and rent.
pub mod place_hiring {
    pub use crate::place_hiring::MonthlyInputs;
    pub use crate::place_hiring::monthly::monthly_phase_traced;
    pub use crate::place_hiring::monthly::{FillInputs, fill_places};
}

/// Spoilage.
pub mod spoilage {
    pub use crate::spoilage::keep_days;
    pub use crate::spoilage::losses::spoil_place;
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

/// The noon exchange.
pub mod swap {
    pub use crate::swap::run_noon_exchange_traced;
}

/// Work to order.
pub mod to_order {
    pub use crate::to_order::close_month;
    pub use crate::to_order::room::{hold_planned, note_rooms};
    pub use crate::to_order::{judged, judges, judging_type, levels, refuse_real};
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

/// Jobs that lost their worker.
pub mod vacated_jobs {
    pub use crate::vacated_jobs::Emptied;
    pub use crate::vacated_jobs::fill_emptied;
    pub use crate::vacated_jobs::{Day, fill_vacated_jobs};
}

/// The wages that buildings offer.
pub mod wage_offers {
    pub use crate::wage_offers::commit_wage_offers_for_days;
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::wage_offers::{business_value, commit_wage_offers};
    pub use crate::wage_offers::{business_value_at, herd_output, paid_share};
}

/// The plenty of waters.
pub mod water {
    pub use crate::water::abundance;
    pub use crate::water::annual_mean;
}

/// The workers' part of a building's stock.
pub mod workers_part {
    pub use crate::workers_part::{begin_day, settle_unpaid_draws};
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

/// The inputs of recipes.
pub mod supply {
    pub use crate::supply::targets::yearly_batches;
}

/// The staffing of job pools.
pub mod staffed_production {
    pub use crate::staffed_production::definition;
}

/// The stores of workshops.
pub mod workshop_store {
    pub use crate::workshop_store::crowded;
}

/// Workers who lose or find a place.
pub mod worker_settlement {
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::worker_settlement::place_internal;
    pub use crate::worker_settlement::settle_sex_jobs;
    pub use crate::worker_settlement::{
        Freed, TransferSex, offer_flagged_returns, offer_released, transfer_sex,
    };
}

/// The order of jobs by pay.
pub mod job_ranking {
    pub use crate::job_ranking::ranked_jobs;
    pub use crate::job_ranking::trim_and_rank_jobs_for_days;
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::job_ranking::{trim_and_rank_jobs, trim_jobs};
}

/// The salting of meat and fish.
pub mod salting {
    pub use crate::salting::GOOD;
    pub use crate::salting::{Forecast, batches_for, good, room, salts};
}

/// The fresh food of the homes.
pub mod fresh_food {
    pub use crate::fresh_food::{FreshWants, household_wants};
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

/// Levels and heads lost with a building.
pub mod structural_losses {
    pub use crate::structural_losses::{
        HerdSwitch, is_land, settle_lost_units, switching_heads_for, validate_carries_across_levels,
    };
    pub use crate::structural_losses::{
        settle_collapse, settle_place_structural_upkeep, settle_structural_upkeep,
    };
}

/// Exact amounts.
pub mod fractions {
    pub use crate::fractions::{amount, as_rational};
}

/// The forecasts of a building's year.
pub mod forecast {

    /// What a forecast year receives from outside.
    pub mod allocations {
        pub use crate::forecast::allocations::{Allocations, supplied, takes};
    }

    /// The crew of a forecast.
    pub mod crew_staffing {
        pub use crate::forecast::crew_staffing::{crew_production_staffing, scale_fraction};
    }

    /// The joint year of a building's levels.
    pub mod joint_projection {
        #[cfg(any(test, feature = "test-fixtures"))]
        pub use crate::forecast::joint_projection::joint_projection;
        pub use crate::forecast::joint_projection::{
            JointProjection, LookUpkeep, current_joint_projection, joint_projection_with_upkeep,
            look_month_output,
        };
        pub use crate::forecast::joint_projection::{
            MonthOutput, MonthOutputRows, raw_gross, sparse_output,
        };
    }

    /// The months of a forecast.
    pub mod monthly_forecasts {
        pub use crate::forecast::monthly_forecasts::{
            CrewFactors, Span, add_weight_byproducts, method_units, monthly_forecast_values,
            monthly_level_profit,
        };
        pub use crate::forecast::monthly_forecasts::{
            monthly_herding_value, monthly_level_value, needed_raw_goods, normal_forecast_value,
            prime_forecast_raw, prime_forecast_raw_cached,
        };
    }
}

/// The work of recipes.
pub mod recipe {
    pub use crate::recipe::batch_settlement::ForecastTrace;
    pub use crate::recipe::milk_year::MilkMade;
    pub use crate::recipe::monthly_projection::{monthly_recipe_projection, monthly_recipe_values};
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::recipe::pooled_settlement::settle_all_exact;
    pub use crate::recipe::projected_milk_food_cached;
}

/// The jobs that an operation took somebody from.
pub mod lost_jobs {
    pub use crate::lost_jobs::LostJobs;
}

/// What comes into stores.
pub mod stock_receipts {
    pub use crate::stock_receipts::{receive_building, receive_storehouse};
}

/// The checks of saved levels.
pub mod production_validation {
    pub use crate::production_validation::{check_level_records, check_production_carries};
}

/// What homes order.
pub mod market_orders {
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::market_orders::daily_market_orders;
}

/// What homes want in a year.
pub mod food_targets {
    pub use crate::food_targets::projected_pop_orders;
}

/// The room of stores.
pub mod storage_capacity {
    pub use crate::storage_capacity::{store_capacity_ml, volume_used};
}

/// The hiring of one place as tests use it.
#[cfg(any(test, feature = "test-fixtures"))]
pub mod local_employment {
    pub use crate::local_employment::fill_local_hiring;
}

/// What homes lack over a year, and what would mend it.
pub mod pop_diets {
    pub use crate::pop_diets::YearNeeds;
}
