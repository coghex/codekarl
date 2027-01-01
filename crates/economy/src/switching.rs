use super::bigint::Big;
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;
use rayon::prelude::*;
use std::cmp::Ordering;
use std::rc::Rc;

use super::{
    BuildingState, BuildingType, DataError, Date, LandCounts, LevelRecord, LookCadence, Method,
    PlaceState, PopState, Rules,
};
use super::{
    add_counter_units, building_job_pools, choose_terrain, derive_level_sums, give, herd_supplies,
    level_job_pools, manager_factor, method_suitability_pm, missing_data, pool_staffing,
    seasonal_accounts, settle_overflow,
};
use std::collections::BTreeMap;

mod downsize;

#[cfg(test)]
mod tests;

mod candidate_evaluation;
mod capacity_look;
mod chains;
mod fractions;
mod free_ground;
mod fresh_food;
mod ground_capacity;
mod herd_switches;
mod job_ranking;
mod joint_projection;
mod level_settlement;
mod look_dispatch;
mod market_wants;
mod monthly_forecasts;
mod monthly_pause;
mod more_food;
mod place_food;
mod projected_output;
mod projected_staffing;
mod saved_moves;
mod single_level_look;
mod spare;
mod structural_losses;
mod vacated_jobs;
mod wage_offers;
mod work_given_up;
mod work_made;
mod work_wants;
mod worker_settlement;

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

use chains::Chains;
use chains::LevelGroup;
use chains::WorkSet;
use chains::supplied;

pub use fractions::Fraction;
pub use fractions::SignedFraction;
pub(crate) use fractions::as_rational;

use ground_capacity::PlaceLookContext;
use ground_capacity::Usage;
use ground_capacity::capacity_grounds;
use ground_capacity::cells_of;
use ground_capacity::free_capacity;
pub(crate) use ground_capacity::ground_use;
use ground_capacity::target_ground;

use herd_switches::herd_loss;
use herd_switches::herd_output;
use herd_switches::is_land;
#[cfg(test)]
use herd_switches::natural_herd_value;
use herd_switches::switching_heads;
use herd_switches::switching_heads_for;

use job_ranking::had_as_later_kind;
use job_ranking::ranked_jobs;
use job_ranking::ranking_owners;
use job_ranking::resolve_alone;
use job_ranking::resolve_alone_in_place;
#[cfg(test)]
use job_ranking::trim_and_rank_jobs;
use job_ranking::trim_and_rank_jobs_for_days;
#[cfg(test)]
use job_ranking::trim_jobs;

use joint_projection::JointProjection;
use joint_projection::LookUpkeep;
use joint_projection::current_joint_projection;
#[cfg(test)]
use joint_projection::joint_projection;
use joint_projection::joint_projection_with_upkeep;
pub(crate) use joint_projection::look_month_output;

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
pub(super) use level_settlement::validate_carries_across_levels;
#[cfg(test)]
use level_settlement::validate_carries_for_levels;

pub use look_dispatch::Look;
pub use look_dispatch::MoveLook;
pub use look_dispatch::MovePlan;
#[cfg(test)]
use look_dispatch::forecast_start;
pub use look_dispatch::look;
pub use look_dispatch::look_in_year;
pub use look_dispatch::look_in_year_seeded;
#[cfg(test)]
pub(super) use look_dispatch::look_in_year_with_test_offers;
#[cfg(test)]
use look_dispatch::look_on_day;
#[cfg(test)]
pub(super) use look_dispatch::look_with_test_offers;
pub(super) use look_dispatch::looks_today;
#[cfg(test)]
use look_dispatch::own_look_place_id;
pub(super) use look_dispatch::plan_place_switches;
pub(super) use look_dispatch::weighed_today;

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

use monthly_forecasts::CrewFactors;
use monthly_forecasts::LevelForecast;
use monthly_forecasts::Span;
use monthly_forecasts::at_their_distance;
use monthly_forecasts::method_units;
use monthly_forecasts::monthly_forecast_values;
use monthly_forecasts::monthly_herding_value;
use monthly_forecasts::monthly_level_forecasts;
use monthly_forecasts::monthly_level_profit;
use monthly_forecasts::monthly_level_value;
pub(super) use monthly_forecasts::normal_forecast_value;
#[cfg(test)]
use monthly_forecasts::prime_forecast_raw;

#[cfg(test)]
pub(super) use monthly_pause::monthly_pause;
pub(super) use monthly_pause::monthly_pause_seeded;

use projected_output::add_weight_byproducts;
use projected_output::output;

use projected_staffing::amount;
use projected_staffing::crew_production_staffing;
use projected_staffing::definition;
#[cfg(test)]
use projected_staffing::forecast_staffing;
use projected_staffing::forecast_staffing_crew;
#[cfg(test)]
use projected_staffing::projected_staffing;
use projected_staffing::projected_staffing_candidate;
use projected_staffing::projected_staffing_nominal;
use projected_staffing::scale_fraction;
use projected_staffing::staffing;

use fresh_food::FreshWants;
use fresh_food::household_wants;
pub(crate) use fresh_food::opening_salted_orders;

use free_ground::claims_after;
use free_ground::cutting_reach;
use free_ground::joint_budget;
use free_ground::level_claim;
pub(crate) use free_ground::overdrawn_ground;
use free_ground::own_cells;
use free_ground::own_ground_across;
use free_ground::own_ground_fits;
use free_ground::planned_cuts;
use free_ground::saved_cuts;

use saved_moves::planned_ore_claims;
use saved_moves::release_saved_sources;
#[cfg(test)]
pub(super) use saved_moves::run_place_switches;
pub(super) use saved_moves::run_place_switches_with_estates;
#[cfg(test)]
use saved_moves::saved_groups;

use single_level_look::look_in_year_with_context;

#[cfg(test)]
use more_food::Asked;
use more_food::{Making, Meals};
use place_food::{Eaters, FoodBefore, NewOutput, RecipeYield, Standing, less, lost_by};

use spare::Allocations;
use spare::to_spare;
use spare::with_lots;

use structural_losses::HerdSwitch;
pub use structural_losses::StructuralUpkeepOutcome;
pub use structural_losses::release_ruin_employment;
pub use structural_losses::settle_collapse;
use structural_losses::settle_lost_units;
pub use structural_losses::settle_place_structural_upkeep;
pub use structural_losses::settle_structural_upkeep;

#[cfg(test)]
pub(super) use wage_offers::business_value;
pub(super) use wage_offers::business_value_at;
#[cfg(test)]
pub(super) use wage_offers::commit_wage_offers;
pub(super) use wage_offers::commit_wage_offers_for_days;
pub(super) use wage_offers::paid_share;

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

pub(crate) use vacated_jobs::{Day, LostJobs, fill_emptied, fill_vacated_jobs};
use work_wants::SaltingWants;
use work_wants::WorkWants;
use work_wants::goods_at_hand;
use work_wants::has_some;
use work_wants::held_free;
use work_wants::takes;
use work_wants::work_wants;

#[cfg(test)]
use worker_settlement::Freed;
pub(crate) use worker_settlement::ReturnsTogether;
pub(crate) use worker_settlement::offer_each_return;
pub(super) use worker_settlement::offer_flagged_returns;
#[cfg(test)]
use worker_settlement::offer_released;
#[cfg(test)]
pub(super) use worker_settlement::place_internal;
pub(crate) use worker_settlement::settle_sex_jobs;
#[cfg(test)]
use worker_settlement::transfer_sex;
pub(super) use worker_settlement::{InternalMove, place_internal_for_days};
