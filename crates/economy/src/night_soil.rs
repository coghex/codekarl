//! Night soil that homes make from what they eat (CK-875).

use std::collections::BTreeMap;

pub(crate) use crate::ledger_ops::night_soil::FERTILIZER;
pub(crate) use crate::ledger_ops::night_soil::Loads;
pub use crate::ledger_ops::night_soil::MealOutput;
pub(crate) use crate::ledger_ops::night_soil::Slot;
use crate::ledger_ops::night_soil::add_kcal;
pub(crate) use crate::ledger_ops::night_soil::arrive;
pub use crate::ledger_ops::night_soil::output;
use crate::ledger_ops::night_soil::overflow;
pub(crate) use crate::ledger_ops::night_soil::shares;
pub use crate::ledger_ops::night_soil::whole_units;
use crate::{DataError, PlaceState, PopState, Rules};

/// Settles what each home of a place ate today, once all its meals are final.
///
/// # Errors
/// Returns an error for an overflowing amount or invalid stores.
pub(crate) fn settle_day(
    rules: &Rules,
    place: &mut PlaceState,
) -> Result<Option<(usize, Loads)>, DataError> {
    let Some(output) = output(rules) else {
        return Ok(None);
    };
    let mut loads = Loads::default();
    for pop in 0..place.pops.len() {
        let eaten = place.pops[pop].consumption.last_food_eaten;
        loads.add(add_kcal(rules, place, pop, eaten, output)?)?;
    }
    Ok(Some((output.0, loads)))
}

/// The remainders that people bring to other pops in one step of moves, by the pop they join.
#[derive(Default)]
pub(crate) struct Brought(pub(crate) BTreeMap<Slot, u64>);

impl Brought {
    /// Shares what a pop held before the step among all its people: those who stay keep theirs.
    ///
    /// # Errors
    /// Returns an error if more people arrive than the pop had.
    pub(crate) fn share(
        &mut self,
        places: &mut [PlaceState],
        source: Slot,
        original: &PopState,
        arrivals: &[(Slot, u64)],
    ) -> Result<(), DataError> {
        let kcal = original.consumption.night_soil_kcal;
        if kcal == 0 {
            return Ok(());
        }
        let people = original.workers.checked_add(original.dependents);
        let staying = arrivals
            .iter()
            .try_fold(people.ok_or_else(overflow)?, |left, row| {
                left.checked_sub(row.1).ok_or_else(overflow)
            })?;
        let mut pieces = arrivals.to_vec();
        pieces.push((source, staying));
        for (slot, kcal) in shares(kcal, pieces)? {
            if slot == source {
                places[slot.0].pops[slot.1].consumption.night_soil_kcal = kcal;
            } else {
                let total = self.0.entry(slot).or_default();
                *total = total.checked_add(kcal).ok_or_else(overflow)?;
            }
        }
        Ok(())
    }
}

/// Whether a saved remainder is less than a whole unit, and nothing where homes make nothing.
pub(crate) fn valid_remainder(rules: &Rules, pop: &PopState) -> bool {
    let kcal = pop.consumption.night_soil_kcal;
    rules
        .meal_output
        .as_ref()
        .map_or(kcal == 0, |output| kcal < output.kcal_per_unit)
}

/// Checks the class and the good that homes make.
///
/// # Errors
/// Names the entry at fault and what is wrong with it.
pub(crate) fn validate(rules: &Rules) -> Result<(), (String, String)> {
    let supplies = |good: &&crate::Good| good.tags.iter().any(|tag| tag == FERTILIZER);
    for good in rules.goods.iter().filter(supplies) {
        if good
            .supplies
            .get(FERTILIZER)
            .is_none_or(|&supply| supply == 0)
        {
            return Err((
                format!("goods.{}.supplies.{FERTILIZER}", good.id),
                "must be positive".into(),
            ));
        }
    }
    let Some(made) = &rules.meal_output else {
        return Ok(());
    };
    let wrong = |field: &str, problem: &str| Err((format!("meal_output.{field}"), problem.into()));
    if made.kcal_per_unit == 0 {
        return wrong("kcal_per_unit", "must be positive");
    }
    let Some(good) = rules.goods.iter().find(|good| good.id == made.good) else {
        return wrong("good", "unknown good");
    };
    if good.kcal > 0 || good.category_supplied("fuel", 1) > 0 {
        return wrong("good", "must be neither food nor fuel");
    }
    if good.category_supplied(FERTILIZER, 1) == 0 {
        return wrong("good", "must be a fertilizer");
    }
    match crate::manure::other_source(rules, &made.good) {
        Some(entry) => Err((entry, format!("a second source of {}", made.good))),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests;
