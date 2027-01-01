//! Liquidation payday.

use super::{
    DataError, Date, Employment, PlaceProductionLedger, PlaceState, Rules, add_counter_units,
    building_condition, contracts, herd, herd_maximums, largest_remainder, missing_data,
    receive_pop, resolve_owner_shares, route_pop_surplus_excluding, spoilage, switching, trade,
    workshop_earnings::WorkshopEarnings,
};

#[expect(
    clippy::too_many_arguments,
    reason = "Liquidation delivers one award with its explicit exclusions and ledger."
)]
fn liquidated_goods(
    rules: &Rules,
    place: &mut PlaceState,
    debtor: usize,
    former_owners: &[usize],
    pop: usize,
    good: usize,
    units: u64,
    mut age: spoilage::Ages,
    ledger: &mut PlaceProductionLedger,
) -> Result<(), DataError> {
    let key = u32::try_from(good)
        .map_err(|_| missing_data("liquidation.spoilage".into(), "good index overflow"))?;
    let before = place.pops[pop].stock[good];
    let overflow = receive_pop(rules, &mut place.pops[pop], good, units)?;
    age.transfer(
        &mut place.pops[pop].consumption.stock_spoilage,
        key,
        units,
        units - overflow,
        before,
        1,
    )
    .ok_or_else(|| missing_data("liquidation.spoilage".into(), "invalid recipient age"))?;
    let lost = route_pop_surplus_excluding(
        rules,
        &crate::food_plan::AlmsDay::of(rules, place)?,
        &mut place.pops,
        &mut place.buildings,
        pop,
        good,
        overflow,
        Some(debtor),
        former_owners,
        &mut age,
    )?;
    if lost > 0 {
        place.counters.current.losses = place
            .counters
            .current
            .losses
            .checked_add(lost)
            .ok_or_else(|| missing_data("counters.losses".into(), "loss overflow"))?;
        place.pops[pop].counters.current.losses = place.pops[pop]
            .counters
            .current
            .losses
            .checked_add(lost)
            .ok_or_else(|| missing_data("counters.losses".into(), "loss overflow"))?;
        add_counter_units(
            &mut place.counters.current.lost,
            rules.goods.len(),
            good,
            lost,
            "counters.lost",
        )?;
        ledger.lost[good] = ledger.lost[good]
            .checked_add(lost)
            .ok_or_else(|| missing_data("ledger.loss".into(), "loss overflow"))?;
    }
    Ok(())
}

/// Take from everyone away the place they hold in a building that has lost all its jobs, leaving the rows of people who
/// left unemployed. A flagged row would not do: its people are offered the building's jobs again when they return.
fn release_held_places(trade: &mut trade::PlaceTrade, building: usize) {
    let hands = trade
        .jobs
        .iter_mut()
        .filter_map(|job| job.hands.as_mut())
        .map(|hands| (&mut hands.by_building, &mut hands.rows));
    let groups = trade
        .expeditions
        .iter_mut()
        .flat_map(|trip| &mut trip.groups)
        .map(|group| (&mut group.by_building, &mut group.rows));
    for (by_building, rows) in hands.chain(groups) {
        by_building.retain(|(slot, _)| *slot as usize != building);
        for row in rows {
            if row.building.is_some_and(|slot| slot as usize == building) {
                row.building = None;
                row.job = None;
                row.flagged = 0;
            }
        }
    }
}

#[cfg(test)]
pub(super) fn liquidate_insolvent(
    rules: &Rules,
    place: &mut PlaceState,
    debtor: usize,
    quality: &crate::FarmlandQuality,
    ledger: &mut PlaceProductionLedger,
) -> Result<(), DataError> {
    liquidate_insolvent_with_locks(
        rules,
        place,
        debtor,
        quality,
        ledger,
        Date {
            year: 1,
            month: 1,
            day: 1,
            hour: 12,
        },
        &contracts::PlaceEstateLocks::default(),
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "Liquidation atomically abandons and distributes both goods and herds."
)]
pub(super) fn liquidate_insolvent_with_locks(
    rules: &Rules,
    place: &mut PlaceState,
    debtor: usize,
    quality: &crate::FarmlandQuality,
    ledger: &mut PlaceProductionLedger,
    date: Date,
    locks: &contracts::PlaceEstateLocks,
) -> Result<(), DataError> {
    if place.buildings[debtor].abandoned || place.buildings[debtor].storehouse_accounts.is_some() {
        return Ok(());
    }
    let repair_holds = place.buildings[debtor]
        .condition
        .repair_reserve
        .get(&building_condition::RepairSource::Building)
        .cloned()
        .unwrap_or_default();
    let owners = resolve_owner_shares(place, debtor)?;
    let building = &place.buildings[debtor];
    let debt = building
        .wage_arrears
        .values()
        .try_fold(0_u128, |sum, amount| sum.checked_add(u128::from(*amount)))
        .ok_or_else(|| missing_data("wages.arrears".into(), "debt overflow"))?;
    if debt == 0
        || debt
            <= u128::from(switching::business_value_at(
                rules, place, building, debtor, quality, date,
            )?)
    {
        return Ok(());
    }
    let former_owners = owners
        .iter()
        .enumerate()
        .filter_map(|(i, share)| (*share > 0).then_some(i))
        .collect::<Vec<_>>();
    let weights = (0..place.pops.len())
        .map(|i| {
            u32::try_from(i)
                .ok()
                .and_then(|slot| place.buildings[debtor].wage_arrears.get(&slot).copied())
                .unwrap_or(0)
        })
        .collect::<Vec<_>>();
    let reserved_stock = place.buildings[debtor]
        .stock
        .iter()
        .enumerate()
        .map(|(good, &physical)| {
            let available = locks
                .building_available(
                    debtor,
                    contracts::Resource::Good(u32::try_from(good).map_err(|_| {
                        missing_data("liquidation.estate".into(), "good index overflow")
                    })?),
                    physical,
                )
                .ok_or_else(|| missing_data("liquidation.estate".into(), "invalid stock lock"))?;
            let held = physical - available;
            let reserved = u32::try_from(good)
                .ok()
                .and_then(|key| repair_holds.get(&key))
                .map_or(0, |lot| lot.earmarked_units);
            held.checked_sub(reserved).ok_or_else(|| {
                missing_data(
                    "liquidation.estate".into(),
                    "repair hold exceeds stock lock",
                )
            })
        })
        .collect::<Result<Vec<_>, DataError>>()?;
    let reserved_herds = place.buildings[debtor]
        .herds
        .iter()
        .enumerate()
        .map(|(species, &physical)| {
            let available = locks
                .building_available(
                    debtor,
                    contracts::Resource::Herd(u32::try_from(species).map_err(|_| {
                        missing_data("liquidation.estate".into(), "herd index overflow")
                    })?),
                    physical,
                )
                .ok_or_else(|| missing_data("liquidation.estate".into(), "invalid herd lock"))?;
            Ok(physical - available)
        })
        .collect::<Result<Vec<_>, DataError>>()?;
    // A row left behind would still claim one of the places cleared below, and the next attendance count would fail.
    release_held_places(&mut place.trade, debtor);
    let (stock, herds, mut fleece) = {
        let building = &mut place.buildings[debtor];
        building.abandoned = true;
        building.earnings = WorkshopEarnings::default();
        building.recipe_state.church_light = 0;
        building.condition.repair_intent = None;
        building.condition.repair_reserve.clear();
        building.heir = None;
        building.paused_owners.clear();
        building.wage_arrears.clear();
        building.wage_current.clear();
        building.workers_part = crate::WorkersPart::default();
        for employment in &mut building.employment {
            *employment = Employment::default();
        }
        (
            std::mem::take(&mut building.stock),
            std::mem::take(&mut building.herds),
            std::mem::take(&mut building.recipe_state.fleece),
        )
    };
    let mut stock = stock;
    for (units, &reserved) in stock.iter_mut().zip(&reserved_stock) {
        *units -= reserved;
    }
    let mut herds = herds;
    for (species, (heads, &reserved)) in herds.iter_mut().zip(&reserved_herds).enumerate() {
        if reserved > 0 {
            let name = &rules.herd_species[species].animal;
            if let Some(total) = fleece.get_mut(name) {
                let free_fleece = herd::fleece_share(*total, *heads, *heads - reserved)?;
                let held_fleece = *total - free_fleece;
                *total = free_fleece;
                if held_fleece > 0 {
                    place.buildings[debtor]
                        .recipe_state
                        .fleece
                        .insert(name.clone(), held_fleece);
                }
            }
        }
        *heads -= reserved;
    }
    place.buildings[debtor].stock = reserved_stock;
    place.buildings[debtor].herds = if reserved_herds.is_empty() {
        vec![0; rules.herd_species.len()]
    } else {
        reserved_herds
    };
    for pop in &mut place.pops {
        pop.employment[debtor] = Employment::default();
    }
    for (good, units) in stock.into_iter().enumerate() {
        let key = u32::try_from(good)
            .map_err(|_| missing_data("liquidation.spoilage".into(), "good index overflow"))?;
        let mut remaining = units + place.buildings[debtor].stock[good];
        let awards = largest_remainder(units, &weights)
            .map_err(|error| missing_data("liquidation.split".into(), error))?;
        for (pop, amount) in awards
            .into_iter()
            .enumerate()
            .filter(|(_, amount)| *amount > 0)
        {
            let mut age = spoilage::Ages::default();
            place.buildings[debtor]
                .recipe_state
                .stock_spoilage
                .transfer(&mut age, key, remaining, amount, 0, 1)
                .ok_or_else(|| missing_data("liquidation.spoilage".into(), "invalid source age"))?;
            remaining -= amount;
            liquidated_goods(
                rules,
                place,
                debtor,
                &former_owners,
                pop,
                good,
                amount,
                age,
                ledger,
            )?;
        }
    }
    for (species_index, heads) in herds.into_iter().enumerate() {
        let species_name = &rules.herd_species[species_index].animal;
        let mut remaining_fleece = fleece.remove(species_name).unwrap_or(0);
        let mut remaining_heads = heads;
        let awards = largest_remainder(heads, &weights)
            .map_err(|error| missing_data("liquidation.herd".into(), error))?;
        for (pop, mut amount) in awards.into_iter().enumerate() {
            if amount == 0 {
                continue;
            }
            let mut awarded_fleece = herd::fleece_share(remaining_fleece, remaining_heads, amount)?;
            remaining_fleece -= awarded_fleece;
            remaining_heads -= amount;
            for index in 0..place.buildings.len() {
                if index == debtor {
                    continue;
                }
                let shares = resolve_owner_shares(place, index)?;
                if shares.get(pop).copied().unwrap_or(0) == 0 {
                    continue;
                }
                let maximums = herd_maximums(rules, &place.buildings[index])?;
                let Some(Some(maximum)) = maximums.get(species_index) else {
                    continue;
                };
                let current = *place.buildings[index]
                    .herds
                    .get(species_index)
                    .unwrap_or(&0);
                let accepted = amount.min(maximum.saturating_sub(current));
                let carried = herd::fleece_share(awarded_fleece, amount, accepted)?;
                awarded_fleece -= carried;
                if carried > 0 {
                    let destination = place.buildings[index]
                        .recipe_state
                        .fleece
                        .entry(species_name.clone())
                        .or_default();
                    *destination = destination
                        .checked_add(carried)
                        .ok_or_else(|| missing_data("herds.fleece".into(), "fleece overflow"))?;
                }
                place.buildings[index].herds[species_index] += accepted;
                amount -= accepted;
                if amount == 0 {
                    break;
                }
            }
            if amount == 0 {
                continue;
            }
            ledger.herd_slaughter[species_index] = ledger.herd_slaughter[species_index]
                .checked_add(amount)
                .ok_or_else(|| missing_data("ledger.herds".into(), "slaughter overflow"))?;
            for yield_item in &rules.herd_species[species_index].yields {
                let good = rules
                    .goods
                    .iter()
                    .position(|good| good.id == yield_item.good)
                    .ok_or_else(|| {
                        missing_data(format!("goods.{}", yield_item.good), "missing good")
                    })?;
                let units = amount
                    .checked_mul(yield_item.units)
                    .ok_or_else(|| missing_data("liquidation.yield".into(), "yield overflow"))?;
                ledger.produced[good] =
                    ledger.produced[good].checked_add(units).ok_or_else(|| {
                        missing_data("ledger.production".into(), "production overflow")
                    })?;
                add_counter_units(
                    &mut place.counters.current.produced,
                    rules.goods.len(),
                    good,
                    units,
                    "counters.produced",
                )?;
                liquidated_goods(
                    rules,
                    place,
                    debtor,
                    &former_owners,
                    pop,
                    good,
                    units,
                    spoilage::Ages::default(),
                    ledger,
                )?;
            }
        }
    }
    Ok(())
}
