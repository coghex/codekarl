//! What only the tests of the crates above this one need of its private parts. It is in no production build.

use crate::{BuildingState, BuildingType, DataError, Date, PlaceState, Rules};
use ck_economy::contracts::PlaceEstateLocks;
pub use ck_economy_herds_upkeep::internal::testing::*;
use std::collections::BTreeMap;

pub use crate::daily_production::holds_debits_and_attendance::sample_attendance;
pub use crate::daily_recipe::plan_morning;
pub use crate::supply::{
    annual_targets as supply_annual_targets, building_plan, cached_plan,
    plan_stock as supply_plan_stock,
};
pub use crate::wage_offers::commit_wage_offers;
pub use crate::wage_payments::pay_committed_wages;
pub use crate::workers_part::TestTheirs;

/// Checks the fractions of output that a building carries over.
///
/// # Errors
/// Returns what is wrong with them.
pub fn check_production_carries(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    name: &str,
) -> Result<(), String> {
    crate::production_validation::check_production_carries(rules, definition, building, name)
}

/// The units of its own good that an ordinary building's store would take now.
///
/// # Errors
/// Returns an error for a store that does not fit the rules.
pub fn own_make_room(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
) -> Result<u64, DataError> {
    crate::live_caps::own_make_room(rules, building, good)
}

/// What a building keeps of each good for its next month when its owners are paid.
///
/// # Errors
/// Returns an error for invalid rules, records, prices or dimensions.
pub fn month_at_payday(
    rules: &Rules,
    building: &BuildingState,
    year: u16,
    prices: &[u64],
    stock: &[u64],
) -> Result<Vec<u64>, DataError> {
    crate::supply::reserve::month_at_payday(rules, building, year, prices, stock)
}

/// Plans one grouped recipe against mutable `stock` and `pantry` balances.
///
/// # Errors
/// Returns an error if the building or group balances overflow.
pub fn supply_group_plan(
    rules: &Rules,
    building: &BuildingState,
    prices: &[u64],
    stock: &mut [u64],
    pantry: &mut [ck_sim::exact_ratio::ExactRatio],
    group: &ck_economy::internal::production_tests::state_records::Group,
) -> Result<(), DataError> {
    crate::supply::group::test_plan(rules, building, prices, stock, pantry, group)
}

/// Asks `fuel::after_homes::answer` for spare home fuels and tallow for `place.buildings[index]`.
///
/// # Errors
/// Returns an error if the building, estate locks, or fuel state are invalid.
pub fn after_homes_answer(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    locks: &PlaceEstateLocks,
    year: u16,
    prices: &[u64],
) -> Result<Option<ck_economy::internal::production_tests::state_records::MorningSpare>, DataError>
{
    crate::fuel::after_homes::answer(rules, place, index, locks, year, prices)
}

/// The part of a good made to order that is begun and not whole yet.
///
/// # Errors
/// Returns an error for an invalid saved fraction.
pub fn begun(
    work: &ck_economy::ToOrder,
    good: u32,
    recipient: Option<u32>,
) -> Result<ck_sim::exact_ratio::ExactRatio, DataError> {
    crate::to_order::begun(work, good, recipient)
}

/// Returns the workers'-part remaining wage balances of a building, if any home holds a claim there.
///
/// # Errors
/// Returns an error if the building ownership state is invalid.
pub fn workers_part_crew_balances(
    place: &PlaceState,
    index: usize,
    date: Date,
) -> Result<Option<Vec<u64>>, DataError> {
    Ok(crate::workers_part::Crew::of(place, index, date)?.map(|crew| crew.balances))
}

/// Forwards `crate::daily_recipe::MorningPlan::consume_shared` for tests.
///
/// # Errors
/// Returns an error if recipe debits or splits overflow.
pub fn morning_plan_consume_shared(
    plan: &crate::daily_recipe::MorningPlan,
    rules: &Rules,
    definition: &BuildingType,
    building: &mut BuildingState,
    splits: &[HoldSplit],
    estate: &[HoldSplit],
) -> Result<(Vec<u64>, TestTheirs), DataError> {
    let (opened, theirs) = plan.consume_shared(rules, definition, building, splits, estate)?;
    Ok((opened, TestTheirs(theirs)))
}

/// Forwards `crate::workers_part::growth` for tests.
///
/// # Errors
/// Returns an error if growth calculation overflows.
pub fn workers_part_growth(
    rules: &Rules,
    definition: &BuildingType,
    made_milli: &[u64],
    theirs: &TestTheirs,
) -> Result<BTreeMap<u32, u64>, DataError> {
    crate::workers_part::growth(rules, definition, made_milli, &theirs.0)
}

/// Returns the remaining tallow allowance left on a morning plan, if any.
#[must_use]
pub fn morning_plan_spare_tallow_left(plan: &crate::daily_recipe::MorningPlan) -> Option<u64> {
    plan.spare_tallow.map(|allowance| allowance.left)
}

/// Copies the remaining `spare_fuel` and `spare_tallow` allowances from a morning plan onto `building`.
pub fn carry_spares_from_morning_plan(
    building: &mut BuildingState,
    plan: &crate::daily_recipe::MorningPlan,
) {
    building
        .recipe_state
        .spare_fuel
        .clone_from(&plan.spare_fuel);
    building.recipe_state.spare_tallow = plan.spare_tallow;
}

/// Computes remaining salting room in pounds as an exact ratio, if salted meat is in `rules`.
///
/// # Errors
/// Returns an error if the stored holds do not fit the rules.
pub fn salting_room(
    rules: &Rules,
    place: &PlaceState,
    orders: u128,
    locks: &PlaceEstateLocks,
    on_plates: u128,
) -> Result<Option<ck_sim::exact_ratio::ExactRatio>, DataError> {
    crate::salting::room(rules, place, orders, locks, on_plates)
}
