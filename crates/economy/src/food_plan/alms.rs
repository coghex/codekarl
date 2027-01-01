//! Who may take alms where grain must be milled before it is eaten (CK-894).

use super::HomePlan;
use crate::{DataError, PlaceState, Rules, missing_data};

/// The days that a home must be able to eat in full not to need alms.
const DAYS: u64 = 60;

/// What is known of the days ahead while a surplus finds its way through a place.
#[derive(Clone, Debug, Default)]
pub enum AlmsDay {
    /// Only the food that a home holds counts. So it is where no grain must be milled, and in the year before the start, whose homes have no
    /// records to look ahead with.
    #[default]
    Held,
    /// The food on its way counts from the day on which it comes: by home, the kcal that it must hold today not to miss a meal. None for a
    /// home that nobody eats in.
    Dated(Vec<Option<u128>>),
}

impl AlmsDay {
    /// What the food plans of a place tell of the days ahead, where its grain must be milled.
    ///
    /// # Errors
    /// Returns an error if a home's food cannot be reckoned.
    pub fn of(rules: &Rules, place: &PlaceState) -> Result<Self, DataError> {
        if !rules.milling_active() {
            return Ok(Self::Held);
        }
        let lines = (0..place.pops.len()).map(|pop| {
            let plan = HomePlan::of(rules, place, pop, None, None)?;
            plan.map(|plan| plan.line(DAYS)).transpose()
        });
        Ok(Self::Dated(lines.collect::<Result<_, _>>()?))
    }

    /// Whether a home with this much food ready and this daily burn lacks a meal of the coming sixty days.
    pub(crate) fn in_need(&self, index: usize, food: u128, burn: u128) -> Result<bool, DataError> {
        let held = food / burn < u128::from(DAYS);
        let Self::Dated(lines) = self else {
            return Ok(held);
        };
        let line = lines
            .get(index)
            .ok_or_else(|| missing_data("alms.food".into(), "invalid food ahead"))?;
        Ok(line.map_or(held, |line| food < line))
    }
}
