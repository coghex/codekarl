//! Daily-stage tests for production, processing, and structural settlement.

use super::*;

mod field_ground;
mod live_day_processing;
mod local_tools;
mod morning_dairy;
mod morning_herds;
mod prepaid_rounding;
mod production_value;
mod raw_carries;
mod raw_tool_factors;
mod recipe_reservations;
mod structural_and_repair;
mod support;
mod whole_carcasses;

use support::live_day_fixture;
