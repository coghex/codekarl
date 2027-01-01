//! CK-433 (trade part D): choosing a trade.
//!
//! The cases are the spec's coverage for D (section 12): one trip that pays, one refused, two that compete, the order of candidates not
//! mattering, equal destinations told apart by the rule, every reachable destination evaluated (no screen), the supplies' fixed point,
//! the clocks of looking and the forecast between two traders. They run on the swap tests' fixture places with a table of ways in place of
//! the network, so each way is exactly the hours the case gives it. Nothing sleeps and nothing reads a counter added for it.

use std::collections::BTreeMap;

use super::choose::{carrier_bound, fit_shares, look_search::trips_in_a_year, share_weight};
use super::expedition::{Delays, MOST_UNITS, ratio};
use super::expedition_tests::{self, at, date_of, hours};
use super::fixtures::{
    CLERGY, PEASANT, THIRD, account, cattle_farm, good, herd_rules, leave_nobody, place, set_price,
    settle_the_rest, spare, stock, storehouse, want,
};
use ck_sim::{Canonical, Reader};

use super::fixtures::{clipped_way, dest_place, home_place, rules_with, world};
use super::*;

/// Runs one hour's looks at the hour of `date`.
use super::fixtures::seed_planning_cells;

mod choice;
mod clocks;
mod loads;
mod routes;
mod support;
mod table;
mod tides;
mod timing;
mod vehicle_parts;
mod vehicle_pool;

use support::{all_looked, look, paced, peasant, plan_of, rules, the_job, water, way_hours};
use table::{Table, at_paces, fixed, step};
