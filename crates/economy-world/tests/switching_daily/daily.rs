//! Decision, plan application and replay test modules.

use std::collections::BTreeMap;

use crate::tests::{farm_with, good_at, level, level_rules, shipped_production_fixture};
use crate::{
    DataError, EconomyState, HerdYield, LandCounts, LevelRecord, LookCadence, PlaceState, Rules,
    derive_level_sums, validate_level_records,
};
use ck_economy::bigint::Big;
use ck_economy::internal::ground_capacity::{Usage, free_capacity};
use ck_economy::internal::staffed_production::definition;
use ck_economy::internal::{method_suitability_pm, missing_data, seasonal_accounts};
use ck_economy_market::internal::look_days::look_on_day;
use ck_economy_switching::internal::{
    LevelGroup, make_move, monthly_pause_seeded, plan_place_switches, run_place_switches,
};
use ck_economy_world::switching::*;
use ck_sim::{Canonical, Date, exact_ratio::ExactRatio};

#[path = "decision_schedule.rs"]
mod decision_schedule;
#[path = "downsizing.rs"]
mod downsizing;
#[path = "joint_payday.rs"]
mod joint_payday;
#[path = "../../../economy-switching/src/switching/tests/look_support.rs"]
mod look_support;
#[path = "lost_boats.rs"]
mod lost_boats;
#[path = "../../../economy-switching/src/switching/tests/march_support.rs"]
mod march_support;
#[path = "pause_transitions.rs"]
mod pause_transitions;
#[path = "pause_vacancies.rs"]
mod pause_vacancies;
#[path = "roomless_herds.rs"]
mod roomless_herds;
#[path = "saved_replay.rs"]
mod saved_replay;
#[path = "shared_land.rs"]
mod shared_land;
#[path = "shore_and_stone.rs"]
mod shore_and_stone;
#[path = "split_capacity.rs"]
mod split_capacity;
#[path = "step_support.rs"]
mod step_support;
#[path = "switch_schedule.rs"]
mod switch_schedule;
#[path = "upkeep_pauses.rs"]
mod upkeep_pauses;
use crate::fixtures::two_producers as fixture;
use look_support::{five_unit_farm, test_look_in_year, test_make_move};
use march_support::{YEAR, culling, decision_day, hungry_march, march, on, winter_march};
use step_support::{apply_plans, held, methods, step, step_at, without_herd_food};
