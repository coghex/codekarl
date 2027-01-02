//! Stock receipts.

use std::borrow::Cow;

use super::{
    BuildingState, DataError, LiveCaps, PopState, ReceiptCaps, Rules, StorehouseAccounts,
    building_good_cap_with_caps, missing_data, room_by_cap_and_volume,
    storehouse_good_cap_with_caps, storehouse_group, storehouse_group_levels,
};

/// How much of `offered` a pop's store (its stock `stock`, for `people` people) takes: the good's per-person limit and the store's
/// volume, as every receipt checks them.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn pop_store_limits(
    rules: &Rules,
    people: u64,
    good_index: usize,
) -> Result<(u64, u128), DataError> {
    let good = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("pop.stock".to_owned(), "good index is outside rules"))?;
    let good_cap = u64::try_from(u128::from(good.pop_limit_milli) * u128::from(people) / 1000)
        .map_err(|_| missing_data("pop.cap".to_owned(), "good cap exceeds u64"))?;
    let capacity = u128::from(people)
        .checked_mul(720_000)
        .ok_or_else(|| missing_data("pop.capacity".to_owned(), "volume capacity overflow"))?;
    Ok((good_cap, capacity))
}

/// What the room of a home's store depends on beside its stock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HomeSize {
    pub(super) people: u64,
    /// The volume of the feed that lies open in its store (CK-887).
    pub open_ml: u128,
}

impl HomeSize {
    /// The size of a home as it stands.
    ///
    /// # Errors
    /// Returns an error if a total overflows.
    pub fn of(rules: &Rules, pop: &PopState) -> Result<Self, DataError> {
        let people = pop.workers.checked_add(pop.dependents);
        Ok(Self {
            people: people
                .ok_or_else(|| missing_data("pop.size".to_owned(), "population size overflow"))?,
            open_ml: pop.consumption.open_feed.volume_ml(rules)?,
        })
    }

    /// The room that the home's store has for anything but `stock`, which lies in it with the opened feed.
    ///
    /// # Errors
    /// Returns an error when an amount is too large to count.
    #[inline]
    pub fn free_ml(self, rules: &Rules, stock: &[u64]) -> Result<u128, DataError> {
        let (_, capacity) = pop_store_limits(rules, self.people, 0)?;
        Ok(capacity.saturating_sub(self.used_ml(rules, stock)?))
    }

    /// The room that `stock` takes in the home's store together with the opened feed.
    ///
    /// # Errors
    /// Returns an error when an amount is too large to count.
    #[inline]
    pub fn used_ml(self, rules: &Rules, stock: &[u64]) -> Result<u128, DataError> {
        Ok(super::volume_used(rules, stock, None)? + self.open_ml)
    }
}

/// A home with no feed open. Only cases that have none may leave it out.
#[cfg(any(test, feature = "test-fixtures"))]
impl From<u64> for HomeSize {
    fn from(people: u64) -> Self {
        Self { people, open_ml: 0 }
    }
}

/// How many of the offered units the store of a home has room for.
///
/// # Errors
/// Returns an error for stock that does not match the goods.
pub fn pop_store_accepts(
    rules: &Rules,
    home: impl Into<HomeSize>,
    stock: &[u64],
    good_index: usize,
    offered: u64,
) -> Result<u64, DataError> {
    let HomeSize { people, open_ml } = home.into();
    let (good_cap, capacity) = pop_store_limits(rules, people, good_index)?;
    let capacity = capacity.saturating_sub(open_ml);
    room_by_cap_and_volume(rules, stock, good_index, good_cap, capacity, None, offered)
}

/// Validate and read a pop's physical store occupancy.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn pop_occupied_stock<'a>(
    rules: &Rules,
    pop: &'a PopState,
) -> Result<Cow<'a, [u64]>, DataError> {
    if pop.stock.len() != rules.goods.len() {
        return Err(missing_data(
            "pop.stock".into(),
            "stock dimensions do not match goods",
        ));
    }
    Ok(Cow::Borrowed(&pop.stock))
}

/// Puts offered units in the store of a home, as far as there is room, and returns how many.
///
/// # Errors
/// Returns an error for stock that does not match the goods.
pub fn receive_pop(
    rules: &Rules,
    pop: &mut PopState,
    good_index: usize,
    offered: u64,
) -> Result<u64, DataError> {
    if pop.stock.len() != rules.goods.len() {
        return Err(missing_data(
            "pop.stock".to_owned(),
            "stock dimensions do not match goods",
        ));
    }
    let home = HomeSize::of(rules, pop)?;
    let occupied = pop_occupied_stock(rules, pop)?;
    let accepted = pop_store_accepts(rules, home, &occupied, good_index, offered)?;
    pop.stock[good_index] = pop.stock[good_index]
        .checked_add(accepted)
        .ok_or_else(|| missing_data("pop.stock".to_owned(), "stock addition overflow"))?;
    Ok(offered - accepted)
}

/// Put a good into the store of a building and give what found no room.
///
/// # Errors
/// Returns an error when the good or the store does not fit the rules, or a number overflows.
pub fn receive_building(
    rules: &Rules,
    building: &mut BuildingState,
    good_index: usize,
    offered: u64,
) -> Result<u64, DataError> {
    receive_building_with_caps(rules, building, good_index, offered, &LiveCaps)
}

/// Puts goods into a building's store, by the caps given, and returns what did not fit.
///
/// # Errors
/// Returns an error for stock that does not fit the rules.
pub fn receive_building_with_caps(
    rules: &Rules,
    building: &mut BuildingState,
    good_index: usize,
    offered: u64,
    caps: &impl ReceiptCaps,
) -> Result<u64, DataError> {
    if building.storehouse_accounts.is_some() {
        return receive_storehouse_with_caps(rules, building, None, good_index, offered, caps);
    }
    let accepted =
        ordinary_building_accepts(rules, building, &building.stock, good_index, offered, caps)?;
    building.stock[good_index] = building.stock[good_index]
        .checked_add(accepted)
        .ok_or_else(|| missing_data("building.stock".to_owned(), "stock addition overflow"))?;
    Ok(offered - accepted)
}

/// How many of the `offered` units a building that is not a storehouse would take now.
///
/// # Errors
/// Returns an error for a building or stock that does not fit the rules.
pub fn building_room(
    rules: &Rules,
    building: &BuildingState,
    good_index: usize,
    offered: u64,
    caps: &impl ReceiptCaps,
) -> Result<u64, DataError> {
    ordinary_building_accepts(rules, building, &building.stock, good_index, offered, caps)
}

fn ordinary_building_accepts(
    rules: &Rules,
    building: &BuildingState,
    stock: &[u64],
    good_index: usize,
    offered: u64,
    caps: &impl ReceiptCaps,
) -> Result<u64, DataError> {
    if stock.len() != rules.goods.len() {
        return Err(missing_data(
            "building.stock".to_owned(),
            "stock dimensions do not match goods",
        ));
    }
    let capacity = caps.capacity(rules, building, good_index)?;
    let cap = building_good_cap_with_caps(rules, building, good_index, caps)?;
    let stock = stock_with_held_room(building, stock, None)?;
    room_by_cap_and_volume(rules, &stock, good_index, cap, capacity, None, offered)
}

/// The stock with the units whose room is held for the day's own work (CK-657), but not those of the good that is `arriving`
/// from that work: its room was held for it.
fn stock_with_held_room<'a>(
    building: &BuildingState,
    stock: &'a [u64],
    arriving: Option<usize>,
) -> Result<Cow<'a, [u64]>, DataError> {
    let mut occupied = Cow::Borrowed(stock);
    for (&good, &units) in &building.recipe_state.held_room {
        let index = usize::try_from(good)
            .ok()
            .filter(|&index| index < stock.len())
            .ok_or_else(|| missing_data("building.stock".into(), "held good is outside rules"))?;
        if Some(index) != arriving {
            let total = &mut occupied.to_mut()[index];
            *total = total
                .checked_add(units)
                .ok_or_else(|| missing_data("building.stock".into(), "held room overflow"))?;
        }
    }
    Ok(occupied)
}

/// The units of a good that an ordinary building's store would take now from outside, as `receive_building` takes them.
///
/// # Errors
/// Returns an error for a store that does not fit the rules.
pub fn receipt_room(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
) -> Result<u64, DataError> {
    ordinary_building_accepts(rules, building, &building.stock, good, u64::MAX, &LiveCaps)
}

/// The units of its own `good` that an ordinary building's store would take now.
pub(super) fn own_make_room(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
) -> Result<u64, DataError> {
    ordinary_make_accepts(rules, building, &building.stock, good, u64::MAX, &LiveCaps)
}

/// How many of `offered` units of its own make an ordinary building would keep if it held `stock`.
pub(crate) fn own_make_accepts(
    rules: &Rules,
    building: &BuildingState,
    stock: &[u64],
    good: usize,
    offered: u64,
) -> Result<u64, DataError> {
    ordinary_make_accepts(rules, building, stock, good, offered, &LiveCaps)
}

/// The units that a storehouse would take now for a pop's account, or for its common stock.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn storehouse_room(
    rules: &Rules,
    building: &BuildingState,
    account_pop: Option<usize>,
    good: usize,
) -> Result<u64, DataError> {
    let Some(limits) = storehouse_limits(rules, building, account_pop, good, &LiveCaps)? else {
        return Ok(0);
    };
    room_by_cap_and_volume(
        rules,
        &building.stock,
        good,
        limits.cap,
        limits.capacity,
        limits.group,
        u64::MAX,
    )
}

/// The units of its own `good` that a building of any kind would keep now.
pub(crate) fn own_store_room(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
) -> Result<u64, DataError> {
    if building.storehouse_accounts.is_some() {
        storehouse_room(rules, building, None, good)
    } else {
        own_make_room(rules, building, good)
    }
}

/// As [`own_store_room`], once the units in `opened`, by good, have left the store.
pub(super) fn own_store_room_without(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
    opened: &[u64],
) -> Result<u64, DataError> {
    let mut left = ProjectedStock {
        stock: building.stock.clone(),
        communal: building
            .storehouse_accounts
            .as_ref()
            .map(|accounts| accounts.communal.clone()),
    };
    left.take_out(opened)?;
    left.own_make_accepts(rules, building, good, u64::MAX, &LiveCaps)
}

/// Put a good into a storehouse, on the account of a pop or on the common one, and give what found no room.
///
/// # Errors
/// Returns an error when the accounts are missing or do not fit the rules, or a number overflows.
pub fn receive_storehouse(
    rules: &Rules,
    building: &mut BuildingState,
    account_pop: Option<usize>,
    good_index: usize,
    offered: u64,
) -> Result<u64, DataError> {
    receive_storehouse_with_caps(rules, building, account_pop, good_index, offered, &LiveCaps)
}

/// Puts goods into a storehouse, by the caps given, and returns what did not fit.
///
/// # Errors
/// Returns an error for stock that does not fit the rules.
pub fn receive_storehouse_with_caps(
    rules: &Rules,
    building: &mut BuildingState,
    account_pop: Option<usize>,
    good_index: usize,
    offered: u64,
    caps: &impl ReceiptCaps,
) -> Result<u64, DataError> {
    let Some(limits) = storehouse_limits(rules, building, account_pop, good_index, caps)? else {
        return Ok(offered);
    };
    let accounts = building.storehouse_accounts.as_mut().ok_or_else(|| {
        missing_data(
            "storehouse.accounts".to_owned(),
            "storehouse account table is missing",
        )
    })?;
    if accounts.communal.len() != rules.goods.len()
        || accounts
            .pops
            .iter()
            .any(|account| account.len() != rules.goods.len())
        || building.stock.len() != rules.goods.len()
    {
        return Err(missing_data(
            "storehouse.accounts".to_owned(),
            "account dimensions do not match goods",
        ));
    }
    let physical = storehouse_physical_stock_checked(rules, accounts)?;
    if physical != building.stock {
        return Err(missing_data(
            "storehouse.stock".to_owned(),
            "physical stock differs from account totals",
        ));
    }
    let accepted = room_by_cap_and_volume(
        rules,
        &building.stock,
        good_index,
        limits.cap,
        limits.capacity,
        limits.group,
        offered,
    )?;
    if accepted == 0 {
        return Ok(offered);
    }
    match account_pop {
        Some(pop) => {
            let account = accounts.pops.get_mut(pop).ok_or_else(|| {
                missing_data(
                    "storehouse.accounts".to_owned(),
                    "source pop account is missing",
                )
            })?;
            account[good_index] = account[good_index].checked_add(accepted).ok_or_else(|| {
                missing_data("storehouse.accounts".to_owned(), "pop account overflow")
            })?;
        }
        None => {
            accounts.communal[good_index] = accounts.communal[good_index]
                .checked_add(accepted)
                .ok_or_else(|| {
                    missing_data(
                        "storehouse.accounts".to_owned(),
                        "communal account overflow",
                    )
                })?;
        }
    }
    building.stock[good_index] = building.stock[good_index]
        .checked_add(accepted)
        .ok_or_else(|| missing_data("storehouse.stock".to_owned(), "physical stock overflow"))?;
    Ok(offered - accepted)
}

struct StorehouseLimits {
    group: Option<usize>,
    capacity: u128,
    cap: u64,
}

fn storehouse_limits(
    rules: &Rules,
    building: &BuildingState,
    account_pop: Option<usize>,
    good_index: usize,
    caps: &impl ReceiptCaps,
) -> Result<Option<StorehouseLimits>, DataError> {
    let group = rules
        .goods
        .get(good_index)
        .and_then(|good| storehouse_group(&good.id));
    let capacity = if let Some(group) = group {
        let levels = u128::from(storehouse_group_levels(building, group)?);
        levels.checked_mul(36_000_000).ok_or_else(|| {
            missing_data("storehouse.capacity".to_owned(), "volume capacity overflow")
        })?
    } else if account_pop.is_none() && caps.target(rules, building, good_index)? > 0 {
        u128::MAX
    } else {
        return Ok(None);
    };
    let cap = storehouse_good_cap_with_caps(rules, building, good_index, caps)?;
    Ok(Some(StorehouseLimits {
        group,
        capacity,
        cap,
    }))
}

fn ordinary_make_accepts(
    rules: &Rules,
    building: &BuildingState,
    stock: &[u64],
    good: usize,
    offered: u64,
    caps: &impl ReceiptCaps,
) -> Result<u64, DataError> {
    let capacity = caps.capacity(rules, building, good)?;
    let cap = caps.own_make(rules, building, good)?;
    let stock = stock_with_held_room(building, stock, Some(good))?;
    room_by_cap_and_volume(rules, &stock, good, cap, capacity, None, offered)
}

/// Puts what a building made into its own store, by the caps given, and returns what did not fit.
///
/// # Errors
/// Returns an error for stock that does not fit the rules.
pub fn receive_own_make_with_caps(
    rules: &Rules,
    building: &mut BuildingState,
    good: usize,
    offered: u64,
    caps: &impl ReceiptCaps,
) -> Result<u64, DataError> {
    let fail = || missing_data("production.make".into(), "invalid building make");
    let id = u32::try_from(good).map_err(|_| fail())?;
    let existing = building.monthly_make.get(&id).copied().unwrap_or(0);
    let physical = building
        .storehouse_accounts
        .as_ref()
        .map_or_else(
            || building.stock.get(good),
            |accounts| accounts.communal.get(good),
        )
        .copied()
        .ok_or_else(fail)?;
    if existing > physical {
        return Err(fail());
    }
    let overflow = if building.storehouse_accounts.is_some() {
        receive_storehouse_with_caps(rules, building, None, good, offered, caps)?
    } else {
        let accepted =
            ordinary_make_accepts(rules, building, &building.stock, good, offered, caps)?;
        building.stock[good] = building.stock[good]
            .checked_add(accepted)
            .ok_or_else(fail)?;
        // The goods are here, so the room held for them is used.
        building.recipe_state.held_room.remove(&id);
        offered.checked_sub(accepted).ok_or_else(fail)?
    };
    let accepted = offered.checked_sub(overflow).ok_or_else(fail)?;
    let made = existing.checked_add(accepted).ok_or_else(fail)?;
    if made > 0 {
        building.monthly_make.insert(id, made);
    }
    Ok(overflow)
}

/// Today's projected physical holdings. Personal accounts stay borrowed from
/// the original building; only communal stock receives the day's receipts.
pub struct ProjectedStock {
    /// What lies in the building, by good.
    pub stock: Vec<u64>,
    /// What lies on a storehouse's common account, by good. None for another building.
    pub communal: Option<Vec<u64>>,
}

impl ProjectedStock {
    /// Takes units out of the physical stock, by good. The tables of whose they are stay as they were: only the room is asked for.
    ///
    /// # Errors
    /// Returns an error when more is taken out than is there.
    pub fn take_out(&mut self, units: &[u64]) -> Result<(), DataError> {
        for (held, units) in self.stock.iter_mut().zip(units) {
            *held = held.checked_sub(*units).ok_or_else(|| {
                missing_data("building.stock".into(), "more is opened than is there")
            })?;
        }
        Ok(())
    }

    /// How much of an offer a building has room for.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn building_accepts(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
        offered: u64,
        caps: &impl ReceiptCaps,
    ) -> Result<u64, DataError> {
        if self.communal.is_some() {
            return self.storehouse_accepts(rules, building, None, good, offered, caps);
        }
        ordinary_building_accepts(rules, building, &self.stock, good, offered, caps)
    }

    /// How much of an offer a storehouse has room for.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn storehouse_accepts(
        &self,
        rules: &Rules,
        building: &BuildingState,
        account_pop: Option<usize>,
        good: usize,
        offered: u64,
        caps: &impl ReceiptCaps,
    ) -> Result<u64, DataError> {
        let Some(limits) = storehouse_limits(rules, building, account_pop, good, caps)? else {
            return Ok(0);
        };
        let accounts = building.storehouse_accounts.as_ref().ok_or_else(|| {
            missing_data(
                "storehouse.accounts".to_owned(),
                "storehouse account table is missing",
            )
        })?;
        // Projection has already checked every account and reconstructed the
        // physical total. A cap-bounded accepted amount cannot overflow any
        // constituent account or the physical total.
        let accepted = room_by_cap_and_volume(
            rules,
            &self.stock,
            good,
            limits.cap,
            limits.capacity,
            limits.group,
            offered,
        )?;
        if accepted > 0
            && let Some(pop) = account_pop
        {
            accounts.pops.get(pop).ok_or_else(|| {
                missing_data(
                    "storehouse.accounts".to_owned(),
                    "source pop account is missing",
                )
            })?;
        }
        Ok(accepted)
    }

    /// How much of its own make a building has room for.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn own_make_accepts(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
        offered: u64,
        caps: &impl ReceiptCaps,
    ) -> Result<u64, DataError> {
        let fail = || missing_data("production.make".into(), "invalid building make");
        u32::try_from(good).map_err(|_| fail())?;
        // The historical projection clears monthly make before a receipt.
        self.communal
            .as_deref()
            .unwrap_or(&self.stock)
            .get(good)
            .ok_or_else(fail)?;
        if self.communal.is_some() {
            return self.storehouse_accepts(rules, building, None, good, offered, caps);
        }
        ordinary_make_accepts(rules, building, &self.stock, good, offered, caps)
    }
}

/// What lies in a storehouse over all its accounts.
///
/// # Errors
/// Returns an error when an account does not fit the goods or a sum overflows.
pub fn storehouse_physical_stock_checked(
    rules: &Rules,
    accounts: &StorehouseAccounts,
) -> Result<Vec<u64>, DataError> {
    storehouse_stock_with_communal(rules, accounts, &accounts.communal)
}

/// What lies in a storehouse over all its accounts, with this stock in place of the common one.
///
/// # Errors
/// Returns an error when an account does not fit the goods or a sum overflows.
pub fn storehouse_stock_with_communal(
    rules: &Rules,
    accounts: &StorehouseAccounts,
    communal: &[u64],
) -> Result<Vec<u64>, DataError> {
    let mut stock = vec![0_u64; rules.goods.len()];
    for account in accounts
        .pops
        .iter()
        .map(Vec::as_slice)
        .chain(std::iter::once(communal))
    {
        if account.len() != rules.goods.len() {
            return Err(missing_data(
                "storehouse.accounts".to_owned(),
                "account dimensions do not match goods",
            ));
        }
        for (good, amount) in account.iter().enumerate() {
            stock[good] = stock[good].checked_add(*amount).ok_or_else(|| {
                missing_data("storehouse.stock".to_owned(), "physical stock overflow")
            })?;
        }
    }
    Ok(stock)
}
