//! The food the households' own buildings made in the replayed year, by month, for their first records (CK-786).

use super::error;
use crate::{
    DataError, Date, PlaceState, Rules, food_energy::YearFood, food_shares, largest_remainder,
};

/// A building households eat from, its owners' shares and the kcal it made.
struct Source {
    building: usize,
    shares: Vec<u64>,
    made: YearFood,
}

/// What was made on each day of the year, kept or not.
pub(super) struct FoodMade {
    /// The last day of the replayed year.
    last: Date,
    /// Each food and its kcal a unit.
    foods: Vec<(usize, u64)>,
    sources: Vec<Source>,
}

fn overflow() -> DataError {
    error("historical food make overflow")
}

impl FoodMade {
    pub(super) fn new(rules: &Rules, place: &PlaceState, last: Date) -> Result<Self, DataError> {
        let foods = rules.goods.iter().enumerate();
        Ok(Self {
            last,
            foods: foods
                .filter(|(_, good)| good.kcal > 0)
                .map(|(index, good)| (index, good.kcal))
                .collect(),
            sources: food_shares(place)?
                .into_iter()
                .map(|(building, shares)| Source {
                    building,
                    shares,
                    made: YearFood::default(),
                })
                .collect(),
        })
    }

    /// The calendar month in which the year ends, 1 to 12.
    pub(super) fn month(&self) -> u8 {
        self.last.month
    }

    /// Count what each building made on a day, by building and good.
    pub(super) fn day(&mut self, day: Date, made: &[Vec<u64>]) -> Result<(), DataError> {
        let month = usize::from(day.month - 1);
        let in_progress = (day.year, day.month) == (self.last.year, self.last.month);
        for source in &mut self.sources {
            let units = &made[source.building];
            let kcal = self.foods.iter().try_fold(0_u64, |sum, &(good, each)| {
                sum.checked_add(units[good].checked_mul(each)?)
            });
            let kcal = kcal.ok_or_else(overflow)?;
            let part = if day.day == 1 {
                &mut source.made.first[month]
            } else {
                &mut source.made.other[month]
            };
            *part = part.checked_add(kcal).ok_or_else(overflow)?;
            if in_progress && day.day > 1 {
                // It is part of the month's other days, which did not overflow.
                source.made.so_far += kcal;
            }
        }
        Ok(())
    }

    /// Spread a year's food of a household over the days its buildings made food on, by its shares. A household whose buildings made
    /// none gets a twelfth in each month, by the month's days.
    pub(super) fn spread(&self, pop: usize, kcal: u64) -> Result<YearFood, DataError> {
        if kcal == 0 {
            return Ok(YearFood::default());
        }
        let mut weights = vec![0_u64; 24];
        let mut so_far = 0_u64;
        for source in &self.sources {
            let share = source.shares[pop];
            let grow = |weight: &mut u64, made: u64| {
                *weight = made
                    .checked_mul(share)
                    .and_then(|part| weight.checked_add(part))
                    .ok_or_else(overflow)?;
                Ok::<_, DataError>(())
            };
            for (weight, &made) in weights
                .iter_mut()
                .zip(source.made.first.iter().chain(&source.made.other))
            {
                grow(weight, made)?;
            }
            grow(&mut so_far, source.made.so_far)?;
        }
        let now = usize::from(self.last.month - 1);
        if weights.iter().all(|&weight| weight == 0) {
            return self.by_days(kcal, now);
        }
        let parts = largest_remainder(kcal, &weights).map_err(error)?;
        let mut year = YearFood::default();
        year.first.copy_from_slice(&parts[..12]);
        year.other.copy_from_slice(&parts[12..]);
        let split = [so_far, weights[12 + now] - so_far];
        year.so_far = largest_remainder(year.other[now], &split).map_err(error)?[0];
        Ok(year)
    }

    /// A twelfth in each month, by its days. What twelve does not divide goes to the month in progress and those after it.
    fn by_days(&self, kcal: u64, now: usize) -> Result<YearFood, DataError> {
        let mut year = YearFood::default();
        let left = usize::try_from(kcal % 12).map_err(|_| overflow())?;
        for after in 0..12 {
            let month = (now + after) % 12;
            // The months after the last one are the year before's.
            let calendar_year = self.last.year - u16::from(month > now);
            let number = u8::try_from(month + 1).map_err(|_| overflow())?;
            let days = super::calendar::month_days(calendar_year, number);
            let twelfth = kcal / 12 + u64::from(after < left);
            let parts = largest_remainder(twelfth, &[1, u64::from(days - 1)]).map_err(error)?;
            (year.first[month], year.other[month]) = (parts[0], parts[1]);
            if after == 0 {
                let gone = u64::from(self.last.day - 1);
                let split = [gone, u64::from(days - 1) - gone];
                year.so_far = largest_remainder(parts[1], &split).map_err(error)?[0];
            }
        }
        Ok(year)
    }
}
