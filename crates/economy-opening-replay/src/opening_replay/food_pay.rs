//! The food of the workers' pay in the replayed year, on its day, kept until the year ends (CK-685, CK-717, CK-786, CK-796).

use super::{error, food_made::FoodMade};
use crate::{
    DataError, Date, PlaceState,
    food_energy::{FoodHistory, YearFood},
    largest_remainder,
};

/// The year's food by household and calendar month, in kcal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoodPay {
    /// The calendar month, counted from nothing, and whether it is the month's first day.
    day: (usize, bool),
    /// What each household's work earned, wherever it then went.
    earned: Vec<YearFood>,
    /// What the paying buildings' owners gave.
    paid: Vec<YearFood>,
}

fn kcal(units: u64, each: u64) -> Result<u64, DataError> {
    units
        .checked_mul(each)
        .ok_or_else(|| error("historical food pay overflow"))
}

fn grow(total: &mut u64, food: u64) -> Result<(), DataError> {
    *total = total
        .checked_add(food)
        .ok_or_else(|| error("historical food pay overflow"))?;
    Ok(())
}

/// Write food into the month of a day, apart for the month's first day.
fn book(year: &mut YearFood, (month, first): (usize, bool), food: u64) -> Result<(), DataError> {
    if first {
        return grow(&mut year.first[month], food);
    }
    grow(&mut year.other[month], food)?;
    grow(&mut year.so_far, food)
}

impl FoodPay {
    pub(super) fn new(households: usize) -> Self {
        Self {
            day: (0, false),
            earned: vec![YearFood::default(); households],
            paid: vec![YearFood::default(); households],
        }
    }

    /// What is paid from now on is paid on this day.
    pub(super) fn begin_day(&mut self, day: Date) {
        self.day = (usize::from(day.month - 1), day.day == 1);
        if day.day == 1 {
            for year in self.earned.iter_mut().chain(&mut self.paid) {
                year.so_far = 0;
            }
        }
    }

    /// The owners of the paying building give this food, by the exact split play uses. Where nobody owns, nobody is charged.
    pub(super) fn gave(&mut self, owners: &[u64], units: u64, each: u64) -> Result<(), DataError> {
        let food = kcal(units, each)?;
        if owners.iter().all(|&weight| weight == 0) {
            return Ok(());
        }
        let parts = largest_remainder(food, owners).map_err(error)?;
        for (year, part) in self.paid.iter_mut().zip(parts) {
            book(year, self.day, part)?;
        }
        Ok(())
    }

    /// A household's work earned this food, whether or not its home has room for it.
    pub(super) fn earned(&mut self, pop: usize, units: u64, each: u64) -> Result<(), DataError> {
        book(&mut self.earned[pop], self.day, kcal(units, each)?)
    }

    /// Write the year into the households' records: the food each is forecast from its own buildings on the days they made food, and the
    /// workers' pay on the days they had it.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    pub fn write(&self, place: &mut PlaceState, made: &FoodMade) -> Result<(), DataError> {
        let record = |mut year: YearFood, pay: &YearFood| {
            let months = year.first.iter_mut().chain(&mut year.other);
            for (month, &food) in months.zip(pay.first.iter().chain(&pay.other)) {
                grow(month, food)?;
            }
            grow(&mut year.so_far, pay.so_far)?;
            FoodHistory::of_year(&year, made.month())
                .ok_or_else(|| error("historical food month is outside the year"))
        };
        for (index, (pop, (earned, paid))) in place
            .pops
            .iter_mut()
            .zip(self.earned.iter().zip(&self.paid))
            .enumerate()
        {
            let forecast = u64::try_from(pop.consumption.food_history.expected_kcal())
                .map_err(|_| error("historical food forecast exceeds u64"))?;
            pop.consumption.food_history = record(made.spread(index, forecast)?, earned)?;
            pop.consumption.food_out_history = record(made.spread(index, 0)?, paid)?;
        }
        Ok(())
    }
}
