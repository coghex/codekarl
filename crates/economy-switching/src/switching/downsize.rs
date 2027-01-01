//! Downsizing an unprofitable building (CK-541 §3).
//!
//! A building that earns less than nothing as it stands, and would still earn less than nothing after any
//! change its own look considers, plans to lose five units. This module values a building's levels over one
//! normal year (§3.0), applies the decision (§3.4) and ranks what goes first (§3.5). It changes no state.

use super::{
    BuildingState, BuildingType, CrewFactors, DataError, Fraction, LevelRecord, PlaceState, Rules,
    Span, Wanted, WantedBase, as_rational, method_units, missing_data, paid_share, paid_units,
};
use ck_sim::exact_ratio::ExactRatio as R;
use num_bigint::BigInt;
use std::collections::BTreeMap;

#[cfg(test)]
#[cfg(planner_tests)]
mod tests;

mod standing_and_decision;
mod valuation;

pub(super) use standing_and_decision::Earnings;
pub(super) use standing_and_decision::Frame;
pub(super) use standing_and_decision::RecordFigure;
pub(super) use standing_and_decision::Standing;
#[cfg(test)]
pub(super) use standing_and_decision::plans_downsize;
#[cfg(test)]
pub(super) use standing_and_decision::removal_order;
pub(super) use standing_and_decision::structural_upkeep;
pub(super) use standing_and_decision::workshop_plan;

#[cfg(test)]
use valuation::class_price;
pub(super) use valuation::earnings;
pub(super) use valuation::round_half_away;
