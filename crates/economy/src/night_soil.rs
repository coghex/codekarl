//! Night soil that homes make from what they eat (CK-875).

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{
    DataError, PlaceState, PopState, Rules, add_counter_units, largest_remainder, missing_data,
    spoilage::Ages,
};

/// The class of goods that feed a field.
pub(crate) const FERTILIZER: &str = "fertilizer";

/// The good that every home makes from its meals.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MealOutput {
    /// The good made.
    pub good: String,
    /// Calories eaten for one whole unit.
    pub kcal_per_unit: u64,
}

/// Whole units that a home made, and those of them that found no place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Loads {
    pub(crate) made: u64,
    pub(crate) lost: u64,
}

impl Loads {
    fn add(&mut self, other: Self) -> Result<(), DataError> {
        for (total, units) in [(&mut self.made, other.made), (&mut self.lost, other.lost)] {
            *total = total.checked_add(units).ok_or_else(overflow)?;
        }
        Ok(())
    }
}

fn overflow() -> DataError {
    missing_data(
        "meal_output".into(),
        "an amount of food or of people does not fit",
    )
}

/// The good's index and the calories for one unit, or none where homes make nothing from their meals.
#[must_use]
pub fn output(rules: &Rules) -> Option<(usize, u64)> {
    let output = rules.meal_output.as_ref()?;
    let good = rules.goods.iter().position(|good| good.id == output.good)?;
    Some((good, output.kcal_per_unit))
}

/// Adds calories to a home's remainder and takes the whole units out of it.
///
/// # Errors
/// Returns an error for a unit without calories or an overflow.
pub fn whole_units(remainder: &mut u64, kcal: u64, per_unit: u64) -> Result<u64, DataError> {
    let (sum, per_unit) = (
        u128::from(*remainder) + u128::from(kcal),
        u128::from(per_unit),
    );
    let units = sum.checked_div(per_unit).ok_or_else(overflow)?;
    *remainder = u64::try_from(sum % per_unit).map_err(|_| overflow())?;
    u64::try_from(units).map_err(|_| overflow())
}

/// Adds calories to a pop's remainder. The whole loads go to its own store, then by the overflow route, and the rest is lost. The place
/// counts all of them as made.
fn add_kcal(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    kcal: u64,
    (good, per_unit): (usize, u64),
) -> Result<Loads, DataError> {
    let remainder = &mut place.pops[pop].consumption.night_soil_kcal;
    let made = whole_units(remainder, kcal, per_unit)?;
    if made == 0 {
        return Ok(Loads::default());
    }
    add_counter_units(
        &mut place.counters.current.produced,
        rules.goods.len(),
        good,
        made,
        "counters.produced",
    )?;
    let lost = crate::receive_goods(rules, place, pop, good, made, &mut Ages::default())?;
    Ok(Loads { made, lost })
}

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

/// Gives a pop the remainder that people brought from another. Returns the units made and lost, by good.
///
/// # Errors
/// Returns an error for an overflowing amount or invalid stores.
pub(crate) fn arrive(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    kcal: u64,
) -> Result<[Vec<u64>; 2], DataError> {
    let mut rows = [vec![0; rules.goods.len()], vec![0; rules.goods.len()]];
    if kcal > 0 {
        let output = output(rules).ok_or_else(overflow)?;
        let loads = add_kcal(rules, place, pop, kcal, output)?;
        rows[0][output.0] = loads.made;
        rows[1][output.0] = loads.lost;
    }
    Ok(rows)
}

/// A pop's place and slot.
pub(crate) type Slot = (usize, usize);

/// Shares a remainder among the pieces of a pop by their heads, those who stay among them. Equal parts go by place and pop.
///
/// # Errors
/// Returns an error for an overflowing number of heads.
pub(crate) fn shares(
    kcal: u64,
    mut pieces: Vec<(Slot, u64)>,
) -> Result<Vec<(Slot, u64)>, DataError> {
    pieces.sort_unstable();
    let heads: Vec<_> = pieces.iter().map(|&(_, heads)| heads).collect();
    let parts = largest_remainder(kcal, &heads)
        .map_err(|problem| missing_data("movement.night_soil".into(), problem))?;
    Ok(pieces
        .into_iter()
        .map(|(slot, _)| slot)
        .zip(parts)
        .collect())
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
