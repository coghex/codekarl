//! Decision, plan application and replay test modules.

use crate::switching::*;
use crate::tests::{farm_with, good_at, level, level_rules, shipped_production_fixture};
use crate::{EconomyState, HerdYield, derive_level_sums};

#[path = "candidate_errors.rs"]
mod candidate_errors;
#[path = "decision_schedule.rs"]
mod decision_schedule;
#[path = "downsizing.rs"]
mod downsizing;
#[path = "march_support.rs"]
mod march_support;
#[path = "roomless_herds.rs"]
mod roomless_herds;
#[path = "saved_downsize_cases.rs"]
mod saved_downsize_cases;
#[path = "switch_schedule.rs"]
mod switch_schedule;
use march_support::{YEAR, culling, decision_day, march, on, winter_march};

fn good_named(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|good| good.id == id).unwrap()
}
