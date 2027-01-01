//! Daily production ledger aggregation.

use super::DataError;

/// Add one daily production phase to the enclosing place and world totals.
/// Each quantity is checked before it is exposed through the daily result.
///
/// # Errors
/// Returns an error if the dimensions do not match or a total overflows.
pub fn add_production(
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
///
/// # Errors
/// Returns an error if a total overflows.
pub fn production_snapshots(world: &mut crate::ProductionLedger) -> Result<(), DataError> {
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
