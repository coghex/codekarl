//! Pooled recipe inputs and their physical stock and pantry reservations.

use super::{BuildingState, DataError, Rules, daily_production};

/// Physical whole-stock and pantry portions of pooled recipe debits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputReservation {
    /// Whole units held for opening during processing, in goods order.
    pub stock: Vec<u64>,
    /// Existing pantry milliunits assigned to recipes, in goods order.
    pub pantry_milli: Vec<u64>,
}

/// Bind already-rounded pooled input needs to the morning inventory. Pantry is
/// used first, and the rest opens whole unlocked units as in recipe settlement.
///
/// # Errors
/// Returns an error when the inventory dimensions or the requested stock are invalid.
pub fn reserve_inputs(
    rules: &Rules,
    building: &BuildingState,
    locks: &[daily_production::HoldSplit],
    debits_milli: &[u64],
) -> Result<InputReservation, DataError> {
    let fail = || {
        crate::missing_data(
            "production.reservation".into(),
            "invalid recipe inventory or debit",
        )
    };
    let physical = building
        .storehouse_accounts
        .as_ref()
        .map_or(&building.stock, |accounts| &accounts.communal);
    if physical.len() != rules.goods.len()
        || locks.len() != physical.len()
        || debits_milli.len() != physical.len()
    {
        return Err(fail());
    }
    let mut stock = Vec::with_capacity(physical.len());
    let mut pantry_milli = Vec::with_capacity(physical.len());
    for (good, (&debit, item)) in debits_milli.iter().zip(&rules.goods).enumerate() {
        let pantry = building
            .recipe_state
            .pantry_milli
            .get(&item.id)
            .copied()
            .unwrap_or(0)
            .checked_sub(
                crate::building_condition::reserved_building_pantry(building, good)
                    .ok_or_else(fail)?,
            )
            .ok_or_else(fail)?
            .min(debit);
        let units = (debit - pantry).div_ceil(1000);
        let id = u32::try_from(good).map_err(|_| fail())?;
        let make = building.monthly_make.get(&id).copied().unwrap_or(0);
        daily_production::split_hold(
            physical[good],
            make,
            locks[good].old,
            locks[good].made,
            units,
        )
        .ok_or_else(fail)?;
        pantry_milli.push(pantry);
        stock.push(units);
    }
    Ok(InputReservation {
        stock,
        pantry_milli,
    })
}

/// Open the exact whole units bound at the morning reservation and debit its
/// reserved pantry. Later receipts remain untouched. The stock and pantry
/// changes are committed only when every good is valid.
///
/// # Errors
/// Returns an error if the reservation, estate holds or requested debits disagree.
#[expect(
    clippy::too_many_lines,
    reason = "Stock, pantry, reservation and their spoilage ages must be validated before committing the debit."
)]
pub fn consume_reserved_inputs(
    rules: &Rules,
    building: &mut BuildingState,
    reserved: &InputReservation,
    splits: &[daily_production::HoldSplit],
    estate: &[daily_production::HoldSplit],
    debits_milli: &[u64],
) -> Result<Vec<u64>, DataError> {
    let fail = || {
        crate::missing_data(
            "production.reservation".into(),
            "invalid reserved recipe debit",
        )
    };
    let count = rules.goods.len();
    if reserved.stock.len() != count
        || reserved.pantry_milli.len() != count
        || splits.len() != count
        || estate.len() != count
        || debits_milli.len() != count
    {
        return Err(fail());
    }
    let physical = building
        .storehouse_accounts
        .as_ref()
        .map_or(&building.stock, |accounts| &accounts.communal);
    if physical.len() != count || building.stock.len() != count {
        return Err(fail());
    }
    let mut remaining_pantry = Vec::with_capacity(count);
    for (good, item) in rules.goods.iter().enumerate() {
        let pantry = building
            .recipe_state
            .pantry_milli
            .get(&item.id)
            .copied()
            .unwrap_or(0);
        let held_pantry = reserved.pantry_milli[good];
        let from_stock = debits_milli[good]
            .checked_sub(held_pantry)
            .ok_or_else(fail)?;
        let units = from_stock.div_ceil(1000);
        if units != reserved.stock[good]
            || units
                != splits[good]
                    .old
                    .checked_add(splits[good].made)
                    .ok_or_else(fail)?
            || held_pantry > pantry
        {
            return Err(fail());
        }
        let id = u32::try_from(good).map_err(|_| fail())?;
        let make = building.monthly_make.get(&id).copied().unwrap_or(0);
        physical[good]
            .checked_sub(make)
            .and_then(|old| old.checked_sub(estate[good].old.checked_add(splits[good].old)?))
            .ok_or_else(fail)?;
        make.checked_sub(
            estate[good]
                .made
                .checked_add(splits[good].made)
                .ok_or_else(fail)?,
        )
        .ok_or_else(fail)?;
        building.stock[good].checked_sub(units).ok_or_else(fail)?;
        let left =
            u128::from(pantry - held_pantry) + u128::from(units) * 1000 - u128::from(from_stock);
        remaining_pantry.push(u64::try_from(left).map_err(|_| fail())?);
    }
    let mut stock_age = if building.storehouse_accounts.is_some() {
        building.recipe_state.communal_spoilage.clone()
    } else {
        building.recipe_state.stock_spoilage.clone()
    };
    let mut pantry_age = building.recipe_state.pantry_spoilage.clone();
    for (good, item) in rules.goods.iter().enumerate() {
        let key = u32::try_from(good).map_err(|_| fail())?;
        let pantry = building
            .recipe_state
            .pantry_milli
            .get(&item.id)
            .copied()
            .unwrap_or(0);
        let opened = reserved.stock[good];
        let source_age = stock_age.get(key);
        let destination_age = pantry_age.get(key);
        stock_age
            .transfer(&mut pantry_age, key, physical[good], opened, pantry, 1000)
            .ok_or_else(|| {
                crate::missing_data(
                    format!("production.reservation.{}", item.id),
                    &format!("invalid age: stock={} age={source_age}, opened={opened}, pantry={pantry} age={destination_age}", physical[good]),
                )
            })?;
        let available = pantry
            .checked_add(opened.checked_mul(1000).ok_or_else(fail)?)
            .ok_or_else(fail)?;
        let consumed = available
            .checked_sub(remaining_pantry[good])
            .ok_or_else(fail)?;
        let age = pantry_age.get(key);
        let removed =
            crate::spoilage::moved_remainder(available, age, consumed).ok_or_else(|| {
                crate::missing_data(
                    format!("production.reservation.{}", item.id),
                    "invalid consumed pantry spoilage age",
                )
            })?;
        pantry_age.set(key, age.checked_sub(removed).ok_or_else(fail)?);
    }
    for (good, item) in rules.goods.iter().enumerate() {
        daily_production::debit_reserved_building(
            building,
            good,
            reserved.stock[good],
            estate[good],
            splits[good],
        )
        .ok_or_else(fail)?;
        if remaining_pantry[good] == 0 {
            building.recipe_state.pantry_milli.remove(&item.id);
        } else {
            building
                .recipe_state
                .pantry_milli
                .insert(item.id.clone(), remaining_pantry[good]);
        }
    }
    if building.storehouse_accounts.is_some() {
        building.recipe_state.communal_spoilage = stock_age;
    } else {
        building.recipe_state.stock_spoilage = stock_age;
    }
    building.recipe_state.pantry_spoilage = pantry_age;
    Ok(reserved.stock.clone())
}
