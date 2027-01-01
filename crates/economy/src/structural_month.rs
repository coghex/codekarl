//! The monthly settlement of a place's repairs, upkeep and condition, and the removal of its old ruins.

use crate::{
    DataError, Rules,
    building_condition::{ruin_has_away_reference, standing_units},
};

/// One place's monthly condition transition and its named payday boundary.
pub struct StructuralMonth {
    /// Whole-stock and herd entries from maintenance and collapse.
    pub ledger: crate::PlaceProductionLedger,
    /// Named repair, upkeep and collapse stock movements.
    pub segment: crate::daily_ledger::Segment,
}

/// Settle one place's monthly repair, upkeep, condition and next repair reserve.
///
/// # Errors
/// Leaves the place and contract book unchanged on invalid or inconsistent input.
#[expect(
    clippy::too_many_lines,
    reason = "The monthly place transition preserves the ordered economy and estate inputs."
)]
pub fn structural_month(
    rules: &Rules,
    place: &mut crate::PlaceState,
    book: &mut crate::contracts::ContractBook,
    date: ck_sim::Date,
    prices: &[u64],
    quality: &crate::FarmlandQuality,
    seed: u64,
) -> Result<StructuralMonth, DataError> {
    let fail = || crate::missing_data("building.month".into(), "invalid structural transition");
    if date.day != 1 {
        return Err(fail());
    }
    let mut staged = place.clone();
    let mut staged_book = book.clone();
    let mut ledger =
        crate::PlaceProductionLedger::new(&staged.id, rules.goods.len(), rules.herd_species.len());
    ledger.stock_before = crate::total_stored_goods(rules, &staged)?;
    ledger.herds_before = crate::total_herds(&staged, rules.herd_species.len())?;
    let mut repair = vec![0_u64; rules.goods.len()];
    for index in 0..staged.buildings.len() {
        if staged.buildings[index]
            .condition
            .repair_intent
            .as_ref()
            .and_then(|intent| intent.plan.as_ref())
            .is_some()
        {
            let opened = crate::building_condition::commit_repair_building(
                rules,
                &mut staged,
                &staged_book,
                index,
            )?;
            for (total, amount) in repair.iter_mut().zip(opened) {
                *total = total.checked_add(amount).ok_or_else(fail)?;
            }
        }
    }
    for building in &mut staged.buildings {
        crate::building_condition::decay_ruins(
            &mut building.condition.ruins,
            date.year,
            date.month,
        )
        .map_err(|_| fail())?;
        building
            .condition
            .production_value
            .begin_day(date)
            .map_err(|_| fail())?;
    }
    let prepared = crate::building_condition::prepare_place_structural_upkeep(
        rules,
        &mut staged,
        &staged_book,
        prices,
    )?;
    crate::structural_losses::settle_place_structural_upkeep(
        rules,
        &mut staged,
        date,
        prices,
        quality,
        &mut ledger,
        seed,
        &mut staged_book,
        &prepared.outcomes,
    )?;
    let zero = vec![0; rules.goods.len()];
    for index in 0..staged.buildings.len() {
        let building = &staged.buildings[index];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(fail)?;
        let units = standing_units(definition, building).map_err(|_| fail())?;
        let filled = crate::building_condition::has_filled_producer(rules, building)?;
        if !filled && !building.abandoned && units != 0 {
            continue;
        }
        let intent = crate::building_condition::refresh_repair_intent(
            rules,
            &mut staged.buildings[index],
            prices,
            date,
        )?;
        if intent && filled {
            crate::building_condition::plan_repair_from_classes(
                rules,
                &mut staged,
                &staged_book,
                index,
                prices,
                &zero,
                &zero,
            )?;
        }
    }
    remove_expired_ruins(
        rules,
        &mut staged,
        &mut staged_book,
        date,
        prices,
        quality,
        seed,
    )?;
    ledger.stock_after = crate::total_stored_goods(rules, &staged)?;
    ledger.herds_after = crate::total_herds(&staged, rules.herd_species.len())?;
    for ((total, &a), &b) in ledger
        .recipe_inputs_opened
        .iter_mut()
        .zip(&repair)
        .zip(&prepared.opened)
    {
        *total = a.checked_add(b).ok_or_else(fail)?;
    }
    let segment = crate::daily_ledger::payday_structural(
        ledger.stock_before.clone(),
        ledger.stock_after.clone(),
        repair,
        prepared.opened,
        ledger.produced.clone(),
        ledger.lost.clone(),
    )
    .ok_or_else(fail)?;
    *place = staged;
    *book = staged_book;
    Ok(StructuralMonth { ledger, segment })
}

/// Release returned hands and remove empty, expired ruins at the monthly pass.
/// All saved and live building slots are shifted together; opened pantry losses
/// are kept separately from the whole-stock ledger.
///
/// # Errors
/// Leaves the place and contract book unchanged for invalid employment, holds or inventory.
#[expect(
    clippy::too_many_lines,
    reason = "A removed slot must update each saved reference atomically."
)]
pub fn remove_expired_ruins(
    rules: &Rules,
    place: &mut crate::PlaceState,
    book: &mut crate::contracts::ContractBook,
    date: ck_sim::Date,
    prices: &[u64],
    quality: &crate::FarmlandQuality,
    seed: u64,
) -> Result<(), DataError> {
    let fail = || crate::missing_data("building.ruin".into(), "invalid ruins removal");
    if !place
        .buildings
        .iter()
        .any(|building| building.condition.ruins_only)
    {
        return Ok(());
    }
    let mut staged = place.clone();
    let mut staged_book = book.clone();
    for index in (0..staged.buildings.len()).rev() {
        let building = &staged.buildings[index];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(fail)?;
        if !building.condition.ruins_only
            || standing_units(definition, building).map_err(|_| fail())? != 0
        {
            continue;
        }
        crate::structural_losses::release_ruin_employment(
            rules,
            &mut staged,
            index,
            date,
            prices,
            quality,
            seed,
        )?;
        let building = &staged.buildings[index];
        let slot = u32::try_from(index).map_err(|_| fail())?;
        if !building.condition.ruins.is_empty()
            || building.stock.iter().any(|&units| units != 0)
            || building.herds.iter().any(|&heads| heads != 0)
            || ruin_has_away_reference(&staged.trade, slot)
        {
            continue;
        }
        if building.employment.iter().any(|row| row.workers != 0)
            || staged
                .pops
                .iter()
                .any(|pop| pop.employment.len() != staged.buildings.len())
        {
            return Err(fail());
        }
        for hold in staged_book
            .estates
            .values()
            .filter(|hold| hold.place == staged.id)
        {
            if hold
                .buildings
                .get(&slot)
                .is_some_and(|resources| resources.values().any(|&n| n != 0))
                || hold
                    .building_made
                    .get(&slot)
                    .is_some_and(|goods| goods.values().any(|&n| n != 0))
                || hold
                    .accounts
                    .get(&slot)
                    .is_some_and(|goods| goods.values().any(|&n| n != 0))
            {
                return Err(fail());
            }
        }
        for (good, &amount) in &building.recipe_state.pantry_milli {
            let total = staged
                .counters
                .current
                .ruin_removed_milli
                .entry(good.clone())
                .or_default();
            *total = total.checked_add(amount).ok_or_else(fail)?;
        }
        if building.storehouse_accounts.is_some() {
            if building.fee_pending.len() != rules.goods.len() {
                return Err(fail());
            }
            for (good, &units) in rules.goods.iter().zip(&building.fee_pending) {
                if units == 0 {
                    continue;
                }
                let amount = units.checked_mul(1_000).ok_or_else(fail)?;
                let total = staged
                    .counters
                    .current
                    .ruin_removed_milli
                    .entry(good.id.clone())
                    .or_default();
                *total = total.checked_add(amount).ok_or_else(fail)?;
            }
        }
        for hold in staged_book
            .estates
            .values_mut()
            .filter(|hold| hold.place == staged.id)
        {
            shift_slot_map(&mut hold.owner_shares, slot);
            shift_slot_map(&mut hold.buildings, slot);
            shift_slot_map(&mut hold.building_made, slot);
            shift_slot_map(&mut hold.accounts, slot);
        }
        for pop in &mut staged.pops {
            pop.employment.remove(index);
            for allocation in &mut pop.employment_allocations {
                allocation.remove_building_slot(slot);
            }
        }
        let shift_rows = |by_building: &mut Vec<(u32, u64)>,
                          rows: &mut Vec<crate::away::AwayRow>| {
            by_building.retain(|(building, _)| *building != slot);
            for (building, _) in by_building {
                if *building > slot {
                    *building -= 1;
                }
            }
            rows.retain(|row| row.building != Some(slot));
            for row in rows {
                if let Some(building) = &mut row.building
                    && *building > slot
                {
                    *building -= 1;
                }
            }
        };
        for hands in staged
            .trade
            .jobs
            .iter_mut()
            .filter_map(|job| job.hands.as_mut())
        {
            shift_rows(&mut hands.by_building, &mut hands.rows);
        }
        for group in staged
            .trade
            .expeditions
            .iter_mut()
            .flat_map(|expedition| &mut expedition.groups)
        {
            shift_rows(&mut group.by_building, &mut group.rows);
        }
        staged.trade.days_away = std::mem::take(&mut staged.trade.days_away)
            .into_iter()
            .filter_map(|((building, pop), value)| {
                (building != slot).then_some(((building - u32::from(building > slot), pop), value))
            })
            .collect();
        staged.trade.sick_days_millionths = std::mem::take(&mut staged.trade.sick_days_millionths)
            .into_iter()
            .filter_map(|((building, pop), value)| {
                (building != slot).then_some(((building - u32::from(building > slot), pop), value))
            })
            .collect();
        staged.trade.worked_days_millionths =
            std::mem::take(&mut staged.trade.worked_days_millionths)
                .into_iter()
                .filter_map(|((building, pop, job), value)| {
                    (building != slot)
                        .then_some(((building - u32::from(building > slot), pop, job), value))
                })
                .collect();
        if let Some(orders) = &mut staged.last_market_orders {
            orders.status_rows.retain(|row| row.building != index);
            for row in &mut orders.status_rows {
                if row.building > index {
                    row.building -= 1;
                }
            }
        }
        staged.buildings.remove(index);
        staged.supply_cache = crate::supply::Cache::default();
    }
    *place = staged;
    *book = staged_book;
    Ok(())
}

fn shift_slot_map<T>(map: &mut std::collections::BTreeMap<u32, T>, removed: u32) {
    *map = std::mem::take(map)
        .into_iter()
        .filter_map(|(index, value)| {
            (index != removed).then_some((index - u32::from(index > removed), value))
        })
        .collect();
}
