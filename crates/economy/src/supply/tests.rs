//! Supply plan, cache, opening stock, and allocation tests.

#[cfg(test)]
use super::*;
#[cfg(test)]
use ck_sim::Canonical;

#[cfg(test)]
mod allocation;
#[cfg(test)]
mod annual_planning;
#[cfg(test)]
mod cache;
#[cfg(test)]
mod crafts;
#[cfg(test)]
mod opening;
pub(crate) mod support;

#[cfg(test)]
use crate::fixtures::supply_support::{cold_plan, rules};
#[cfg(test)]
use support::{cheese_plan_fixture, class, generic_test_wood_tool, q};
