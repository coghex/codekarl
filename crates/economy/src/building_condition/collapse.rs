//! Collapse and downsize geometry, capacity loss, and level selection.

use std::cmp::Reverse;

use super::{BTreeSet, Ruin, standing_units};

/// Select a storehouse group to lose one level: most levels first, with ties
/// in grain, cellar, drink order. Returns `None` when there are no levels.
#[must_use]
pub fn collapsing_storehouse_group(levels: [u32; 3]) -> Option<usize> {
    let largest = *levels.iter().max()?;
    if largest == 0 {
        None
    } else {
        levels.iter().position(|&count| count == largest)
    }
}

/// The structural capacity and records removed by one collapse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollapsePlan {
    /// Units of capacity lost and represented by the new ruin (one through five).
    pub lost_units: u32,
    /// Capacity units remaining after the collapse.
    pub remaining_units: u32,
    /// Method records to remove, in descending record-number order.
    pub removed_records: Vec<u32>,
    /// Unoccupied capacity left after removing whole records.
    pub free_units: u32,
}

/// Staged structural result; its caller must settle workers, herds and owners
/// before installing this building in the place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollapseGeometry {
    /// Structural building after removing capacity and appending the ruin.
    pub building: crate::BuildingState,
    /// The capacity and source records selected by the collapse.
    pub plan: CollapsePlan,
}

/// Prepare the structural part of a collapse without changing live state.
///
/// # Errors
/// Rejects malformed records, capacity, storage groups or the collapse date.
pub fn prepare_collapse_geometry(
    rules: &crate::Rules,
    building: &crate::BuildingState,
    year: u16,
    month: u8,
) -> Result<Option<CollapseGeometry>, crate::DataError> {
    prepare_lost_geometry(rules, building, year, month, None)
}

/// Prepare the structural part of a downsize (CK-541 §3.6): the same transition as a collapse, for a building whose condition is
/// whatever it is, removing the unused units first and then the records of `order`, in that order, until five units (or all of
/// them) are lost.
///
/// # Errors
/// Rejects malformed records, capacity, storage groups, an order that cannot supply the units, or the date.
pub fn prepare_downsize_geometry(
    rules: &crate::Rules,
    building: &crate::BuildingState,
    year: u16,
    month: u8,
    order: &[u32],
) -> Result<Option<CollapseGeometry>, crate::DataError> {
    prepare_lost_geometry(rules, building, year, month, Some(order))
}

#[expect(
    clippy::too_many_lines,
    reason = "One staged transition validates and updates all structural geometry."
)]
fn prepare_lost_geometry(
    rules: &crate::Rules,
    building: &crate::BuildingState,
    year: u16,
    month: u8,
    order: Option<&[u32]>,
) -> Result<Option<CollapseGeometry>, crate::DataError> {
    let fail = || crate::missing_data("building.collapse".into(), "invalid collapse geometry");
    if year == 0 || !(1..=12).contains(&month) || (order.is_none() && building.condition.value != 0)
    {
        return Err(fail());
    }
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == building.kind)
        .ok_or_else(fail)?;
    let units = standing_units(definition, building).map_err(|_| fail())?;
    if units == 0 {
        return Ok(None);
    }
    let mut staged = building.clone();
    let plan = if definition.methods.is_empty() {
        if building.levels == 0 {
            return Err(fail());
        }
        if building.kind == "storehouse" {
            let groups: [u32; 3] = building
                .method_levels
                .as_slice()
                .try_into()
                .map_err(|_| fail())?;
            let total = groups
                .iter()
                .try_fold(0_u32, |sum, &x| sum.checked_add(x))
                .ok_or_else(fail)?;
            if total != building.levels {
                return Err(fail());
            }
            let group = collapsing_storehouse_group(groups).ok_or_else(fail)?;
            staged.method_levels[group] -= 1;
        } else {
            if building.method_levels.as_slice() != [building.levels] {
                return Err(fail());
            }
            staged.method_levels[0] -= 1;
        }
        staged.levels -= 1;
        CollapsePlan {
            lost_units: 5,
            remaining_units: units - 5,
            removed_records: Vec::new(),
            free_units: 0,
        }
    } else {
        let mut records = Vec::with_capacity(building.level_records.len());
        for record in &building.level_records {
            let method = definition
                .methods
                .get(record.method as usize)
                .ok_or_else(fail)?;
            records.push((record.number, method.size_units));
        }
        // What works to order goes last, as in a downsize (CK-877).
        let to_order = crate::ledger_ops::levels(definition, building);
        let mut last_to_order = Vec::new();
        if !to_order.is_empty() {
            last_to_order.extend(records.iter().map(|(number, _)| *number));
            last_to_order.sort_by_key(|number| (to_order.contains(number), Reverse(*number)));
        }
        let plan = match order {
            Some(order) => plan_downsize(units, &records, order),
            None if to_order.is_empty() => plan_collapse(units, &records),
            None => plan_downsize(units, &records, &last_to_order),
        }
        .map_err(|_| fail())?
        .ok_or_else(fail)?;
        staged.units = plan.remaining_units;
        staged
            .level_records
            .retain(|record| !plan.removed_records.contains(&record.number));
        let mut remap = std::collections::BTreeMap::new();
        for (index, record) in staged.level_records.iter_mut().enumerate() {
            let number = u32::try_from(index).map_err(|_| fail())?;
            remap.insert(record.number, number);
            record.number = number;
        }
        for rows in [
            &mut staged.recipe_state.monthly_outputs,
            &mut staged.recipe_state.monthly_containers,
        ] {
            *rows = std::mem::take(rows)
                .into_iter()
                .filter_map(|(old, value)| remap.get(&old).map(|&new| (new, value)))
                .collect();
        }
        staged.levels = u32::try_from(staged.level_records.len()).map_err(|_| fail())?;
        if staged.levels == 0 {
            staged.recipe_state.church_light = 0;
        }
        staged.method_levels = vec![0; definition.methods.len()];
        for record in &staged.level_records {
            let count = staged
                .method_levels
                .get_mut(record.method as usize)
                .ok_or_else(fail)?;
            *count = count.checked_add(1).ok_or_else(fail)?;
        }
        (staged.method_suitability, staged.herd_grazing_sums) =
            crate::derive_level_sums(rules, definition, &staged.level_records)?;
        plan
    };
    staged.records_version = staged.records_version.checked_add(1).ok_or_else(fail)?;
    staged.planned_move = None;
    staged.condition.ruins.push(Ruin {
        form: staged.form,
        units: u8::try_from(plan.lost_units).map_err(|_| fail())?,
        year,
        month,
    });
    if plan.remaining_units == 0 {
        staged.condition.repair_intent = None;
        staged.condition.repair_reserve.clear();
        staged.condition.ruins_only = true;
        staged.condition.ruin_owners.clear();
    }
    Ok(Some(CollapseGeometry {
        building: staged,
        plan,
    }))
}

/// Plan one collapse, spending free units first, then highest-numbered records.
///
/// Each record is `(number, size_in_units)`. A partially needed record is
/// removed whole; its excess capacity remains free. A zero-unit building has
/// no further collapse to plan.
///
/// # Errors
/// Returns an error for zero-sized or duplicate records, arithmetic overflow,
/// or records that occupy more units than the building has.
pub fn plan_collapse(
    units: u32,
    records: &[(u32, u32)],
) -> Result<Option<CollapsePlan>, &'static str> {
    let mut seen = BTreeSet::new();
    let mut used = 0_u32;
    for &(number, size) in records {
        if size == 0 || !seen.insert(number) {
            return Err("invalid structural record");
        }
        used = used.checked_add(size).ok_or("structural units overflow")?;
    }
    let free = units.checked_sub(used).ok_or("records exceed capacity")?;
    if units == 0 {
        return Ok(None);
    }
    let lost = units.min(5);
    let mut required = lost.saturating_sub(free);
    let mut descending = records.to_vec();
    descending.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    let mut removed_records = Vec::new();
    let mut removed_used = 0_u32;
    for (number, size) in descending {
        if required == 0 {
            break;
        }
        removed_records.push(number);
        removed_used = removed_used
            .checked_add(size)
            .ok_or("structural units overflow")?;
        required = required.saturating_sub(size);
    }
    if required != 0 {
        return Err("insufficient structural records");
    }
    let remaining_units = units - lost;
    let remaining_used = used - removed_used;
    Ok(Some(CollapsePlan {
        lost_units: lost,
        remaining_units,
        removed_records,
        free_units: remaining_units
            .checked_sub(remaining_used)
            .ok_or("records exceed remaining capacity")?,
    }))
}

/// Plan one downsize (CK-541 §3.6): free units first, then the records of the saved `order`, until five units, or all of them, are
/// lost. A record larger than the units still needed is removed whole and its excess capacity stays free.
///
/// Each record is `(number, size_in_units)`. A record the order does not name is never taken, so an order that cannot supply the
/// units is an error.
///
/// # Errors
/// Returns an error for zero-sized or duplicate records, arithmetic overflow, or an order that cannot supply the units.
pub fn plan_downsize(
    units: u32,
    records: &[(u32, u32)],
    order: &[u32],
) -> Result<Option<CollapsePlan>, &'static str> {
    let mut seen = BTreeSet::new();
    let mut used = 0_u32;
    for &(number, size) in records {
        if size == 0 || !seen.insert(number) {
            return Err("invalid structural record");
        }
        used = used.checked_add(size).ok_or("structural units overflow")?;
    }
    let free = units.checked_sub(used).ok_or("records exceed capacity")?;
    if units == 0 {
        return Ok(None);
    }
    let lost = units.min(5);
    let mut required = lost.saturating_sub(free);
    let mut removed_records = Vec::new();
    let mut removed_used = 0_u32;
    for number in order {
        if required == 0 {
            break;
        }
        let Some(&(_, size)) = records.iter().find(|(known, _)| known == number) else {
            continue;
        };
        if removed_records.contains(number) {
            continue;
        }
        removed_records.push(*number);
        removed_used = removed_used
            .checked_add(size)
            .ok_or("structural units overflow")?;
        required = required.saturating_sub(size);
    }
    if required != 0 {
        return Err("insufficient structural records");
    }
    let remaining_units = units - lost;
    let remaining_used = used - removed_used;
    Ok(Some(CollapsePlan {
        lost_units: lost,
        remaining_units,
        removed_records,
        free_units: remaining_units
            .checked_sub(remaining_used)
            .ok_or("records exceed remaining capacity")?,
    }))
}
