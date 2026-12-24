//! The food of the workers' pay in the replayed year, kept until the year ends (CK-685, CK-717).

use super::error;
use crate::{DataError, PlaceState, food_energy::FoodHistory, largest_remainder};

/// The year's food by household, in kcal.
pub(super) struct FoodPay {
    /// What each household's work earned, wherever it then went.
    earned: Vec<u128>,
    /// What the paying buildings' owners gave.
    paid: Vec<u128>,
}

fn kcal(units: u64, each: u64) -> Result<u64, DataError> {
    units
        .checked_mul(each)
        .ok_or_else(|| error("historical food pay overflow"))
}

fn grow(total: &mut u128, food: u64) -> Result<(), DataError> {
    *total = total
        .checked_add(u128::from(food))
        .ok_or_else(|| error("historical food pay overflow"))?;
    Ok(())
}

impl FoodPay {
    pub(super) fn new(households: usize) -> Self {
        Self {
            earned: vec![0; households],
            paid: vec![0; households],
        }
    }

    /// The owners of the paying building give this food, by the exact split play uses. Where nobody owns, nobody is charged.
    pub(super) fn gave(&mut self, owners: &[u64], units: u64, each: u64) -> Result<(), DataError> {
        let food = kcal(units, each)?;
        if owners.iter().all(|&weight| weight == 0) {
            return Ok(());
        }
        let parts = largest_remainder(food, owners).map_err(error)?;
        for (total, part) in self.paid.iter_mut().zip(parts) {
            grow(total, part)?;
        }
        Ok(())
    }

    /// A household's work earned this food, whether or not its home has room for it.
    pub(super) fn earned(&mut self, pop: usize, units: u64, each: u64) -> Result<(), DataError> {
        grow(&mut self.earned[pop], kcal(units, each)?)
    }

    /// Add the year to what each household starts by expecting, a twelfth in each month.
    pub(super) fn write(&self, place: &mut PlaceState) -> Result<(), DataError> {
        let write = |history: &mut FoodHistory, year: u128| {
            if history.add_past_year(year) {
                Ok(())
            } else {
                Err(error("historical food pay does not fit a year"))
            }
        };
        for (pop, (&earned, &paid)) in place
            .pops
            .iter_mut()
            .zip(self.earned.iter().zip(&self.paid))
        {
            write(&mut pop.consumption.food_history, earned)?;
            write(&mut pop.consumption.food_out_history, paid)?;
        }
        Ok(())
    }
}
