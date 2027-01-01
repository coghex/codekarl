use super::bigint::Big;
use ck_sim::exact_ratio::ExactRatio;
#[cfg(test)]
use num_bigint::BigInt;
use rayon::prelude::*;
use std::cmp::Ordering;
use std::rc::Rc;

#[cfg(test)]
use super::LookCadence;
use super::{
    BuildingState, BuildingType, DataError, Date, LandCounts, LevelRecord, Method, PlaceState,
    PopState, Rules,
};
use super::{
    add_counter_units, building_job_pools, derive_level_sums, herd_supplies, level_job_pools,
    manager_factor, method_suitability_pm, missing_data, pool_staffing, seasonal_accounts,
    settle_overflow,
};
use std::collections::BTreeMap;

mod downsize;

// `planner_tests` is set by the build script: the tests here run once, not again where `ck-economy` takes this file by path.
#[cfg(test)]
#[cfg(planner_tests)]
mod tests;

mod candidate_evaluation;
mod capacity_look;
pub(crate) mod chains;
mod herd_switches;
pub(crate) mod level_settlement;
mod look_context;
pub(crate) mod look_dispatch;
mod market_wants;
pub(crate) mod monthly_pause;
mod more_food;
mod place_food;
mod projected_output;
mod projected_staffing;
pub(crate) mod saved_moves;
mod single_level_look;
mod spare;
mod work_given_up;
mod work_made;
mod work_wants;

use candidate_evaluation::CandidateKey;
use candidate_evaluation::CandidateParts;
use candidate_evaluation::SourceEvaluation;
use candidate_evaluation::add_quantities;
use candidate_evaluation::candidate_key;
use candidate_evaluation::candidate_parts;
use candidate_evaluation::single_sources;
use candidate_evaluation::source_evaluation;
use candidate_evaluation::unpaid_value;

#[cfg(test)]
use capacity_look::CandidateResults;
#[cfg(test)]
use capacity_look::gather_in_candidate_order;
use capacity_look::look_capacity;

use crate::forecast::allocations::{supplied, takes};
use chains::Chains;
use chains::LevelGroup;
use chains::WorkSet;

pub use crate::fractions::Fraction;
pub use crate::fractions::SignedFraction;
use crate::fractions::as_rational;
#[cfg(test)]
pub(crate) use monthly_pause::monthly_pause_seeded;

use crate::ground_capacity::Usage;
use crate::ground_capacity::capacity_grounds;
use crate::ground_capacity::cells_of;
use crate::ground_capacity::free_capacity;
use crate::ground_capacity::target_ground;
use look_context::PlaceLookContext;

use crate::structural_losses::is_land;
use crate::structural_losses::switching_heads_for;
use crate::wage_offers::herd_output;
use herd_switches::herd_loss;
#[cfg(test)]
use herd_switches::natural_herd_value;
use herd_switches::switching_heads;

#[cfg(test)]
use crate::job_ranking::ranked_jobs;
#[cfg(test)]
use crate::job_ranking::trim_and_rank_jobs;
use crate::job_ranking::trim_and_rank_jobs_for_days;
#[cfg(test)]
use crate::job_ranking::trim_jobs;

use crate::forecast::joint_projection::JointProjection;
use crate::forecast::joint_projection::LookUpkeep;
use crate::forecast::joint_projection::current_joint_projection;
#[cfg(test)]
use crate::forecast::joint_projection::joint_projection;
use crate::forecast::joint_projection::joint_projection_with_upkeep;
use crate::forecast::joint_projection::look_month_output;

use crate::structural_losses::validate_carries_across_levels;
pub(crate) use level_settlement::AfterState;
#[cfg(test)]
use level_settlement::SettlementContext;
use level_settlement::candidate_for_move;
use level_settlement::founded_herd;
use level_settlement::founds_land;
use level_settlement::make_move;
use level_settlement::new_level;
#[cfg(test)]
use level_settlement::replace_levels;
#[cfg(test)]
use level_settlement::validate_carries_for_levels;

use crate::look_days::look_on_day;
#[cfg(test)]
use crate::look_days::own_look_place_id;
pub use look_dispatch::Look;
pub use look_dispatch::MoveLook;
pub use look_dispatch::MovePlan;
#[cfg(test)]
use look_dispatch::forecast_start;
pub use look_dispatch::look;
pub use look_dispatch::look_in_year;
pub use look_dispatch::look_in_year_seeded;
#[cfg(test)]
pub(crate) use look_dispatch::plan_place_switches;
#[cfg(any(test, feature = "test-fixtures"))]
pub use look_dispatch::{look_in_year_with_test_offers, look_with_test_offers};

use market_wants::Counted;
#[cfg(any(test, feature = "test-fixtures"))]
pub use market_wants::FixedPlaceWants;
use market_wants::Wanted;
use market_wants::WantedBase;
#[cfg(any(test, feature = "test-fixtures"))]
pub use market_wants::fix_place_wants;
use market_wants::fixed_place_wants;
use market_wants::own_output;
use market_wants::paid_units;
use market_wants::positive_difference;
use market_wants::value;
#[cfg(test)]
use market_wants::value_by_good;
use market_wants::value_with_cuts;
#[cfg(test)]
use market_wants::wanted;
#[cfg(test)]
use market_wants::wanted_base;
use market_wants::wanted_base_under;
use market_wants::wanted_without;
use market_wants::wants_of_others;

use crate::forecast::monthly_forecasts::CrewFactors;
use crate::forecast::monthly_forecasts::Span;
use crate::forecast::monthly_forecasts::method_units;
use crate::forecast::monthly_forecasts::monthly_forecast_values;
#[cfg(test)]
use crate::forecast::monthly_forecasts::monthly_herding_value;
use crate::forecast::monthly_forecasts::monthly_level_profit;
#[cfg(test)]
use crate::forecast::monthly_forecasts::monthly_level_value;
#[cfg(test)]
use crate::forecast::monthly_forecasts::normal_forecast_value;
#[cfg(test)]
use crate::forecast::monthly_forecasts::prime_forecast_raw;

#[cfg(test)]
pub(crate) use monthly_pause::monthly_pause;

use crate::forecast::monthly_forecasts::add_weight_byproducts;
use projected_output::output;

#[cfg(test)]
use crate::forecast::crew_staffing::crew_production_staffing;
use crate::forecast::crew_staffing::scale_fraction;
use crate::fractions::amount;
use crate::staffed_production::definition;
#[cfg(test)]
use projected_staffing::forecast_staffing;
use projected_staffing::forecast_staffing_crew;
#[cfg(test)]
use projected_staffing::projected_staffing;
use projected_staffing::projected_staffing_candidate;
use projected_staffing::projected_staffing_nominal;
use projected_staffing::staffing;

use crate::fresh_food::FreshWants;
use crate::fresh_food::household_wants;

use crate::free_ground::claims_after;
use crate::free_ground::cutting_reach;
use crate::free_ground::joint_budget;
use crate::free_ground::level_claim;
#[cfg(test)]
use crate::free_ground::overdrawn_ground;
use crate::free_ground::own_ground_across;
use crate::free_ground::own_ground_fits;
use crate::free_ground::saved_cuts;

#[cfg(test)]
use crate::free_ground::planned_ore_claims;
use crate::free_ground::release_saved_sources;
#[cfg(test)]
pub(super) use saved_moves::run_place_switches;
#[cfg(test)]
pub(crate) use saved_moves::run_place_switches_with_estates;
#[cfg(test)]
use saved_moves::saved_groups;

use single_level_look::look_in_year_with_context;

#[cfg(test)]
use more_food::Asked;
use more_food::Making;
use more_food::Meals;
use place_food::Eaters;
use place_food::FoodBefore;
use place_food::NewOutput;
use place_food::RecipeYield;
use place_food::Standing;
use place_food::less;
use place_food::lost_by;

#[cfg(test)]
use crate::forecast::allocations::Allocations;
use spare::to_spare;
use spare::with_lots;

#[cfg(test)]
use crate::building_condition::StructuralUpkeepOutcome;
use crate::structural_losses::HerdSwitch;
#[cfg(test)]
use crate::structural_losses::settle_collapse;
use crate::structural_losses::settle_lost_units;
#[cfg(test)]
use crate::structural_losses::settle_place_structural_upkeep;
#[cfg(test)]
use crate::structural_losses::settle_structural_upkeep;

#[cfg(test)]
use crate::wage_offers::business_value;
#[cfg(test)]
use crate::wage_offers::business_value_at;
#[cfg(test)]
use crate::wage_offers::commit_wage_offers;
#[cfg(test)]
use crate::wage_offers::commit_wage_offers_for_days;
use crate::wage_offers::paid_share;

use work_given_up::GivenUp;
use work_given_up::ReplayInput;
use work_given_up::earned;
use work_given_up::gain;
use work_given_up::joint_value;
use work_given_up::keep_heads;
use work_given_up::margin;
use work_given_up::vacant_year;
use work_made::goods_made;
use work_made::makes_more;

#[cfg(test)]
use crate::lost_jobs::LostJobs;
use crate::vacated_jobs::Day;
use crate::vacated_jobs::fill_emptied;
#[cfg(test)]
use crate::vacated_jobs::fill_vacated_jobs;
use work_wants::SaltingWants;
use work_wants::WorkWants;
use work_wants::goods_at_hand;
use work_wants::has_some;
use work_wants::held_free;
use work_wants::work_wants;

#[cfg(test)]
use crate::worker_settlement::Freed;
#[cfg(test)]
use crate::worker_settlement::offer_flagged_returns;
#[cfg(test)]
use crate::worker_settlement::offer_released;
#[cfg(test)]
use crate::worker_settlement::place_internal;
use crate::worker_settlement::settle_sex_jobs;
