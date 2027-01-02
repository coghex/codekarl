//! Stage allowances, stock receipts, and transfers at a place.

#[cfg(test)]
use super::EstateHold;
use super::{AnimalLot, Arrivals, HerdTransfer, PlaceEstateLocks, Resource, Stand, whole_share};
pub use crate::contract_data::stage::PlaceAssetStage;
pub use crate::contract_data::stage::StageAllowances;
use crate::{
    food_lots::FoodLots,
    food_plan::{GrainPlace, Kept},
};

/// What a payment may take of grain that must be milled out of a home's lot in a building. Another good has no such bound.
fn free_lot(
    kept: Option<&Kept>,
    lots: Option<&FoodLots>,
    (building, pop, good): (usize, usize, usize),
) -> u64 {
    match (kept, lots) {
        (Some(kept), Some(lots)) => lots
            .of(building, pop, good)
            .saturating_sub(kept.at(GrainPlace::Share(building), good)),
        _ => u64::MAX,
    }
}

/// The lock for a dying owner, capped by the physical amount not already locked.
#[must_use]
pub fn estate_lock(stock: u64, weight: u64, total_weight: u64, already_locked: u64) -> Option<u64> {
    if already_locked > stock {
        return None;
    }
    Some(whole_share(stock, weight, total_weight)?.min(stock - already_locked))
}

/// Result of receiving a contract payment at a local place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Receipt {
    /// Units stored for the receiving pop or its owned buildings and account.
    pub held: u64,
    /// Units routed to other local recipients by the existing overflow route.
    pub overflowed: u64,
    /// Units without any room, or unplaced units when overflow is not allowed.
    pub unplaced: u64,
}

/// Where a live-animal payment ended up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HerdReceipt {
    /// Animals and fleece placed in owned herds.
    pub held: HerdTransfer,
    /// Animals and fleece still requiring the accepted herd overflow route.
    pub unplaced: HerdTransfer,
    /// Heads that starved as the animals joined a herd that owed part of a death too.
    pub starved: u64,
}

/// Total whole units of `good` available to `pop` under CK-470 §4.1–§4.2:
/// unlocked personal stock + capped unlocked shares of owned non-storehouse buildings
/// + unlocked stock in `pop`'s own storehouse account (never communal or another pop's account).
#[must_use]
pub(crate) fn available_good_assets(
    day_stage: &PlaceAssetStage,
    place: &crate::PlaceState,
    pop: usize,
    good: usize,
    locks: &PlaceEstateLocks,
) -> Option<u64> {
    if pop >= place.pops.len()
        || day_stage.shares.len() != place.buildings.len()
        || day_stage
            .shares
            .iter()
            .any(|shares| shares.len() != place.pops.len())
    {
        return None;
    }
    let resource = Resource::Good(u32::try_from(good).ok()?);
    let personal = *place.pops.get(pop)?.stock.get(good)?;
    let mut total = locks.personal_available(pop, good, personal)?;
    for (index, building) in place.buildings.iter().enumerate() {
        if let Some(accounts) = &building.storehouse_accounts {
            let account = *accounts.pops.get(pop)?.get(good)?;
            let avail = locks.account_available(index, pop, good, account)?;
            total = total.checked_add(avail)?;
            continue;
        }
        if day_stage.shares[index][pop] == 0 {
            continue;
        }
        let physical = *building.stock.get(good)?;
        let unlocked = locks.building_available(index, resource, physical)?;
        let allowance = day_stage.remaining_allowance(pop, index, resource)?;
        total = total.checked_add(unlocked.min(allowance))?;
    }
    Some(total)
}

/// Debit `requested` whole units of `good` from `pop`'s CK-470 §4.1–§4.2 assets in canonical
/// order: personal stock, owned non-storehouse buildings by share (capped by daily allowance and
/// estate locks), then `pop`'s own storehouse account (never communal or another pop's account).
#[expect(
    clippy::too_many_lines,
    reason = "Each stock source and its age move atomically. "
)]
pub(crate) fn debit_good_assets(
    day_stage: &mut PlaceAssetStage,
    place: &mut crate::PlaceState,
    pop: usize,
    good: usize,
    requested: u64,
    locks: &PlaceEstateLocks,
) -> Option<(u64, crate::spoilage::Ages)> {
    if requested == 0 {
        return Some((0, crate::spoilage::Ages::default()));
    }
    let mut next = place.clone();
    let mut stage = day_stage.clone();
    if pop >= next.pops.len()
        || stage.shares.len() != next.buildings.len()
        || stage
            .shares
            .iter()
            .any(|shares| shares.len() != next.pops.len())
    {
        return None;
    }
    let good_u32 = u32::try_from(good).ok()?;
    let resource = Resource::Good(good_u32);
    let pop_slot = u64::try_from(pop).ok()?;
    let personal_avail =
        locks.personal_available(pop, good, *next.pops.get(pop)?.stock.get(good)?)?;
    let from_personal = requested.min(personal_avail);
    let personal = *next.pops[pop].stock.get(good)?;
    let mut age = crate::spoilage::Ages::default();
    next.pops[pop].consumption.stock_spoilage.transfer(
        &mut age,
        good_u32,
        personal,
        from_personal,
        0,
        1,
    )?;
    *next.pops[pop].stock.get_mut(good)? -= from_personal;
    let mut remaining = requested - from_personal;

    let mut ordered: Vec<_> = next
        .buildings
        .iter()
        .enumerate()
        .filter_map(|(index, building)| {
            let share = stage.shares[index][pop];
            (share > 0 && building.storehouse_accounts.is_none()).then_some((index, share))
        })
        .collect();
    ordered.sort_by_key(|&(index, share)| {
        let building = &next.buildings[index];
        let tier = match building.kind.as_str() {
            "barn" if building.storage.is_some() => 1,
            "granary" if building.storage.is_some() => 2,
            _ => 0,
        };
        (tier, std::cmp::Reverse(share), index)
    });
    for (index, _) in ordered {
        if remaining == 0 {
            break;
        }
        let slot = u32::try_from(index).ok()?;
        let physical = *next.buildings[index].stock.get(good)?;
        let unlocked = locks.building_available(index, resource, physical)?;
        let amount = stage
            .allowances
            .draw(pop_slot, slot, resource, remaining, unlocked)?;
        if amount > 0 {
            let split = locks.building_good_split(index, good_u32)?;
            next.buildings[index].recipe_state.stock_spoilage.transfer(
                &mut age,
                good_u32,
                physical,
                amount,
                requested - remaining,
                1,
            )?;
            crate::daily_production::debit_building(
                &mut next.buildings[index],
                good,
                amount,
                split,
                crate::daily_production::DrawSource::Ordinary,
            )?;
            remaining -= amount;
        }
    }
    for (index, building) in next.buildings.iter_mut().enumerate() {
        if remaining == 0 {
            break;
        }
        let Some(accounts) = &building.storehouse_accounts else {
            continue;
        };
        let account = *accounts.pops.get(pop)?.get(good)?;
        let available = locks.account_available(index, pop, good, account)?;
        let amount = remaining.min(available);
        if amount > 0 {
            let owner = u32::try_from(pop).ok()?;
            let ages = building
                .recipe_state
                .account_spoilage
                .entry(owner)
                .or_default();
            ages.transfer(
                &mut age,
                good_u32,
                account,
                amount,
                requested - remaining,
                1,
            )?;
            if ages.is_empty() {
                building.recipe_state.account_spoilage.remove(&owner);
            }
            crate::debit_storehouse(building, Some(pop), good, amount).ok()?;
            remaining -= amount;
        }
    }
    *place = next;
    *day_stage = stage;
    Some((requested - remaining, age))
}

/// Draw live animals with an extra cap for each building, if there is one (used by clientship fiefs so herds never drop
/// below their ordinary line or status reserve while still observing stage allowances).
#[expect(
    clippy::too_many_arguments,
    reason = "Mirrors draw_herd with the per-building fief cap slice."
)]
pub(crate) fn draw_herd_capped(
    day_stage: &mut PlaceAssetStage,
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop: usize,
    species: usize,
    requested: u64,
    locks: &std::collections::BTreeMap<(u32, Resource), u64>,
    per_building_cap: Option<&[u64]>,
) -> Option<Arrivals> {
    let mut next = place.clone();
    let mut stage = day_stage.clone();
    if pop >= next.pops.len()
        || stage.shares.len() != next.buildings.len()
        || per_building_cap.is_some_and(|caps| caps.len() != next.buildings.len())
        || stage
            .shares
            .iter()
            .any(|shares| shares.len() != next.pops.len())
    {
        return None;
    }
    let resource = Resource::Herd(u32::try_from(species).ok()?);
    rules.herd_species.get(species)?;
    let pop_slot = u64::try_from(pop).ok()?;
    let mut remaining = requested;
    let mut leaving = Arrivals::default();
    let mut ordered: Vec<_> = next
        .buildings
        .iter()
        .enumerate()
        .filter_map(|(index, building)| {
            let share = stage.shares[index][pop];
            (share > 0 && building.storehouse_accounts.is_none() && species < building.herds.len())
                .then_some((index, share))
        })
        .collect();
    ordered.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    for (index, _) in ordered {
        if remaining == 0 {
            break;
        }
        let slot = u32::try_from(index).ok()?;
        let building = &mut next.buildings[index];
        let heads = building.herds.get(species)?;
        let unlocked = heads.checked_sub(*locks.get(&(slot, resource)).unwrap_or(&0))?;
        let capped = per_building_cap.map_or(unlocked, |caps| unlocked.min(caps[index]));
        let amount = stage
            .allowances
            .draw(pop_slot, slot, resource, remaining, capped)?;
        let taken = crate::herd_condition::take_heads(building, rules, species, amount).ok()?;
        leaving.push(Stand::Building(index), taken);
        remaining -= amount;
    }
    *place = next;
    *day_stage = stage;
    Some(leaving)
}

/// Draw a good from personal stock, owned buildings by share, then the pop's storehouse accounts.
/// Building locks are unavailable but continue occupying their physical stock. The place and
/// stage are unchanged if any index, account or arithmetic is invalid.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn draw_good(
    day_stage: &mut PlaceAssetStage,
    place: &mut crate::PlaceState,
    pop: usize,
    good: usize,
    requested: u64,
    locks: &std::collections::BTreeMap<(u32, Resource), u64>,
) -> Option<u64> {
    draw_good_with_make(
        day_stage,
        place,
        pop,
        good,
        requested,
        locks,
        &std::collections::BTreeMap::new(),
        None,
        None,
    )
    .map(|(units, _)| units)
}

/// How many units of a good [`Self::draw_good`] could take from a pop's store, its owned buildings and its accounts.
pub(super) fn drawable_good(
    day_stage: &PlaceAssetStage,
    place: &crate::PlaceState,
    pop: usize,
    good: usize,
    locks: &std::collections::BTreeMap<(u32, Resource), u64>,
    kept: Option<&Kept>,
    lots: Option<&FoodLots>,
) -> Option<u64> {
    let resource = Resource::Good(u32::try_from(good).ok()?);
    let free =
        |at: GrainPlace, units: u64| units.saturating_sub(kept.map_or(0, |kept| kept.at(at, good)));
    let mut total = free(GrainPlace::Store, *place.pops.get(pop)?.stock.get(good)?);
    for (index, building) in place.buildings.iter().enumerate() {
        let units = if let Some(accounts) = &building.storehouse_accounts {
            free(
                GrainPlace::Account(index),
                *accounts.pops.get(pop)?.get(good)?,
            )
        } else if *day_stage.shares.get(index)?.get(pop)? > 0 {
            let slot = u32::try_from(index).ok()?;
            let locked = locks.get(&(slot, resource)).copied().unwrap_or(0);
            let unlocked = building.stock.get(good)?.checked_sub(locked)?;
            let allowed = unlocked.min(day_stage.remaining_allowance(pop, index, resource)?);
            allowed.min(free_lot(kept, lots, (index, pop, good)))
        } else {
            0
        };
        total = total.checked_add(units)?;
    }
    Some(total)
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "Each stock source and its age move atomically. "
)]
pub(super) fn draw_good_with_make(
    day_stage: &mut PlaceAssetStage,
    place: &mut crate::PlaceState,
    pop: usize,
    good: usize,
    requested: u64,
    locks: &std::collections::BTreeMap<(u32, Resource), u64>,
    made_locks: &std::collections::BTreeMap<(u32, u32), u64>,
    kept: Option<&Kept>,
    mut lots: Option<&mut FoodLots>,
) -> Option<(u64, crate::spoilage::Ages)> {
    let free =
        |at: GrainPlace, units: u64| units.saturating_sub(kept.map_or(0, |kept| kept.at(at, good)));
    let mut next = place.clone();
    let mut stage = day_stage.clone();
    if stage.shares.len() != next.buildings.len()
        || stage
            .shares
            .iter()
            .any(|shares| shares.len() != next.pops.len())
    {
        return None;
    }
    let resource = Resource::Good(u32::try_from(good).ok()?);
    let pop_slot = u64::try_from(pop).ok()?;
    let key = u32::try_from(good).ok()?;
    let payer = next.pops.get_mut(pop)?;
    let personal = *payer.stock.get(good)?;
    let from_personal = requested.min(free(GrainPlace::Store, personal));
    let mut age = crate::spoilage::Ages::default();
    payer
        .consumption
        .stock_spoilage
        .transfer(&mut age, key, personal, from_personal, 0, 1)?;
    payer.stock[good] -= from_personal;
    let mut remaining = requested - from_personal;
    let mut ordered: Vec<_> = next
        .buildings
        .iter()
        .enumerate()
        .filter_map(|(index, building)| {
            let share = stage.shares.get(index)?.get(pop).copied()?;
            (share > 0 && building.storehouse_accounts.is_none()).then_some((index, share))
        })
        .collect();
    ordered.sort_by_key(|&(index, share)| {
        let building = &next.buildings[index];
        let tier = match building.kind.as_str() {
            "barn" if building.storage.is_some() => 1,
            "granary" if building.storage.is_some() => 2,
            _ => 0,
        };
        (tier, std::cmp::Reverse(share), index)
    });
    for (index, _) in ordered {
        if remaining == 0 {
            break;
        }
        let slot = u32::try_from(index).ok()?;
        let stock = *next.buildings[index].stock.get(good)?;
        let total_locked = *locks.get(&(slot, resource)).unwrap_or(&0);
        let locked_make = *made_locks
            .get(&(slot, u32::try_from(good).ok()?))
            .unwrap_or(&0);
        let unlocked = stock.checked_sub(total_locked)?;
        let unlocked = unlocked.min(free_lot(kept, lots.as_deref(), (index, pop, good)));
        let amount = stage
            .allowances
            .draw(pop_slot, slot, resource, remaining, unlocked)?;
        if let Some(lots) = &mut lots {
            // What a building keeps for its work is in nobody's lot, and a payment of other goods may still take it.
            let units = amount.min(lots.of(index, pop, good));
            lots.take(index, pop, good, units).ok()?;
        }
        let split = crate::daily_production::HoldSplit {
            old: total_locked.checked_sub(locked_make)?,
            made: locked_make,
        };
        next.buildings[index].recipe_state.stock_spoilage.transfer(
            &mut age,
            key,
            stock,
            amount,
            requested - remaining,
            1,
        )?;
        crate::daily_production::debit_building(
            &mut next.buildings[index],
            good,
            amount,
            split,
            crate::daily_production::DrawSource::Ordinary,
        )?;
        remaining -= amount;
    }
    for (index, building) in next.buildings.iter_mut().enumerate() {
        if remaining == 0 {
            break;
        }
        let Some(accounts) = &building.storehouse_accounts else {
            continue;
        };
        let available = *accounts.pops.get(pop)?.get(good)?;
        let amount = remaining.min(free(GrainPlace::Account(index), available));
        let owner = u32::try_from(pop).ok()?;
        let ages = building
            .recipe_state
            .account_spoilage
            .entry(owner)
            .or_default();
        ages.transfer(&mut age, key, available, amount, requested - remaining, 1)?;
        if ages.is_empty() {
            building.recipe_state.account_spoilage.remove(&owner);
        }
        crate::debit_storehouse(building, Some(pop), good, amount).ok()?;
        remaining -= amount;
    }
    *place = next;
    *day_stage = stage;
    Some((requested - remaining, age))
}

/// Draw live animals from owned buildings in descending share order, respecting locks and daily allowances.
/// The place and stage are unchanged if any index or lock is invalid.
pub(crate) fn draw_herd(
    day_stage: &mut PlaceAssetStage,
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop: usize,
    species: usize,
    requested: u64,
    locks: &std::collections::BTreeMap<(u32, Resource), u64>,
) -> Option<Arrivals> {
    draw_herd_capped(
        day_stage, rules, place, pop, species, requested, locks, None,
    )
}

/// Draw these animals of an earlier draw, each from where it stood. Nothing is drawn if a herd has come into another condition or can no
/// longer give so many (CK-881).
pub(super) fn draw_herd_lots(
    day_stage: &mut PlaceAssetStage,
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop: usize,
    species: usize,
    lots: &[AnimalLot],
    locks: &std::collections::BTreeMap<(u32, Resource), u64>,
) -> Option<Arrivals> {
    let mut next = place.clone();
    let mut stage = day_stage.clone();
    let resource = Resource::Herd(u32::try_from(species).ok()?);
    let pop_slot = u64::try_from(pop).ok()?;
    let mut leaving = Arrivals::default();
    for lot in lots {
        let Stand::Building(index) = lot.from else {
            return None;
        };
        let slot = u32::try_from(index).ok()?;
        let building = next.buildings.get_mut(index)?;
        if *stage.shares.get(index)?.get(pop)? == 0
            || building.storehouse_accounts.is_some()
            || building.recipe_state.conditions.points(species) != lot.points
        {
            return None;
        }
        let heads = building.herds.get(species)?;
        let unlocked = heads.checked_sub(*locks.get(&(slot, resource)).unwrap_or(&0))?;
        let amount = stage
            .allowances
            .draw(pop_slot, slot, resource, lot.heads, unlocked)?;
        if amount != lot.heads {
            return None;
        }
        leaving.push(
            lot.from,
            crate::herd_condition::take_heads(building, rules, species, amount).ok()?,
        );
    }
    *place = next;
    *day_stage = stage;
    Some(leaving)
}

/// Receive into personal stock, then into the pop's other own stores in the owner's order, then optionally overflow.
/// Call on a cloned place with `overflow` false to check a potential initial payment can fit in full.
pub(crate) fn receive_good(
    day_stage: &PlaceAssetStage,
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop: usize,
    good: usize,
    offered: u64,
    overflow: bool,
) -> Option<Receipt> {
    receive_good_with_age(
        day_stage,
        rules,
        place,
        pop,
        good,
        offered,
        overflow,
        &mut crate::spoilage::Ages::default(),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "The receipt carries its stock, route and exact age together."
)]
#[expect(
    clippy::too_many_lines,
    reason = "The atomic receipt and final landing attribution share one transaction."
)]
pub(super) fn receive_good_with_age(
    day_stage: &PlaceAssetStage,
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop: usize,
    good: usize,
    offered: u64,
    overflow: bool,
    age: &mut crate::spoilage::Ages,
) -> Option<Receipt> {
    let mut age_next = age.clone();
    let key = u32::try_from(good).ok()?;
    let mut next = place.clone();
    if day_stage.shares.len() != next.buildings.len()
        || day_stage
            .shares
            .iter()
            .any(|shares| shares.len() != next.pops.len())
    {
        return None;
    }
    let held_for_pop = |place: &crate::PlaceState, slot: usize| -> Option<u64> {
        let mut held = *place.pops.get(slot)?.stock.get(good)?;
        for building in &place.buildings {
            if let Some(accounts) = &building.storehouse_accounts {
                held = held.checked_add(*accounts.pops.get(slot)?.get(good)?)?;
            }
        }
        Some(held)
    };
    let record_food = rules.goods.get(good)?.kcal > 0;
    let before = if record_food {
        (0..next.pops.len())
            .map(|slot| held_for_pop(&next, slot))
            .collect::<Option<Vec<_>>>()?
    } else {
        Vec::new()
    };
    let shared_before = if record_food {
        next.buildings
            .iter()
            .map(|building| {
                building
                    .storehouse_accounts
                    .as_ref()
                    .map_or(building.stock[good], |accounts| accounts.communal[good])
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let personal_before = *next.pops.get(pop)?.stock.get(good)?;
    let remaining = crate::receive_pop(rules, next.pops.get_mut(pop)?, good, offered).ok()?;
    age_next.transfer(
        &mut next.pops[pop].consumption.stock_spoilage,
        key,
        offered,
        offered - remaining,
        personal_before,
        1,
    )?;
    let personal = offered - remaining;
    // The contract's own shares decide what the pop owns, as they do when it pays.
    let alms = crate::food_plan::alms::alms_day_of(rules, &next).ok()?;
    let mut goods = crate::LiveSurplus::new(
        rules,
        &alms,
        &mut next.pops,
        &mut next.buildings,
        good,
        remaining,
        &mut age_next,
    )
    .ok()?;
    let placed = crate::place_surplus(
        &mut goods,
        &crate::Route {
            giver: pop,
            shares: &day_stage.shares,
            left_out: None,
            no_alms: &[],
            accounts: true,
            reach: if overflow {
                crate::Reach::Alms
            } else {
                crate::Reach::OwnStores
            },
        },
    )
    .ok()?;
    if record_food {
        for (index, previous) in shared_before.into_iter().enumerate() {
            let building = &next.buildings[index];
            let now = building
                .storehouse_accounts
                .as_ref()
                .map_or(building.stock[good], |accounts| accounts.communal[good]);
            let received = now.checked_sub(previous)?;
            crate::record_shared_food_receipt(
                rules,
                &mut next.pops,
                &mut next.buildings,
                index,
                good,
                received,
            )
            .ok()?;
        }
        for (slot, previous) in before.into_iter().enumerate() {
            let received = held_for_pop(&next, slot)?.checked_sub(previous)?;
            crate::record_food_receipt(rules, &mut next.pops[slot], good, received).ok()?;
        }
    }
    let receipt = Receipt {
        held: personal + placed.own,
        overflowed: placed.beyond,
        unplaced: remaining - placed.own - placed.beyond,
    };
    *place = next;
    *age = age_next;
    Some(receipt)
}

/// Receive live animals into owned buildings with herd room, returning any unplaced heads.
/// Herd overflow is left to the caller's existing herd route.
pub(crate) fn receive_herd(
    day_stage: &PlaceAssetStage,
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop: usize,
    species: usize,
    mut offered: Arrivals,
) -> Option<HerdReceipt> {
    let mut next = place.clone();
    if pop >= next.pops.len()
        || day_stage.shares.len() != next.buildings.len()
        || day_stage
            .shares
            .iter()
            .any(|shares| shares.len() != next.pops.len())
    {
        return None;
    }
    rules.herd_species.get(species)?;
    let mut left = offered.heads().ok()?;
    let mut held = HerdTransfer::default();
    // What goes to one herd goes there at once, whether below its standard level or above it.
    let mut coming = vec![HerdTransfer::default(); next.buildings.len()];
    for to_standard in [true, false] {
        for (index, building) in next.buildings.iter().enumerate() {
            if left == 0 {
                break;
            }
            if day_stage.shares[index][pop] == 0 {
                continue;
            }
            let maximum = crate::herd_maximums(rules, building)
                .ok()?
                .get(species)
                .copied()
                .flatten()
                .unwrap_or(0);
            let limit = if to_standard {
                crate::herd_standard_level(rules, maximum)
            } else {
                maximum
            };
            if limit == 0 {
                continue;
            }
            let heads = *building.herds.get(species)? + coming[index].heads;
            let amount = left.min(limit.saturating_sub(heads));
            let part = offered.take(amount).ok()?;
            left -= amount;
            coming[index].join(part).ok()?;
            held.join(part).ok()?;
        }
    }
    let mut starved = 0;
    for (building, coming) in next.buildings.iter_mut().zip(coming) {
        if coming.heads > 0 {
            starved += crate::herd_condition::put_heads(building, rules, species, coming).ok()?;
        }
    }
    *place = next;
    Some(HerdReceipt {
        held,
        unplaced: offered.rest().ok()?,
        starved,
    })
}

#[cfg(test)]
#[path = "asset_stage_shares_tests.rs"]
mod shares_tests;
