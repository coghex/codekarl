//! Forecast, capacity and settlement test modules.

use crate::switching::*;
use ck_sim::Canonical;

#[path = "annual_projections.rs"]
mod annual_projections;
#[path = "boiling.rs"]
mod boiling;
#[path = "candidate_cache.rs"]
mod candidate_cache;
#[path = "capacity_forecasts.rs"]
mod capacity_forecasts;
#[path = "capacity_switches.rs"]
mod capacity_switches;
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
#[path = "fuel_and_wood.rs"]
mod fuel_and_wood;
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
#[path = "material_moves.rs"]
mod material_moves;
#[path = "mixed_jobs.rs"]
mod mixed_jobs;
#[path = "ore_claims.rs"]
mod ore_claims;
#[path = "output_reuse.rs"]
mod output_reuse;
#[path = "parallel_settlement.rs"]
mod parallel_settlement;
#[path = "pause_transitions.rs"]
mod pause_transitions;
#[path = "raw_priming_reuse.rs"]
mod raw_priming_reuse;
#[path = "settlement_staffing.rs"]
mod settlement_staffing;
#[path = "shore_and_stone.rs"]
mod shore_and_stone;
#[path = "source_candidates.rs"]
mod source_candidates;
#[path = "split_capacity.rs"]
mod split_capacity;
#[path = "staffing_forecasts.rs"]
mod staffing_forecasts;
#[path = "structural_collapses.rs"]
mod structural_collapses;
#[path = "upkeep_forecasts.rs"]
mod upkeep_forecasts;
#[path = "worker_placement.rs"]
mod worker_placement;
use fraction_support::{
    add_abandoned_camp, capacity_review_fixture, fixture, ranked_transfer_fixture,
    storehouse_after_a_peasant_farm, test_look_in_year, test_make_move, test_offers,
};
