//! The load of night soil that the meals of a pop have begun, when its people part.

use crate::core_errors::DataError;
use crate::math::largest_remainder;
use crate::rules_data::{Rules, missing_data};
use serde::Deserialize;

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
pub struct Loads {
    /// Whole units made.
    pub made: u64,
    /// Those of them that found no place.
    pub lost: u64,
}

impl Loads {
    /// Adds other units to these.
    ///
    /// # Errors
    /// Returns an error if the sum does not fit.
    pub fn add(&mut self, other: Self) -> Result<(), DataError> {
        for (total, units) in [(&mut self.made, other.made), (&mut self.lost, other.lost)] {
            *total = total.checked_add(units).ok_or_else(overflow)?;
        }
        Ok(())
    }
}

/// The error of an amount of food or of people that does not fit.
#[must_use]
pub fn overflow() -> DataError {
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

/// A pop's place and slot.
pub(crate) type Slot = (usize, usize);

/// Shares a remainder among the pieces of a pop by their heads, those who stay among them. Equal parts go by place and pop.
///
/// # Errors
/// Returns an error for an overflowing number of heads.
pub fn shares(kcal: u64, mut pieces: Vec<(Slot, u64)>) -> Result<Vec<(Slot, u64)>, DataError> {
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
