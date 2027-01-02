//! What only the tests of the crates above this one need of its private parts. It is in no production build.

pub use crate::contracts::asset_stage::draw_good;
pub use crate::contracts::{CloseoutHost, SettlementHost};

use std::collections::BTreeMap;

use ck_sim::Date;

use crate::{DataError, EconomyState, Rules, contracts::PlaceAssetStage, daily_ledger::Segment};

/// Runs the noon contract stage cleanly by value and returns remaining stage allowances.
///
/// # Errors
/// Returns an error if contract execution or stock state is invalid.
#[expect(
    clippy::type_complexity,
    reason = "Returns tuple of state, segments, and optional stage allowances."
)]
pub fn run_noon_stage_owned(
    rules: &Rules,
    state: EconomyState,
    today: Date,
    nearby: &BTreeMap<String, Vec<crate::NearbyPlace>>,
    now: u64,
) -> Result<(EconomyState, Vec<Segment>, Option<Vec<PlaceAssetStage>>), DataError> {
    crate::contracts::run_noon_stage_owned(rules, state, today, nearby, now)
}

/// Runs the noon contract stage and returns reconciling flow segments with per-place stage allowances.
///
/// # Errors
/// Returns an error if contract execution fails.
pub fn run_noon_stage_traced_with_stages(
    rules: &Rules,
    state: &mut EconomyState,
    today: Date,
    nearby: &BTreeMap<String, Vec<crate::NearbyPlace>>,
    now: u64,
) -> Result<(Vec<Segment>, Option<Vec<PlaceAssetStage>>), DataError> {
    crate::contracts::run_noon_stage_traced_with_stages(rules, state, today, nearby, now)
}

/// Receive into personal stock, then into the pop's other own stores in the owner's order, then optionally overflow.
pub fn receive_good(
    stage: &PlaceAssetStage,
    rules: &Rules,
    place: &mut crate::PlaceState,
    pop: usize,
    good: usize,
    offered: u64,
    overflow: bool,
) -> Option<crate::contracts::Receipt> {
    crate::contracts::asset_stage::receive_good(stage, rules, place, pop, good, offered, overflow)
}
