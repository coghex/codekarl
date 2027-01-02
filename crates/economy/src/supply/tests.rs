//! Supply plan, cache, opening stock, and allocation tests.

use super::*;
#[cfg(test)]
use ck_sim::Canonical;
use std::path::Path;

#[cfg(test)]
mod allocation;
#[cfg(test)]
mod annual_planning;
#[cfg(test)]
mod boats;
#[cfg(test)]
mod cache;
#[cfg(test)]
mod crafts;
#[cfg(test)]
mod opening;
pub(crate) mod support;

#[cfg(test)]
use support::{
    cheese_plan_fixture, class, cold_plan, generic_test_wood_tool, q, rules, survival_draw_fixture,
};
