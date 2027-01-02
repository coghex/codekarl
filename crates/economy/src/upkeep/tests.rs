//! Upkeep scheduling, allocation, and forecast tests.

use super::*;
use std::path::Path;

mod daily_schedule_and_shearing;
mod daily_tool_draws;
mod forecast_transaction;
mod level_schedule_and_allocation;
mod oracle_parity;
mod support;
mod tool_use;

use crate::fixtures::generic_test_wood_tool;
use support::{idle, q};
