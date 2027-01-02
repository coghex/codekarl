//! The daily and monthly step: what it takes from the crates below, and its three parts.

use std::collections::BTreeMap;

use ck_sim::{Date, days_in_month};
use rayon::prelude::*;

use crate::daily_consumption::{ConsumptionError, run_noon_consumption_in_transaction};
use crate::hiring_step::{harvest_labour, place_demography, place_hiring, vacated_jobs};
use crate::internal::{
    PendingOverflow, WAGE_HISTORY_MONTHS, add_counter_units, boat_wear, body, building_condition,
    church_light, common_grazing, culture_populations, daily_ledger, daily_production, daily_stage,
    diet_rows, evening_keeping, food_credit, food_lots, food_plan, fuel, herd, herd_condition,
    herding_care, liquidate_insolvent_with_locks, manager_factor, missing_data, ore_claims,
    pay_committed_wages_with_locks, payday_plan, pool_staffing, prepare_place_counters,
    reconcile_intervening_stock, record_trial_contacts, record_workshop_owners, roll_counter_month,
    roll_counter_month_preserving_demography, settle_overflow_credited, spoilage, status,
    storage_keeper_claims_with_days, stored_feed, to_order, total_herds, total_stored_goods,
    trade_data, upkeep, wage_offers, water, workers_part, workshop_earnings,
};
use crate::market_step::{
    good_market, look_days, market,
    market_prices::{update_daily_prices_at, validate_saved_prices_for_step},
    swap,
};
use crate::planner as switching;
use crate::trade_step::trade;
use crate::{
    BuildingState, BuildingType, DataError, EconomyState, LandCounts, MATURE_PAYDAYS, NearbyPlace,
    PlaceProductionLedger, PlaceState, ProductionLedger, Rules, building_job_pools,
    condition_start, culture_goods, daily_recipe, herd_maximums, herd_rooms, place_hour,
    population, rehydrate_market_prices, resolve_owner_shares, run_supper,
    run_trade_hour_with_quality, security, working_method_levels,
};

/// The contracts of the day: what the crates below show to everyone, and the passes that only the step runs.
mod contracts {
    pub(super) use crate::contract_step::contracts::*;
    pub(super) use crate::contracts::{
        PlaceEstateLocks, month_food_reference, reconcile_herd_step,
    };
}

#[path = "daily_requests.rs"]
pub(crate) mod daily_requests;
#[path = "daily_sequence.rs"]
pub(crate) mod daily_sequence;
#[path = "production_payday.rs"]
pub(crate) mod production_payday;

pub use daily_requests::{
    JointDailyInputs, run_daily_economy, run_daily_economy_with_climate,
    run_daily_economy_with_context, run_daily_economy_with_degree_hours,
    run_daily_economy_with_floors, run_daily_economy_with_land, run_daily_economy_with_quality,
    run_daily_economy_with_trade_neighbours, run_joint_daily_economy, run_noon_economy,
};
use daily_requests::{OrderedProduction, record_degree_hours, replay_ordered_production};
use daily_sequence::run_daily_economy_impl;
use production_payday::monthly_production;
pub use production_payday::run_closing_payday;
