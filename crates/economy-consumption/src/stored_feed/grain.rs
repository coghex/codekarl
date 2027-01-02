//! The grain that animals may have: what no home needs for its people, now or later (CK-894).

use std::collections::{BTreeMap, BTreeSet};

use super::{Table, fail};
use crate::{
    DataError, PlaceState, Rules,
    food_plan::{GrainPlace, GrainSource},
    largest_remainder,
    ownership_shares::{may_leave, single_owner_index},
};

/// What a home's plan leaves free of its grain, by where it lies.
type Plan = BTreeMap<GrainSource, u64>;

/// The free grain of the pops with hungry animals, by where it lies. `theirs` has the groups that each pop may feed.
pub(super) fn free_grain(
    rules: &Rules,
    place: &PlaceState,
    prices: &[u64],
    table: &Table,
    theirs: &[Vec<usize>],
    owners: &[(Vec<u64>, bool)],
) -> Result<Plan, DataError> {
    let mut free = Plan::new();
    let grain = table
        .goods()
        .filter(|&good| rules.goods[good].is_unmilled());
    let grain = grain.collect::<BTreeSet<_>>();
    let some = |stock: &[u64]| grain.iter().any(|&good| stock[good] > 0);
    let stocks = place.buildings.iter().map(|building| &building.stock);
    let mut stocks = stocks.chain(place.pops.iter().map(|pop| &pop.stock));
    if grain.is_empty() || !stocks.any(|stock| some(stock)) {
        return Ok(free);
    }
    let lots = crate::food_lots::divide_lots(rules, place, prices)?;
    let plan = |pop: usize| -> Result<Option<Plan>, DataError> {
        // Flour may have been promised to a home that nobody eats in today.
        let Some(plan) = crate::food_plan::home::plan_of_all(rules, place, pop, Some(&lots), None)?
        else {
            return Ok(None);
        };
        let rows = crate::food_plan::home::grain_of(&plan)?.into_iter();
        Ok(Some(rows.map(|row| (row.source, row.free)).collect()))
    };
    let mut plans = BTreeMap::<usize, Option<Plan>>::new();
    let mut joint = BTreeMap::<(usize, usize), Vec<(usize, u64)>>::new();
    for pop in (0..theirs.len()).filter(|&pop| !theirs[pop].is_empty()) {
        let plan = plans.entry(pop).or_insert(plan(pop)?);
        for (&source, &units) in plan.iter().flatten() {
            if units == 0 || !grain.contains(&source.good) {
                continue;
            }
            free.insert(source, units);
            if let GrainPlace::Share(building) = source.at
                && single_owner_index(&owners[building].0).is_none()
            {
                let rows = joint.entry((building, source.good)).or_default();
                rows.push((pop, units));
            }
        }
    }
    // The next day divides a joint stock anew. None of it is opened that an owner would then lack of what it needs of its part today.
    for ((building, good), rows) in joint {
        let at = GrainPlace::Share(building);
        let shares = &owners[building].0;
        let mut needs = Vec::new();
        for (pop, _) in shares.iter().enumerate().filter(|(_, share)| **share > 0) {
            let lot = lots.of(building, pop, good);
            if lot == 0 {
                continue;
            }
            let plan = match plans.entry(pop) {
                std::collections::btree_map::Entry::Occupied(plan) => plan.into_mut(),
                std::collections::btree_map::Entry::Vacant(new) => new.insert(plan(pop)?),
            };
            let source = GrainSource { pop, at, good };
            let free = plan.as_ref().and_then(|plan| plan.get(&source));
            let need = lot.saturating_sub(free.copied().unwrap_or(lot));
            if need > 0 {
                needs.push((pop, need));
            }
        }
        let units = rows.iter().map(|row| row.1).collect::<Vec<_>>();
        let wanted = units.iter().sum::<u64>();
        let there = lots.free(building, good).ok_or_else(fail)?;
        let open = may_leave(there, shares, &needs, wanted)?;
        if open < wanted {
            let parts = largest_remainder(open, &units).map_err(|_| fail())?;
            for ((pop, _), part) in rows.into_iter().zip(parts) {
                free.insert(GrainSource { pop, at, good }, part);
            }
        }
    }
    Ok(free)
}
