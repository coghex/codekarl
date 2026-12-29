//! Supply plan, cache, opening stock, and allocation tests.

use super::*;
use ck_sim::Canonical;
use std::path::Path;

mod allocation;
mod annual_planning;
mod boats;
mod cache;
mod crafts;
mod opening;
mod support;

use support::{
    cheese_plan_fixture, class, cold_plan, generic_test_wood_tool, q, rules, survival_draw_fixture,
};
