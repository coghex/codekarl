//! What a client has of a good at its place for a lord's meal in winter, and taking it from there.

use crate::contract_data::{Resource, locks::PlaceEstateLocks, stage::PlaceAssetStage};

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
