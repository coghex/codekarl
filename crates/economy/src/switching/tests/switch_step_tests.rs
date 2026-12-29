//! Decision, plan application and replay test modules.

use crate::switching::*;
use crate::tests::{farm_with, good_at, level, level_rules, shipped_production_fixture};
use crate::{EconomyState, HerdYield, derive_level_sums, validate_level_records};
use ck_sim::Canonical;

#[path = "candidate_errors.rs"]
mod candidate_errors;
#[path = "decision_schedule.rs"]
mod decision_schedule;
#[path = "downsizing.rs"]
mod downsizing;
#[path = "joint_payday.rs"]
mod joint_payday;
#[path = "roomless_herds.rs"]
mod roomless_herds;
#[path = "saved_downsize_cases.rs"]
mod saved_downsize_cases;
#[path = "saved_replay.rs"]
mod saved_replay;
#[path = "shared_land.rs"]
mod shared_land;
#[path = "step_support.rs"]
mod step_support;
#[path = "switch_schedule.rs"]
mod switch_schedule;
use step_support::{
    YEAR, apply_plans, culling, decision_day, good_named, held, hungry_march, march, methods, on,
    step, step_at, winter_march, without_herd_food,
};
