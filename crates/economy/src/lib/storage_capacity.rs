//! Storage capacity.

use super::{
    BuildingState, DataError, RecipeInput, Rules, StorehouseAccounts, building_condition,
    is_farm_like, largest_remainder, level_job_pools, missing_data, supply, workshop_store,
};

// Split a receipt by weight, repeatedly redistributing shares that do not fit.
pub(super) fn split_with_caps(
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

pub(super) fn empty_storehouse_accounts(rules: &Rules, pop_count: usize) -> StorehouseAccounts {
    let empty = vec![0; rules.goods.len()];
    StorehouseAccounts {
        pops: vec![empty.clone(); pop_count],
        communal: empty,
    }
}

pub(super) fn storehouse_physical_stock(rules: &Rules, accounts: &StorehouseAccounts) -> Vec<u64> {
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

pub(super) fn storehouse_group(good_id: &str) -> Option<usize> {
    match good_id {
        "oats" | "barley" | "peas_beans" => Some(0),
        "cow_milk" | "beef" | "pork" | "mutton" | "white_fish" | "oily_fish" | "salmon"
        | "eels" | "freshwater_fish" | "shellfish" | "seaweed" | "bird_game" | "seabird_eggs"
        | "apples" | "vegetables" => Some(1),
        "ale" | "mead" | "wine" => Some(2),
        _ => None,
    }
}

pub(super) fn volume_used(
    rules: &Rules,
    stock: &[u64],
    group: Option<usize>,
) -> Result<u128, DataError> {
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

pub(super) fn standing_places(rules: &Rules, building: &BuildingState) -> Result<u128, DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|definition| definition.id == building.kind)
        .ok_or_else(|| missing_data("storage.building".into(), "building definition missing"))?;
    // The store is as large as the levels were built, whatever their boats bring in (CK-740).
    level_job_pools(definition, &building.method_levels)?
        .iter()
        .try_fold(0_u128, |sum, pool| sum.checked_add(u128::from(pool.places)))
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
        .zip(Some(workshop_store::made_room_ml(rules, building)?))
        .and_then(|(places, made)| places.checked_add(made))
        .ok_or_else(|| missing_data("storage.capacity".to_owned(), "building capacity overflow"))
}

/// The capacity open to new receipts, which depends on storage keepers.
///
/// # Errors
/// Returns an error if the capacity or the keeper count overflows.
pub fn receipt_capacity_ml(rules: &Rules, building: &BuildingState) -> Result<u128, DataError> {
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

pub(super) fn building_target_cap(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
) -> Result<u64, DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data("storage.cap".into(), "unknown building"))?;
    let item = rules
        .goods
        .get(good)
        .ok_or_else(|| missing_data("storage.cap".into(), "unknown good"))?;
    let building_class = [
        "wood",
        "stone",
        "timber",
        "straw",
        "clay",
        "cut_stone",
        "lime",
        "tools",
    ]
    .iter()
    .any(|class| building_condition::building_class_supply(rules, item, class) != 0);
    let ordinary_class = ["tools", "container", "cordage"]
        .iter()
        .any(|class| item.category_supplied(class, 1) != 0);
    let matches_input = |input: &RecipeInput| match input {
        RecipeInput::Good(id) => id == &item.id,
        RecipeInput::Class(id) => item.category_supplied(id, 1) != 0,
        RecipeInput::Butcher(_) | RecipeInput::Milk(_) | RecipeInput::Shear(_) => false,
    };
    let recipe_input = definition
        .methods
        .iter()
        .flat_map(|method| &method.recipes)
        .filter(|recipe| matches!(recipe.input, RecipeInput::Good(_) | RecipeInput::Class(_)))
        .any(|recipe| {
            matches_input(&recipe.input)
                || recipe
                    .extra_inputs
                    .iter()
                    .any(|extra| matches_input(&extra.input))
        });
    if !building_class && !ordinary_class && !recipe_input {
        return Ok(0);
    }
    let prices = rules
        .goods
        .iter()
        .map(|item| item.base_price)
        .collect::<Vec<_>>();
    let targets = supply::annual_targets(rules, definition, building, 768, &prices)?;
    supply::target_cap_bounded(rules, building, &prices, good, &targets)
}

// Receipt code asks for these two caps only when the corresponding live
// calculation would have been reached. The ordinary game uses LiveCaps.
pub(super) trait ReceiptCaps {
    fn target(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
    ) -> Result<u64, DataError>;
    fn own_make(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
    ) -> Result<u64, DataError>;
    /// The standing places whose people the building keeps a good for.
    fn places(
        &self,
        rules: &Rules,
        building: &BuildingState,
        _good: usize,
    ) -> Result<u128, DataError> {
        standing_places(rules, building)
    }
    /// The volume open to new receipts of a good.
    fn capacity(
        &self,
        rules: &Rules,
        building: &BuildingState,
        _good: usize,
    ) -> Result<u128, DataError> {
        receipt_capacity_ml(rules, building)
    }
}

pub(super) struct LiveCaps;

impl ReceiptCaps for LiveCaps {
    fn target(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
    ) -> Result<u64, DataError> {
        building_target_cap(rules, building, good)
    }

    fn own_make(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
    ) -> Result<u64, DataError> {
        super::daily_capacity::good_cap(rules, building, good)
    }
}

pub(super) fn building_good_cap(
    rules: &Rules,
    building: &BuildingState,
    good_index: usize,
) -> Result<u64, DataError> {
    building_good_cap_with_caps(rules, building, good_index, &LiveCaps)
}

pub(super) fn building_good_cap_with_caps(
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
    let days = match building.kind.as_str() {
        kind if is_farm_like(kind) || kind == "lumber_camp" => 60_u128,
        "monastery" | "nunnery" | "demesne" => 730,
        _ => 0,
    };
    if days == 0 {
        return Ok(target_cap);
    }
    let cap = u128::from(good.pop_limit_milli)
        .checked_mul(caps.places(rules, building, good_index)?)
        .and_then(|value| value.checked_mul(days))
        .ok_or_else(|| missing_data("storage.cap".to_owned(), "building good cap overflow"))?
        / (450 * 1000);
    let mut cap = u64::try_from(cap)
        .map_err(|_| missing_data("storage.cap".to_owned(), "building good cap exceeds u64"))?;
    cap = cap
        .max(target_cap)
        .max(workshop_store::made_room(rules, building, good_index)?);
    Ok(cap)
}

/// What `building` holds stacked in the open of a good it makes, with the daily rate of its loss (CK-686).
///
/// It is the part above the building's limit of the day, read from the stock whenever it is needed. A good without a rate of its
/// own has no stack, nor has a building without a standing level that makes the good.
pub(super) fn open_stack(
    rules: &Rules,
    building: &BuildingState,
    good_index: usize,
    caps: &impl ReceiptCaps,
) -> Result<(u64, u32), DataError> {
    let good = &rules.goods[good_index];
    let held = building.stock[good_index];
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

pub(super) fn storehouse_group_levels(
    building: &BuildingState,
    group: usize,
) -> Result<u32, DataError> {
    building.method_levels.get(group).copied().ok_or_else(|| {
        missing_data(
            "storehouse.levels".to_owned(),
            "storehouse kind levels are missing",
        )
    })
}

pub(super) fn storehouse_good_cap(
    rules: &Rules,
    building: &BuildingState,
    good_index: usize,
) -> Result<u64, DataError> {
    storehouse_good_cap_with_caps(rules, building, good_index, &LiveCaps)
}

pub(super) fn storehouse_good_cap_with_caps(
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

pub(super) fn room_by_cap_and_volume(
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
