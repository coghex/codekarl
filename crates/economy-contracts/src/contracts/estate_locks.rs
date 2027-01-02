//! Assets held in estates and reconciliation of estate locks.

use super::{AnimalLot, Arrivals, Resource, Stand};
pub use crate::contract_data::locks::EstateHold;
pub use crate::contract_data::locks::PlaceEstateLocks;

/// Draw locked goods directly in estate order: personal stores, building locks, then private accounts.
/// Storehouse ownership locks debit the communal account, never another pop's private account.
/// The hold and place are unchanged on invalid dimensions, missing assets or arithmetic failure.
/// The comfort set-aside is the caller's: a committed payment of personal fuel must lower it.
pub(super) fn draw_held_good(
    estate: &mut EstateHold,
    place: &mut crate::PlaceState,
    good: u32,
    requested: u64,
) -> Option<u64> {
    draw_held_good_with_age(estate, place, good, requested).map(|(units, _)| units)
}

#[expect(
    clippy::too_many_lines,
    reason = "Each stock source and its age move atomically. "
)]
pub(super) fn draw_held_good_with_age(
    estate: &mut EstateHold,
    place: &mut crate::PlaceState,
    good: u32,
    requested: u64,
) -> Option<(u64, crate::spoilage::Ages)> {
    if place.id != estate.place {
        return None;
    }
    let mut hold = estate.clone();
    let mut next = place.clone();
    let pop = next.pops.iter().position(|pop| pop.id == hold.pop)?;
    let index = usize::try_from(good).ok()?;
    let mut remaining = requested;
    let mut age = crate::spoilage::Ages::default();
    if let Some(locked) = hold.personal.get_mut(&good) {
        let amount = remaining.min(*locked);
        let payer = next.pops.get_mut(pop)?;
        let stock = *payer.stock.get(index)?;
        payer.consumption.stock_spoilage.transfer(
            &mut age,
            good,
            stock,
            amount,
            requested - remaining,
            1,
        )?;
        payer.stock[index] = stock.checked_sub(amount)?;
        *locked -= amount;
        remaining -= amount;
    }
    for (&slot, resources) in &mut hold.buildings {
        if remaining == 0 {
            break;
        }
        let Some(locked) = resources.get_mut(&Resource::Good(good)) else {
            continue;
        };
        let amount = remaining.min(*locked);
        let locked_make = hold
            .building_made
            .get(&slot)
            .and_then(|goods| goods.get(&good))
            .copied()
            .unwrap_or(0);
        let split = crate::daily_production::HoldSplit {
            old: locked.checked_sub(locked_make)?,
            made: locked_make,
        };
        let (left, made_taken) = crate::daily_production::debit_hold(split, amount)?;
        let building = next.buildings.get_mut(usize::try_from(slot).ok()?)?;
        let source_stock = building
            .storehouse_accounts
            .as_ref()
            .map_or(building.stock[index], |accounts| accounts.communal[index]);
        let ages = if building.storehouse_accounts.is_some() {
            &mut building.recipe_state.communal_spoilage
        } else {
            &mut building.recipe_state.stock_spoilage
        };
        ages.transfer(
            &mut age,
            good,
            source_stock,
            amount,
            requested - remaining,
            1,
        )?;
        if building.storehouse_accounts.is_some() {
            crate::debit_storehouse(building, None, index, amount).ok()?;
        } else {
            let stock = building.stock.get_mut(index)?;
            *stock = stock.checked_sub(amount)?;
        }
        *locked -= amount;
        if let Some(goods) = hold.building_made.get_mut(&slot) {
            if left.made == 0 {
                goods.remove(&good);
            } else {
                goods.insert(good, left.made);
            }
            if goods.is_empty() {
                hold.building_made.remove(&slot);
            }
        }
        if made_taken > 0 {
            let make = building.monthly_make.get_mut(&good)?;
            *make = make.checked_sub(made_taken)?;
            if *make == 0 {
                building.monthly_make.remove(&good);
            }
        }
        remaining -= amount;
    }
    for (&slot, goods) in &mut hold.accounts {
        if remaining == 0 {
            break;
        }
        let Some(locked) = goods.get_mut(&good) else {
            continue;
        };
        let amount = remaining.min(*locked);
        let building = next.buildings.get_mut(usize::try_from(slot).ok()?)?;
        let source_stock = *building
            .storehouse_accounts
            .as_ref()?
            .pops
            .get(pop)?
            .get(index)?;
        let owner = u32::try_from(pop).ok()?;
        let ages = building
            .recipe_state
            .account_spoilage
            .entry(owner)
            .or_default();
        ages.transfer(
            &mut age,
            good,
            source_stock,
            amount,
            requested - remaining,
            1,
        )?;
        if ages.is_empty() {
            building.recipe_state.account_spoilage.remove(&owner);
        }
        crate::debit_storehouse(building, Some(pop), index, amount).ok()?;
        *locked -= amount;
        remaining -= amount;
    }
    *estate = hold;
    *place = next;
    Some((requested - remaining, age))
}

/// Draw locked live heads directly, carrying their proportional fleece with them, those of each herd apart.
/// The hold and place are unchanged on missing assets or arithmetic failure.
pub(super) fn draw_held_herd(
    estate: &mut EstateHold,
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    species: u32,
    requested: u64,
) -> Option<Arrivals> {
    let index = usize::try_from(species).ok()?;
    let mut remaining = requested;
    let mut lots = Vec::new();
    for (&slot, resources) in &estate.buildings {
        let locked = resources.get(&Resource::Herd(species)).copied();
        let heads = remaining.min(locked.unwrap_or(0));
        if heads == 0 {
            continue;
        }
        let slot = usize::try_from(slot).ok()?;
        let building = place.buildings.get(slot)?;
        lots.push(AnimalLot {
            from: Stand::Building(slot),
            points: building.recipe_state.conditions.points(index),
            heads,
        });
        remaining -= heads;
    }
    draw_held_lots(estate, rules, place, species, &lots)
}

/// Draw these heads of an earlier draw, each from where it stood. Nothing is drawn if a herd has come into another condition (CK-881).
pub(super) fn draw_held_lots(
    estate: &mut EstateHold,
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    species: u32,
    lots: &[AnimalLot],
) -> Option<Arrivals> {
    if place.id != estate.place {
        return None;
    }
    let mut hold = estate.clone();
    let mut next = place.clone();
    let index = usize::try_from(species).ok()?;
    rules.herd_species.get(index)?;
    let mut leaving = Arrivals::default();
    for lot in lots {
        let Stand::Building(slot) = lot.from else {
            return None;
        };
        let building = next.buildings.get_mut(slot)?;
        if building.recipe_state.conditions.points(index) != lot.points {
            return None;
        }
        let locked = hold
            .buildings
            .get_mut(&u32::try_from(slot).ok()?)?
            .get_mut(&Resource::Herd(species))?;
        *locked = locked.checked_sub(lot.heads)?;
        leaving.push(
            lot.from,
            crate::herd_condition::take_heads(building, rules, index, lot.heads).ok()?,
        );
    }
    *estate = hold;
    *place = next;
    Some(leaving)
}
