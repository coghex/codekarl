//! What only the tests of the crates above this one need of its private parts. It is in no production build.

pub use crate::contracts::asset_stage::draw_good;
pub use crate::contracts::{CloseoutHost, SettlementHost};

use std::collections::BTreeMap;

use ck_sim::Date;

use crate::contracts::{
    PlaceAssetStage, WorldAssets, release_settled_estates, release_settled_estates_in_world,
};
use crate::{DataError, EconomyState, Rules, daily_ledger::Segment};
use ck_economy::contracts::{ContractBook, EstateHold};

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

/// Releases the first pop's goods to a living labourer through both entry points, which must agree.
///
/// # Panics
/// Where a release fails, or the two disagree.
#[must_use]
#[expect(
    clippy::unwrap_used,
    reason = "test fixtures: a failure to build one is a failing test"
)]
pub fn release_dead_pop(
    rules: &Rules,
    mut place: crate::PlaceState,
    hold: EstateHold,
) -> (EconomyState, ContractBook) {
    place.pops[1].kind = "labourer".into();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let mut state = ck_economy::fixtures::world(vec![place]);
    let mut book = ContractBook::default();
    book.estates.insert(hold.pop, hold);
    let mut assets = WorldAssets::new(rules, &state, &book, 0).unwrap();
    let mut stage_book = book.clone();
    release_settled_estates_in_world(&mut assets, &mut stage_book).unwrap();
    release_settled_estates(rules, &mut state, &mut book).unwrap();
    assert_eq!(assets.state, state);
    assert_eq!(stage_book, book);
    (state, book)
}
