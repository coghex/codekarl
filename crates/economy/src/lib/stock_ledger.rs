//! Stock totals, receipts and reconciliation between economy passes.

use super::{
    DataError, EconomyState, IndexedParallelIterator, IntoParallelRefIterator,
    IntoParallelRefMutIterator, ParallelIterator, PlaceProductionLedger, PlaceState,
    ProductionLedger, Rules, missing_data,
};

/// Per-place quantities entering and leaving storage.
pub type GoodsMovements = Vec<(Vec<u64>, Vec<u64>)>;

/// The units of each good in the stores of all pops and buildings of a place.
///
/// # Errors
/// Returns an error if saved stocks do not match the goods or a total overflows.
pub fn total_stored_goods(rules: &Rules, place: &PlaceState) -> Result<Vec<u64>, DataError> {
    let mut totals = vec![0_u64; rules.goods.len()];
    for stock in place.pops.iter().map(|pop| pop.stock.as_slice()).chain(
        place
            .buildings
            .iter()
            .map(|building| building.stock.as_slice()),
    ) {
        if stock.len() != totals.len() {
            return Err(missing_data(
                format!("places.{}.stock", place.id),
                "saved stock dimensions do not match goods",
            ));
        }
        for (total, amount) in totals.iter_mut().zip(stock) {
            *total = total
                .checked_add(*amount)
                .ok_or_else(|| missing_data("ledger.stock".to_owned(), "stock total overflow"))?;
        }
    }
    Ok(totals)
}

/// The goods stored in all places, by good.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn total_state_stored_goods(
    rules: &Rules,
    state: &EconomyState,
) -> Result<Vec<u64>, DataError> {
    let mut totals = vec![0_u64; rules.goods.len()];
    for place in &state.places {
        for (total, amount) in totals.iter_mut().zip(total_stored_goods(rules, place)?) {
            *total = total
                .checked_add(amount)
                .ok_or_else(|| missing_data("ledger.stock".to_owned(), "stock total overflow"))?;
        }
    }
    Ok(totals)
}

/// The animals in all places, by species.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn total_state_herds(
    state: &EconomyState,
    species_count: usize,
) -> Result<Vec<u64>, DataError> {
    let mut totals = vec![0_u64; species_count];
    for place in &state.places {
        for (total, amount) in totals.iter_mut().zip(total_herds(place, species_count)?) {
            *total = total
                .checked_add(amount)
                .ok_or_else(|| missing_data("ledger.herds".to_owned(), "herd total overflow"))?;
        }
    }
    Ok(totals)
}

/// The animals of each species in all buildings of a place.
///
/// # Errors
/// Returns an error if saved herds do not match the species or a total overflows.
pub fn total_herds(place: &PlaceState, species_count: usize) -> Result<Vec<u64>, DataError> {
    let mut totals = vec![0_u64; species_count];
    for building in &place.buildings {
        if !building.herds.is_empty() && building.herds.len() != totals.len() {
            return Err(missing_data(
                format!("places.{}.buildings.{}.herds", place.id, building.kind),
                "saved herd dimensions do not match species",
            ));
        }
        for (total, amount) in totals.iter_mut().zip(&building.herds) {
            *total = total
                .checked_add(*amount)
                .ok_or_else(|| missing_data("ledger.herds".to_owned(), "herd total overflow"))?;
        }
    }
    Ok(totals)
}

/// `floor(a * b / c)` exactly, or `None` when `c` is zero or the quotient does not fit `u128`.
/// The product is formed in 256 bits when it does not fit 128, so it cannot overflow or round.
#[must_use]
pub fn mul_div_floor(a: u128, b: u128, c: u128) -> Option<u128> {
    if c == 0 {
        return None;
    }
    if let Some(product) = a.checked_mul(b) {
        return Some(product / c);
    }
    // The 256-bit product as (high, low), from four 64-bit partial products.
    let (a_high, a_low) = (a >> 64, a & u128::from(u64::MAX));
    let (b_high, b_low) = (b >> 64, b & u128::from(u64::MAX));
    let low_low = a_low * b_low;
    let middle_one = a_low * b_high;
    let middle_two = a_high * b_low;
    let (middle, middle_carry) = middle_one.overflowing_add(middle_two);
    let (low, low_carry) = low_low.overflowing_add(middle << 64);
    let high =
        a_high * b_high + (middle >> 64) + (u128::from(middle_carry) << 64) + u128::from(low_carry);
    // The quotient fits 128 bits exactly when the high half is below the divisor.
    if high >= c {
        return None;
    }
    // Binary long division of the 256-bit value by `c`, most significant bit first. The remainder
    // stays below `c`; when doubling it carries out of 128 bits it is certainly above `c`.
    let mut remainder = high;
    let mut quotient = 0_u128;
    for bit in (0..128).rev() {
        let carry = remainder >> 127;
        remainder = (remainder << 1) | ((low >> bit) & 1);
        quotient <<= 1;
        if carry == 1 || remainder >= c {
            remainder = remainder.wrapping_sub(c);
            quotient |= 1;
        }
    }
    Some(quotient)
}

/// Reconcile the measured stock changed by the intervening daily phases and recruitment.
///
/// # Errors
/// Returns an error if the stock does not match the ledger or a total overflows.
pub fn reconcile_intervening_stock(
    rules: &Rules,
    state: &EconomyState,
    ledger: &mut ProductionLedger,
) -> Result<(), DataError> {
    if state.places.len() != ledger.places.len() {
        return Err(missing_data(
            "ledger.places".into(),
            "place dimensions do not match the economy state",
        ));
    }
    let places: Vec<Result<(), DataError>> = state
        .places
        .par_iter()
        .zip(ledger.places.par_iter_mut())
        .map(|(place, entry)| {
            if place.id != entry.place_id {
                return Err(missing_data(
                    "ledger.places".into(),
                    "place order does not match the economy state",
                ));
            }
            let measured = total_stored_goods(rules, place)?;
            for ((closing, change), actual) in entry
                .stock_after
                .iter_mut()
                .zip(&mut entry.intervening_stock_change)
                .zip(measured)
            {
                *change = change
                    .checked_add(i128::from(actual) - i128::from(*closing))
                    .ok_or_else(|| {
                        missing_data("ledger.stock".into(), "intervening stock change overflow")
                    })?;
                *closing = actual;
            }
            Ok(())
        })
        .collect();
    for result in places {
        result?;
    }
    sum_world_stock(ledger)
}

/// Keep the world result equal to the sum of the per-place results at each boundary.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn sum_world_stock(ledger: &mut ProductionLedger) -> Result<(), DataError> {
    ledger.stock_after.fill(0);
    ledger.intervening_stock_change.fill(0);
    ledger.settlement_stock_change.fill(0);
    for place in &ledger.places {
        for (world, part) in ledger.stock_after.iter_mut().zip(&place.stock_after) {
            *world = world.checked_add(*part).ok_or_else(|| {
                missing_data("ledger.stock".into(), "world closing stock overflow")
            })?;
        }
        for (world, part) in ledger
            .intervening_stock_change
            .iter_mut()
            .zip(&place.intervening_stock_change)
        {
            *world = world.checked_add(*part).ok_or_else(|| {
                missing_data("ledger.stock".into(), "world intervening change overflow")
            })?;
        }
        for (world, part) in ledger
            .settlement_stock_change
            .iter_mut()
            .zip(&place.settlement_stock_change)
        {
            *world = world.checked_add(*part).ok_or_else(|| {
                missing_data("ledger.stock".into(), "world settlement change overflow")
            })?;
        }
    }
    Ok(())
}

/// Add the change between two whole-place stock totals to a ledger's closing stock.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn record_stock_change(
    ledger: &mut PlaceProductionLedger,
    before: &[u64],
    after: &[u64],
    what: &str,
) -> Result<(), DataError> {
    for ((closing, settlement), (before, after)) in ledger
        .stock_after
        .iter_mut()
        .zip(&mut ledger.settlement_stock_change)
        .zip(before.iter().zip(after))
    {
        let updated = if after >= before {
            closing.checked_add(after - before).ok_or_else(|| {
                missing_data("ledger.stock".to_owned(), "closing stock total overflow")
            })?
        } else {
            closing.checked_sub(before - after).ok_or_else(|| {
                missing_data(
                    "ledger.stock".to_owned(),
                    match what {
                        "rent" => "rent loss exceeds the closing stock recorded before demography",
                        _ => "late fee exceeds the closing stock recorded before demography",
                    },
                )
            })?
        };
        *settlement = settlement
            .checked_add(i128::from(*after) - i128::from(*before))
            .ok_or_else(|| {
                missing_data("ledger.stock".into(), "settlement stock change overflow")
            })?;
        *closing = updated;
    }
    Ok(())
}
