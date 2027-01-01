//! Monthly structural settlement and daily production ledger aggregation.

use super::{DataError, Rules};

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
    crate::switching::settle_place_structural_upkeep(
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
        let units =
            crate::building_condition::standing_units(definition, building).map_err(|_| fail())?;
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
    crate::building_condition::remove_expired_ruins(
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

/// Add one daily production phase to the enclosing place and world totals.
/// Each quantity is checked before it is exposed through the daily result.
pub(crate) fn add_production(
    world: &mut crate::ProductionLedger,
    index: usize,
    phase: &crate::PlaceProductionLedger,
) -> Result<(), DataError> {
    fn add(dst: &mut [u64], src: &[u64]) -> Option<()> {
        if dst.len() != src.len() {
            return None;
        }
        for (total, amount) in dst.iter_mut().zip(src) {
            *total = total.checked_add(*amount)?;
        }
        Some(())
    }
    let fail = || {
        crate::missing_data(
            "ledger.production".into(),
            "daily total overflow or dimension mismatch",
        )
    };
    let place = world.places.get_mut(index).ok_or_else(fail)?;
    if place.place_id != phase.place_id {
        return Err(fail());
    }
    for (global, local, values) in [
        (&mut world.produced, &mut place.produced, &phase.produced),
        (
            &mut world.recipe_inputs_opened,
            &mut place.recipe_inputs_opened,
            &phase.recipe_inputs_opened,
        ),
        (
            &mut world.feed_opened,
            &mut place.feed_opened,
            &phase.feed_opened,
        ),
        (&mut world.lost, &mut place.lost, &phase.lost),
        (
            &mut world.herd_births,
            &mut place.herd_births,
            &phase.herd_births,
        ),
        (
            &mut world.herd_deaths,
            &mut place.herd_deaths,
            &phase.herd_deaths,
        ),
        (
            &mut world.herd_starved,
            &mut place.herd_starved,
            &phase.herd_starved,
        ),
        (
            &mut world.held_starved,
            &mut place.held_starved,
            &phase.held_starved,
        ),
        (
            &mut world.herd_slaughter,
            &mut place.herd_slaughter,
            &phase.herd_slaughter,
        ),
        (
            &mut world.herd_arrivals,
            &mut place.herd_arrivals,
            &phase.herd_arrivals,
        ),
    ] {
        add(global, values).ok_or_else(fail)?;
        add(local, values).ok_or_else(fail)?;
    }
    place.stock_after.clone_from(&phase.stock_after);
    place.production_stock_after.clone_from(&phase.stock_after);
    place.herds_after.clone_from(&phase.herds_after);
    Ok(())
}

/// Rebuild aggregate snapshots from the place ledgers after daily production.
pub(crate) fn production_snapshots(world: &mut crate::ProductionLedger) -> Result<(), DataError> {
    let fail = || {
        crate::missing_data(
            "ledger.production".into(),
            "snapshot overflow or dimension mismatch",
        )
    };
    world.stock_before.fill(0);
    world.stock_after.fill(0);
    world.production_stock_after.fill(0);
    world.herds_before.fill(0);
    world.herds_after.fill(0);
    for place in &mut world.places {
        place.production_stock_after.clone_from(&place.stock_after);
        for (total, values) in [
            (&mut world.stock_before, &place.stock_before),
            (&mut world.stock_after, &place.stock_after),
            (
                &mut world.production_stock_after,
                &place.production_stock_after,
            ),
            (&mut world.herds_before, &place.herds_before),
            (&mut world.herds_after, &place.herds_after),
        ] {
            if total.len() != values.len() {
                return Err(fail());
            }
            for (sum, value) in total.iter_mut().zip(values) {
                *sum = sum.checked_add(*value).ok_or_else(fail)?;
            }
        }
    }
    Ok(())
}
