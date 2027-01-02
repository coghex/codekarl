//! What a home or an owner gets and gives in food, entered in their food histories.

use crate::building_records::BuildingState;
use crate::core_errors::DataError;
use crate::household_state::PopState;
use crate::math::largest_remainder;
use crate::ownership_shares::resolve_owner_shares_for;
use crate::rules_data::{Rules, missing_data};
use crate::state_records::moves::CreditLot;

/// Enters goods that a pop receives in its food history, by their kcal.
///
/// # Errors
/// Refuses an unknown good and an overflow.
pub fn record_food_receipt(
    rules: &Rules,
    pop: &mut PopState,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    let kcal = rules
        .goods
        .get(good)
        .ok_or_else(|| missing_data("food.receipt".into(), "unknown good"))?
        .kcal;
    let amount = units
        .checked_mul(kcal)
        .ok_or_else(|| missing_data("food.receipt".into(), "kcal overflow"))?;
    record_food_kcal(pop, amount)
}

/// Adds food to the food history of a home.
///
/// # Errors
/// Returns an error if the history overflows.
pub fn record_food_kcal(pop: &mut PopState, amount: u64) -> Result<(), DataError> {
    if !pop.consumption.food_history.receive(amount) {
        return Err(missing_data("food.receipt".into(), "history overflow"));
    }
    Ok(())
}

/// Takes `units` from a lot and returns the kcal that they carry.
///
/// # Errors
/// Returns an error if the lot holds fewer units or has no valid credit for them.
pub fn take_food_credit(lot: &mut CreditLot, units: u64) -> Result<u64, DataError> {
    lot.take(units)
        .and_then(|part| part.kcal())
        .ok_or_else(|| missing_data("food.receipt".into(), "invalid credit allocation"))
}

/// Enters goods that a pop pays out in the history of food given away, by their kcal.
///
/// # Errors
/// Refuses an unknown good and an overflow.
pub fn record_food_payment(
    rules: &Rules,
    pop: &mut PopState,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    let kcal = rules
        .goods
        .get(good)
        .and_then(|item| item.kcal.checked_mul(units))
        .ok_or_else(|| missing_data("food.payment".into(), "unknown good or kcal overflow"))?;
    if !pop.consumption.food_out_history.receive(kcal) {
        return Err(missing_data("food.payment".into(), "history overflow"));
    }
    Ok(())
}

/// Enters food that comes into a building in the food histories of its owners, split in whole kcal, not whole goods.
///
/// # Errors
/// Refuses an unknown good and an overflow.
pub fn record_shared_food_receipt(
    rules: &Rules,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    building_index: usize,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    let item = rules
        .goods
        .get(good)
        .ok_or_else(|| missing_data("food.receipt".into(), "unknown good"))?;
    let amount = item
        .kcal
        .checked_mul(units)
        .ok_or_else(|| missing_data("food.receipt".into(), "kcal overflow"))?;
    record_shared_food_kcal(pops, buildings, building_index, amount)
}

pub(crate) fn record_shared_food_kcal(
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    building_index: usize,
    amount: u64,
) -> Result<(), DataError> {
    if amount == 0 {
        return Ok(());
    }
    let shares = resolve_owner_shares_for(pops, buildings, building_index)?;
    if !shares.iter().any(|share| *share > 0) {
        return Ok(());
    }
    let portions = largest_remainder(amount, &shares)
        .map_err(|error| missing_data("food.receipt".into(), error))?;
    let mut histories: Vec<_> = pops
        .iter()
        .map(|pop| pop.consumption.food_history.clone())
        .collect();
    for (history, kcal) in histories.iter_mut().zip(portions) {
        if !history.receive(kcal) {
            return Err(missing_data("food.receipt".into(), "history overflow"));
        }
    }
    for (pop, history) in pops.iter_mut().zip(histories) {
        pop.consumption.food_history = history;
    }
    Ok(())
}

/// Divides the kcal of `units` paid out among the homes by their parts in `owners`, and adds them to what each paid. On an error nothing is
/// added.
///
/// # Errors
/// Returns an error if an amount or a history overflows.
pub fn record_shared_food_payment(
    rules: &Rules,
    pops: &mut [PopState],
    owners: &[u64],
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    let kcal = rules.goods[good]
        .kcal
        .checked_mul(units)
        .ok_or_else(|| missing_data("food.payment".into(), "kcal overflow"))?;
    let portions = largest_remainder(kcal, owners)
        .map_err(|error| missing_data("food.payment".into(), error))?;
    let mut histories: Vec<_> = pops
        .iter()
        .map(|pop| pop.consumption.food_out_history.clone())
        .collect();
    for (history, amount) in histories.iter_mut().zip(portions) {
        if !history.receive(amount) {
            return Err(missing_data("food.payment".into(), "history overflow"));
        }
    }
    for (pop, history) in pops.iter_mut().zip(histories) {
        pop.consumption.food_out_history = history;
    }
    Ok(())
}
