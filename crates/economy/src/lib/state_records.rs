//! Small records and exact rules that saved state, contracts and stock share.

#[path = "state_records/culture.rs"]
pub(crate) mod culture;
#[path = "state_records/evening.rs"]
pub(crate) mod evening;
#[path = "state_records/spoilage.rs"]
pub(crate) mod spoilage;
#[path = "state_records/status.rs"]
pub(crate) mod status;
#[path = "state_records/upkeep.rs"]
pub(crate) mod upkeep;

#[path = "state_records/births.rs"]
pub(crate) mod births;
#[path = "state_records/body.rs"]
pub(crate) mod body;
#[path = "state_records/condition.rs"]
pub(crate) mod condition;
#[path = "state_records/deaths.rs"]
pub(crate) mod deaths;
#[path = "state_records/disease.rs"]
pub(crate) mod disease;
#[path = "state_records/food.rs"]
pub(crate) mod food;
#[path = "state_records/fuel.rs"]
pub(crate) mod fuel;
#[path = "state_records/herds.rs"]
pub(crate) mod herds;
#[path = "state_records/land.rs"]
pub(crate) mod land;
#[path = "state_records/ledgers.rs"]
pub(crate) mod ledgers;
#[path = "state_records/moves.rs"]
pub(crate) mod moves;
#[path = "state_records/supply.rs"]
pub(crate) mod supply;
#[path = "state_records/supply_groups.rs"]
pub(crate) mod supply_groups;
#[path = "state_records/work.rs"]
pub(crate) mod work;
use crate::building_records::BuildingState;
use crate::core_errors::DataError;
use crate::rules_data::missing_data;

/// The old-stock and month-make portions fixed when an estate locks one good.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HoldSplit {
    /// Locked units that were old stock at the time of the hold.
    pub old: u64,
    /// Locked units that were this month's make at the time of the hold.
    pub made: u64,
}

/// Allocate a new hold from unlocked old stock first, then unlocked make.
#[must_use]
pub fn split_hold(
    stock: u64,
    made: u64,
    locked_old: u64,
    locked_make: u64,
    amount: u64,
) -> Option<HoldSplit> {
    let free_old = stock.checked_sub(made)?.checked_sub(locked_old)?;
    let free_make = made.checked_sub(locked_make)?;
    let old = amount.min(free_old);
    let made = amount.checked_sub(old)?;
    (made <= free_make).then_some(HoldSplit { old, made })
}

/// Debit a named hold's own old units first, returning its remaining split and make taken.
#[must_use]
pub fn debit_hold(hold: HoldSplit, amount: u64) -> Option<(HoldSplit, u64)> {
    let old = amount.min(hold.old);
    let made = amount.checked_sub(old)?;
    Some((
        HoldSplit {
            old: hold.old - old,
            made: hold.made.checked_sub(made)?,
        },
        made,
    ))
}

/// Take goods from the account of a pop at a storehouse, or from the common one.
///
/// # Errors
/// Returns an error when the building has no such account or the account holds less.
pub fn debit_storehouse(
    building: &mut BuildingState,
    pop_index: Option<usize>,
    good_index: usize,
    amount: u64,
) -> Result<(), DataError> {
    let accounts = building.storehouse_accounts.as_mut().ok_or_else(|| {
        missing_data("storehouse.accounts".to_owned(), "account table is missing")
    })?;
    let account = if let Some(pop_index) = pop_index {
        accounts
            .pops
            .get_mut(pop_index)
            .and_then(|values| values.get_mut(good_index))
    } else {
        accounts.communal.get_mut(good_index)
    }
    .ok_or_else(|| {
        missing_data(
            "storehouse.accounts".to_owned(),
            "account dimensions do not match goods",
        )
    })?;
    *account = account.checked_sub(amount).ok_or_else(|| {
        missing_data(
            "storehouse.accounts".to_owned(),
            "draw exceeds account balance",
        )
    })?;
    if pop_index.is_none() {
        let good = u32::try_from(good_index)
            .map_err(|_| missing_data("storehouse.accounts".to_owned(), "good index overflow"))?;
        building.workers_part.clip(good, *account);
    }
    let stock = building.stock.get_mut(good_index).ok_or_else(|| {
        missing_data(
            "storehouse.stock".to_owned(),
            "stock dimensions do not match goods",
        )
    })?;
    *stock = stock.checked_sub(amount).ok_or_else(|| {
        missing_data(
            "storehouse.stock".to_owned(),
            "account total exceeds physical stock",
        )
    })?;
    Ok(())
}
