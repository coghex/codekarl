//! Forecast, capacity and settlement test modules.

use crate::switching::*;
use ck_sim::Canonical;

#[path = "annual_projections.rs"]
mod annual_projections;
#[path = "boiler_receipts.rs"]
mod boiler_receipts;
#[path = "boiling.rs"]
mod boiling;
#[path = "butchers.rs"]
mod butchers;
#[path = "candidate_cache.rs"]
mod candidate_cache;
#[path = "capacity_forecasts.rs"]
mod capacity_forecasts;
#[path = "capacity_switches.rs"]
mod capacity_switches;
#[path = "chain_support.rs"]
mod chain_support;
#[path = "chains.rs"]
mod chains;
#[path = "collapse_storage.rs"]
mod collapse_storage;
#[path = "field_ground.rs"]
mod field_ground;
#[path = "fraction_carries.rs"]
mod fraction_carries;
#[path = "fraction_support.rs"]
mod fraction_support;
#[path = "free_ground.rs"]
mod free_ground;
#[path = "fresh_food.rs"]
mod fresh_food;
#[path = "fuel_and_wood.rs"]
mod fuel_and_wood;
#[path = "given_up_food.rs"]
mod given_up_food;
#[path = "held_levels.rs"]
mod held_levels;
#[path = "herd_capacity.rs"]
mod herd_capacity;
#[path = "job_ranking.rs"]
mod job_ranking;
#[path = "joint_upkeep_transaction.rs"]
mod joint_upkeep_transaction;
#[path = "level_distance.rs"]
mod level_distance;
#[path = "level_output_cache.rs"]
mod level_output_cache;
#[path = "look_support.rs"]
mod look_support;
#[path = "lots.rs"]
mod lots;
#[path = "makes_more.rs"]
mod makes_more;
#[path = "material_moves.rs"]
mod material_moves;
#[path = "mills.rs"]
mod mills;
#[path = "mixed_jobs.rs"]
mod mixed_jobs;
#[path = "more_food.rs"]
mod more_food;
#[path = "ore_claims.rs"]
mod ore_claims;
#[path = "output_reuse.rs"]
mod output_reuse;
#[path = "parallel_settlement.rs"]
mod parallel_settlement;
#[path = "pause_transitions.rs"]
mod pause_transitions;
#[path = "place_food.rs"]
mod place_food;
#[path = "raw_priming_reuse.rs"]
mod raw_priming_reuse;
#[path = "salting.rs"]
mod salting;
#[path = "settlement_staffing.rs"]
mod settlement_staffing;
#[path = "shore_and_stone.rs"]
mod shore_and_stone;
#[path = "source_candidates.rs"]
mod source_candidates;
#[path = "spare.rs"]
mod spare;
#[path = "split_capacity.rs"]
mod split_capacity;
#[path = "staffing_forecasts.rs"]
mod staffing_forecasts;
#[path = "structural_collapses.rs"]
mod structural_collapses;
#[path = "upkeep_forecasts.rs"]
mod upkeep_forecasts;
#[path = "work_given_up.rs"]
mod work_given_up;
#[path = "work_wants.rs"]
mod work_wants;
use crate::fixtures::{
    ranked_transfer_fixture, storehouse_after_a_peasant_farm, two_producers as fixture,
};
use fraction_support::{capacity_review_fixture, saved_grounds_fit};
use look_support::{five_unit_farm, level_group, test_look_in_year, test_make_move, test_offers};
