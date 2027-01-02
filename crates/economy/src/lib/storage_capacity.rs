//! Storage capacity.

use super::{
    BuildingState, DataError, Good, Rules, StorehouseAccounts, is_farm_like, largest_remainder,
    level_job_pools, missing_data,
};

/// Split a receipt by weight, repeatedly redistributing shares that do not fit.
///
/// # Errors
/// Refuses weights and capacities of different lengths and an overflow.
pub fn split_with_caps(
    total: u64,
    weights: &[u64],
    caps: &[u64],
) -> Result<Vec<u64>, &'static str> {
    if weights.len() != caps.len() {
        return Err("weight and capacity dimensions differ");
    }
    let mut result = vec![0_u64; weights.len()];
    let mut remaining = total;
    while remaining > 0 {
        let active: Vec<u64> = weights
            .iter()
            .zip(caps)
            .zip(&result)
            .map(|((&weight, &cap), &used)| if used < cap { weight } else { 0 })
            .collect();
        if active.iter().all(|weight| *weight == 0) {
            break;
        }
        let shares = largest_remainder(remaining, &active)?;
        let mut accepted = 0_u64;
        for (index, share) in shares.into_iter().enumerate() {
            let take = share.min(caps[index] - result[index]);
            result[index] += take;
            accepted += take;
        }
        if accepted == 0 {
            break;
        }
        remaining -= accepted;
    }
    Ok(result)
}

/// The accounts of an empty storehouse, one for each pop and the common one.
#[must_use]
pub fn empty_storehouse_accounts(rules: &Rules, pop_count: usize) -> StorehouseAccounts {
    let empty = vec![0; rules.goods.len()];
    StorehouseAccounts {
        pops: vec![empty.clone(); pop_count],
        communal: empty,
    }
}

/// What lies in a storehouse over all its accounts, for accounts that are known to fit the goods.
#[must_use]
pub fn storehouse_physical_stock(rules: &Rules, accounts: &StorehouseAccounts) -> Vec<u64> {
    (0..rules.goods.len())
        .map(|good| {
            accounts
                .pops
                .iter()
                .map(|account| account[good])
                .sum::<u64>()
                + accounts.communal[good]
        })
        .collect()
}

/// Which kind of storehouse keeps a good: 0 for grain, 1 for fresh food and 2 for drink. Other goods have none.
#[must_use]
pub fn storehouse_group(good_id: &str) -> Option<usize> {
    match good_id {
        "oats" | "barley" | "peas_beans" => Some(0),
        "cow_milk" | "beef" | "pork" | "mutton" | "white_fish" | "oily_fish" | "salmon"
        | "eels" | "freshwater_fish" | "shellfish" | "seaweed" | "bird_game" | "seabird_eggs"
        | "apples" | "vegetables" => Some(1),
        "ale" | "mead" | "wine" => Some(2),
        _ => None,
    }
}

/// The room that a stock takes, of one group of goods or of all.
///
/// # Errors
/// Returns an error if the stock does not fit the rules, or a total overflows.
pub fn volume_used(rules: &Rules, stock: &[u64], group: Option<usize>) -> Result<u128, DataError> {
    rules
        .goods
        .iter()
        .zip(stock)
        .try_fold(0_u128, |total, (good, units)| {
            if good.stacked_outside
                || group.is_some_and(|wanted| storehouse_group(&good.id) != Some(wanted))
            {
                return Ok(total);
            }
            total
                .checked_add(u128::from(*units) * u128::from(good.volume_ml))
                .ok_or_else(|| missing_data("storage.volume".to_owned(), "stored volume overflow"))
        })
}

/// The places of the levels that stand.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn standing_places(rules: &Rules, building: &BuildingState) -> Result<u128, DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|definition| definition.id == building.kind)
        .ok_or_else(|| missing_data("storage.building".into(), "building definition missing"))?;
    // The store is as large as the levels were built, whatever their boats bring in (CK-740).
    let apart = crate::ledger_ops::places_apart(definition, building);
    level_job_pools(definition, &building.method_levels)?
        .iter()
        .try_fold(apart, |sum, pool| sum.checked_add(u128::from(pool.places)))
        .ok_or_else(|| missing_data("storage.capacity".into(), "standing places overflow"))
}

/// Volume capacity of a farm, workshop, religious house or demesne store, in millilitres, from all standing levels.
///
/// # Errors
/// Returns an error for an invalid building definition or overflowing capacity.
pub fn store_capacity_ml(rules: &Rules, building: &BuildingState) -> Result<u128, DataError> {
    if matches!(building.kind.as_str(), "barn" | "granary") {
        return Ok(u128::from(building.levels) * 50_000_000);
    }
    let per_place = match building.kind.as_str() {
        kind if is_farm_like(kind) || kind == "lumber_camp" => 100_000,
        "monastery" | "nunnery" | "demesne" => 1_170_000,
        _ => return Ok(0),
    };
    standing_places(rules, building)?
        .checked_mul(per_place)
        .zip(Some(crate::ledger_ops::made_room::made_room_ml(
            rules, building,
        )?))
        .and_then(|(places, made)| places.checked_add(made))
        .ok_or_else(|| missing_data("storage.capacity".to_owned(), "building capacity overflow"))
}

/// The room that the opened feed in it takes, whoever it belongs to (CK-887).
///
/// # Errors
/// Returns an error for feed that is outside the rules.
pub fn open_feed_ml(building: &BuildingState, rules: &Rules) -> Result<u128, DataError> {
    let open = building.recipe_state.open_feed.values();
    open.map(|feed| feed.volume_ml(rules)).sum()
}

/// The capacity open to new receipts, which depends on storage keepers, without the room of feed that lies open (CK-887).
///
/// # Errors
/// Returns an error if the capacity or the keeper count overflows.
#[inline]
pub fn receipt_capacity_ml(rules: &Rules, building: &BuildingState) -> Result<u128, DataError> {
    let capacity = kept_capacity_ml(rules, building)?;
    Ok(capacity.saturating_sub(open_feed_ml(building, rules)?))
}

/// The same with the room that opened feed takes today. Only this part of it may be remembered for another day.
///
/// # Errors
/// Returns an error for a building without valid rules or an overflow.
pub fn kept_capacity_ml(rules: &Rules, building: &BuildingState) -> Result<u128, DataError> {
    let capacity = store_capacity_ml(rules, building)?;
    let places = match building.kind.as_str() {
        "barn" => u64::from(building.levels),
        "granary" => u64::from(building.levels).div_ceil(4),
        _ => return Ok(capacity),
    };
    if places == 0 {
        return Ok(0);
    }
    let keepers = building
        .employment
        .iter()
        .try_fold(0_u64, |sum, entry| {
            sum.checked_add(entry.jobs.get("keepers").copied().unwrap_or(0))
        })
        .ok_or_else(|| missing_data("storage.keepers".into(), "keeper count overflow"))?;
    Ok(capacity * u128::from(keepers.min(places)) / u128::from(places))
}

// Receipt code asks for these two caps only when the corresponding live
// calculation would have been reached. The ordinary game uses LiveCaps.
/// How much a store takes in of each good.
pub trait ReceiptCaps {
    /// The most of a good that the store takes in.
    ///
    /// # Errors
    /// Returns an error for a building that does not fit the rules.
    fn target(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
    ) -> Result<u64, DataError>;
    /// The most of a good that the store keeps of its own make.
    ///
    /// # Errors
    /// Returns an error for a building that does not fit the rules.
    fn own_make(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
    ) -> Result<u64, DataError>;
    /// The standing places whose people the building keeps a good for.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    fn places(
        &self,
        rules: &Rules,
        building: &BuildingState,
        _good: usize,
    ) -> Result<u128, DataError> {
        standing_places(rules, building)
    }
    /// The volume open to new receipts of a good.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    fn capacity(
        &self,
        rules: &Rules,
        building: &BuildingState,
        _good: usize,
    ) -> Result<u128, DataError> {
        receipt_capacity_ml(rules, building)
    }
}

/// The days of use that a building of this kind has room for by its standing places.
fn room_days(kind: &str) -> u128 {
    match kind {
        kind if is_farm_like(kind) || kind == "lumber_camp" => 60,
        "monastery" | "nunnery" | "demesne" => 730,
        _ => 0,
    }
}

/// The room for a good that so many standing places give a building, whatever its recipes want. None if it overflows.
#[must_use]
pub fn room_by_places(kind: &str, good: &Good, places: u128) -> Option<u64> {
    let room = u128::from(good.pop_limit_milli)
        .checked_mul(places)?
        .checked_mul(room_days(kind))?;
    u64::try_from(room / (450 * 1000)).ok()
}

/// The most of a good that a building stores, with its limits read through `caps`.
///
/// # Errors
/// Returns an error when the good or the building does not fit the rules, or a number overflows.
pub fn building_good_cap_with_caps(
    rules: &Rules,
    building: &BuildingState,
    good_index: usize,
    caps: &impl ReceiptCaps,
) -> Result<u64, DataError> {
    let good = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("storage.good".to_owned(), "good index is outside rules"))?;
    let target_cap = caps.target(rules, building, good_index)?;
    if matches!(building.kind.as_str(), "barn" | "granary") {
        if good.stacked_outside
            || rules
                .herd_species
                .iter()
                .any(|species| species.animal == good.id)
        {
            return Ok(target_cap);
        }
        if building.kind == "granary" {
            let mut category = Some(good.category.as_str());
            let mut is_grain = false;
            for _ in 0..=rules.categories.len() {
                let Some(id) = category else { break };
                if id == "grain" {
                    is_grain = true;
                    break;
                }
                category = rules
                    .categories
                    .iter()
                    .find(|node| node.id == id)
                    .and_then(|node| node.parent.as_deref());
            }
            if !is_grain {
                return Ok(target_cap);
            }
        }
        return Ok(u64::MAX);
    }
    if room_days(&building.kind) == 0 {
        return Ok(target_cap);
    }
    let places = caps.places(rules, building, good_index)?;
    let mut cap = room_by_places(&building.kind, good, places)
        .ok_or_else(|| missing_data("storage.cap".to_owned(), "building good cap overflow"))?;
    cap = cap
        .max(target_cap)
        .max(crate::ledger_ops::made_room::made_room(
            rules, building, good_index,
        )?);
    Ok(cap)
}

/// What `building` holds stacked in the open of a good it makes, with the daily rate of its loss (CK-686), as if `more` units lay there
/// too.
///
/// It is the part above the building's limit of the day, read from the stock whenever it is needed. A good without a rate of its
/// own has no stack, nor has a building without a standing level that makes the good.
///
/// # Errors
/// Returns an error for a building without valid rules or an overflow.
pub fn open_stack(
    rules: &Rules,
    building: &BuildingState,
    good_index: usize,
    more: u64,
    caps: &impl ReceiptCaps,
) -> Result<(u64, u32), DataError> {
    let good = &rules.goods[good_index];
    let held = building.stock[good_index]
        .checked_add(more)
        .ok_or_else(|| missing_data("storage.building".into(), "stock overflow"))?;
    let Some(rate) = good.stack_spoil_ppm else {
        return Ok((0, 0));
    };
    if held == 0 || building.storehouse_accounts.is_some() {
        return Ok((0, 0));
    }
    let makes = rules
        .buildings
        .iter()
        .find(|definition| definition.id == building.kind)
        .ok_or_else(|| missing_data("storage.building".into(), "building definition missing"))?
        .methods
        .iter()
        .zip(&building.method_levels)
        .any(|(method, &levels)| levels > 0 && method.annual_output.contains_key(&good.id));
    if !makes {
        return Ok((0, 0));
    }
    let limit = building_good_cap_with_caps(rules, building, good_index, caps)?;
    Ok((held.saturating_sub(limit), rate))
}

/// The levels that a storehouse has of one kind of storage.
///
/// # Errors
/// Returns an error when the building has no such kind.
pub fn storehouse_group_levels(building: &BuildingState, group: usize) -> Result<u32, DataError> {
    building.method_levels.get(group).copied().ok_or_else(|| {
        missing_data(
            "storehouse.levels".to_owned(),
            "storehouse kind levels are missing",
        )
    })
}

/// The most of a good that a storehouse keeps: what its levels of the good's group hold, and at least the target for the good.
///
/// # Errors
/// Returns an error when the good is outside the rules or an amount overflows.
pub fn storehouse_good_cap_with_caps(
    rules: &Rules,
    building: &BuildingState,
    good_index: usize,
    caps: &impl ReceiptCaps,
) -> Result<u64, DataError> {
    let good = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("storehouse.good".to_owned(), "good index is outside rules"))?;
    let target_cap = caps.target(rules, building, good_index)?;
    let Some(group) = storehouse_group(&good.id) else {
        return Ok(target_cap);
    };
    let levels = u128::from(storehouse_group_levels(building, group)?);
    let cap = u128::from(good.pop_limit_milli)
        .checked_mul(50)
        .and_then(|value| value.checked_mul(levels))
        .ok_or_else(|| missing_data("storehouse.cap".to_owned(), "good cap overflow"))?
        / 1000;
    u64::try_from(cap)
        .map(|cap| cap.max(target_cap))
        .map_err(|_| missing_data("storehouse.cap".to_owned(), "good cap exceeds u64"))
}

/// How much of `offered` fits under a limit for the good and into the space that is left.
///
/// # Errors
/// Returns an error when the good or the stock does not fit the rules, or the volume overflows.
///
/// # Panics
/// Panics for an input that the rules do not allow.
pub fn room_by_cap_and_volume(
    rules: &Rules,
    stock: &[u64],
    good_index: usize,
    good_cap: u64,
    capacity_ml: u128,
    group: Option<usize>,
    offered: u64,
) -> Result<u64, DataError> {
    let good = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("storage.good".to_owned(), "good index is outside rules"))?;
    let stored_good = *stock.get(good_index).ok_or_else(|| {
        missing_data(
            "storage.stock".to_owned(),
            "stock dimensions do not match goods",
        )
    })?;
    let cap_room = good_cap.saturating_sub(stored_good);
    let used_volume = volume_used(rules, stock, group)?;
    let volume_room = capacity_ml.saturating_sub(used_volume);
    let by_volume = if good.stacked_outside || good.volume_ml == 0 {
        offered
    } else {
        u64::try_from((volume_room / u128::from(good.volume_ml)).min(u128::from(u64::MAX)))
            .expect("bounded by u64::MAX")
    };
    Ok(offered.min(cap_room).min(by_volume))
}
