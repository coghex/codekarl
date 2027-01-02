//! Repair backing, stock debits, commitment, and estate capture.

use super::{BTreeSet, RepairSource, remaining_repair_materials};
pub(crate) use crate::contract_data::locks::apply_estate_capture;
pub use crate::state_records::condition::RepairDebit;
pub use crate::state_records::condition::RepairReserveLot;

/// Divide each committed good over the sources in the order they were reserved.
///
/// # Errors
/// Rejects overflow or a commitment larger than the surviving reserve.
pub fn split_repair_debits(
    reserve: &std::collections::BTreeMap<
        RepairSource,
        std::collections::BTreeMap<u32, RepairReserveLot>,
    >,
    debit: &std::collections::BTreeMap<u32, u64>,
    source_order: &[RepairSource],
) -> Result<
    std::collections::BTreeMap<RepairSource, std::collections::BTreeMap<u32, u64>>,
    &'static str,
> {
    let mut seen = BTreeSet::new();
    if source_order.iter().any(|source| !seen.insert(source))
        || reserve.keys().any(|source| !seen.contains(source))
    {
        return Err("invalid repair source order");
    }
    let mut result = std::collections::BTreeMap::new();
    for (&good, &amount) in debit {
        let mut left = amount;
        for source in source_order {
            let Some(goods) = reserve.get(source) else {
                continue;
            };
            let available = goods.get(&good).map_or(0, |lot| lot.reserved_milli);
            let take = left.min(available);
            if take != 0 {
                result
                    .entry(source.clone())
                    .or_insert_with(std::collections::BTreeMap::new)
                    .insert(good, take);
                left -= take;
            }
            if left == 0 {
                break;
            }
        }
        if left != 0 {
            return Err("repair debit exceeds surviving reserve");
        }
    }
    Ok(result)
}

/// Commit one building's closing-month plan, releasing all unused backing.
/// Returns the whole units opened by good for the payday stock ledger.
/// Changes are staged so an invalid reserve cannot partially settle a place.
///
/// # Errors
/// Rejects invalid saved plans, estate holds, inventories or arithmetic.
#[expect(
    clippy::too_many_lines,
    reason = "One staged operation settles all repair sources atomically."
)]
pub(crate) fn commit_repair_building(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    book: &crate::contracts::ContractBook,
    building_index: usize,
) -> Result<Vec<u64>, crate::DataError> {
    let fail = || crate::missing_data("building.repair".into(), "invalid repair commitment");
    let existing = place.buildings.get(building_index).ok_or_else(fail)?;
    if existing
        .condition
        .repair_intent
        .as_ref()
        .and_then(|intent| intent.plan.as_ref())
        .is_none()
    {
        return Ok(vec![0; rules.goods.len()]);
    }
    let mut staged = place.clone();
    let building = staged.buildings.get_mut(building_index).ok_or_else(fail)?;
    let Some(intent) = building.condition.repair_intent.clone() else {
        return Ok(vec![0; rules.goods.len()]);
    };
    let Some(plan) = intent.plan else {
        return Ok(vec![0; rules.goods.len()]);
    };
    let reserve = std::mem::take(&mut building.condition.repair_reserve);
    let mut held = std::collections::BTreeMap::<u32, u64>::new();
    for goods in reserve.values() {
        for (&good, lot) in goods {
            let entry = held.entry(good).or_default();
            *entry = entry.checked_add(lot.reserved_milli).ok_or_else(fail)?;
        }
    }
    let committed = crate::building_condition::commitment(&plan, &held).map_err(|_| fail())?;
    let parts = split_repair_debits(&reserve, &committed.debit_milli, &plan.source_order)
        .map_err(|_| fail())?;
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&staged, book).ok_or_else(fail)?;
    let mut opened = vec![0_u64; rules.goods.len()];
    for (source, goods) in parts {
        for (good, amount) in goods {
            let index = usize::try_from(good).map_err(|_| fail())?;
            let name = &rules.goods.get(index).ok_or_else(fail)?.id;
            let lot = reserve
                .get(&source)
                .and_then(|goods| goods.get(&good))
                .ok_or_else(fail)?;
            let debit = match source {
                RepairSource::Building => {
                    let building = staged.buildings.get_mut(building_index).ok_or_else(fail)?;
                    let physical = building
                        .storehouse_accounts
                        .as_ref()
                        .map_or(&building.stock, |accounts| &accounts.communal)
                        .get(index)
                        .copied()
                        .ok_or_else(fail)?;
                    let pantry = building
                        .recipe_state
                        .pantry_milli
                        .get(name)
                        .copied()
                        .unwrap_or(0);
                    let debit = lot
                        .committed_balances(amount, pantry, physical)
                        .map_err(|_| fail())?;
                    let (stock_age, pantry_age) = crate::spoilage::building_pantry_transition(
                        building,
                        good,
                        physical,
                        pantry,
                        debit.opened_units,
                        debit.pantry_milli,
                    )
                    .ok_or_else(fail)?;
                    crate::daily_production::debit_building(
                        building,
                        index,
                        debit.opened_units,
                        locks
                            .building_good_split(building_index, good)
                            .ok_or_else(fail)?,
                        crate::daily_production::DrawSource::Ordinary,
                    )
                    .ok_or_else(fail)?;
                    crate::spoilage::commit_building_pantry_transition(
                        building, stock_age, pantry_age,
                    );
                    if debit.pantry_milli == 0 {
                        building.recipe_state.pantry_milli.remove(name);
                    } else {
                        building
                            .recipe_state
                            .pantry_milli
                            .insert(name.clone(), debit.pantry_milli);
                    }
                    debit
                }
            };
            opened[index] = opened[index]
                .checked_add(debit.opened_units)
                .ok_or_else(fail)?;
        }
    }
    let condition = &mut staged.buildings[building_index].condition;
    crate::building_condition::book_repair(condition, intent.target, &committed.progress)
        .map_err(|_| fail())?;
    if condition.value == intent.target {
        condition.repair_intent = None;
    } else if let Some(intent) = &mut condition.repair_intent {
        intent.plan = None;
    }
    if let Some(target) = staged.buildings[building_index]
        .condition
        .repair_intent
        .as_ref()
        .map(|intent| intent.target)
    {
        let materials =
            remaining_repair_materials(rules, &staged.buildings[building_index], target)?;
        staged.buildings[building_index]
            .condition
            .repair_intent
            .as_mut()
            .ok_or_else(fail)?
            .remaining_materials = materials;
    }
    *place = staged;
    Ok(opened)
}

/// The portion of this building's opened pantry held for repair.
pub(crate) fn reserved_building_pantry(
    building: &crate::BuildingState,
    good: usize,
) -> Option<u64> {
    let good = u32::try_from(good).ok()?;
    Some(
        building
            .condition
            .repair_reserve
            .get(&RepairSource::Building)
            .and_then(|goods| goods.get(&good))
            .map_or(0, |lot| lot.pantry_milli),
    )
}
