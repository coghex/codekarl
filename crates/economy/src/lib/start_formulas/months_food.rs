//! What the people of a place can eat of a year's food (CK-715).

use super::{
    DataError, KEEPS_DAYS, MONTH_DAYS, Rules, YEAR_DAYS, missing_data, month_part, spoilage,
};

/// The food a person needs in a year.
pub const YEAR_KCAL: u128 = 2400 * YEAR_DAYS;

/// A year of one food in kcal: by the month for food that is eaten fresh, and in one sum, the last, for food that keeps.
pub type FoodYear = [u128; 13];

/// One food as people can eat it.
pub struct Food {
    /// The good, by its index in the rules.
    pub good: usize,
    /// What a unit feeds, in kcal.
    pub kcal: u128,
    /// The part of a year's units that comes in each month, for food that is eaten fresh.
    months: Option<[(u128, u128); 12]>,
    /// What the people may hold of it, in kcal.
    hold: u128,
}

impl Food {
    /// A year's `units` of the food.
    #[must_use]
    pub fn year(&self, units: u128) -> FoodYear {
        let mut year = [0; 13];
        if let Some(months) = &self.months {
            for (kcal, (part, whole)) in year.iter_mut().zip(months) {
                *kcal = units.saturating_mul(*part) / whole * self.kcal;
            }
        } else {
            year[12] = units.saturating_mul(self.kcal);
        }
        year
    }
}

/// The foods among the goods that `counts` names, for so many people, in the order the count takes them: those that keep and
/// then the fresh ones, each in the order of the goods.
///
/// # Errors
/// Returns an error if a good is not in the rules.
pub fn foods(
    rules: &Rules,
    people: u128,
    counts: impl Fn(usize) -> bool,
) -> Result<Vec<Food>, DataError> {
    let (mut foods, mut fresh) = (Vec::new(), Vec::new());
    for (index, good) in rules.goods.iter().enumerate() {
        if good.kcal == 0 || !counts(index) {
            continue;
        }
        let days = spoilage::keep_days(good.spoil_ppm)
            .ok_or_else(|| missing_data(format!("goods.{}.spoil_ppm", good.id), "invalid rate"))?;
        let is_fresh = days.is_some_and(|days| days < KEEPS_DAYS);
        let kcal = u128::from(good.kcal);
        let food = Food {
            good: index,
            kcal,
            months: is_fresh
                .then(|| std::array::from_fn(|month| month_part(rules, &good.id, month))),
            hold: (u128::from(good.pop_limit_milli).saturating_mul(people) / 1000)
                .saturating_mul(kcal),
        };
        if is_fresh {
            fresh.push(food);
        } else {
            foods.push(food);
        }
    }
    foods.append(&mut fresh);
    Ok(foods)
}

/// What people can still eat in a year, in kcal: of fresh food no more than a month's part of their need, of food that keeps
/// what they may hold, and in all no more than `year`.
pub struct Room {
    months: [u128; 12],
    holds: Vec<u128>,
    year: u128,
}

impl Room {
    /// The room of people who need `need` and have eaten nothing yet, with no end to the year's food in all.
    fn endless(foods: &[Food], need: u128) -> Self {
        Self {
            months: MONTH_DAYS.map(|days| need.saturating_mul(u128::from(days)) / YEAR_DAYS),
            holds: foods.iter().map(|food| food.hold).collect(),
            year: u128::MAX,
        }
    }

    /// The same, up to their need.
    #[must_use]
    pub fn new(foods: &[Food], need: u128) -> Self {
        Self {
            year: need,
            ..Self::endless(foods, need)
        }
    }

    /// Eat of the food at `at` as far as there is room, and return what is eaten.
    pub fn eat(&mut self, at: usize, food: &FoodYear) -> FoodYear {
        let mut eaten = [0; 13];
        let rooms = self.months.iter_mut().chain([&mut self.holds[at]]);
        for ((eaten, kcal), room) in eaten.iter_mut().zip(food).zip(rooms) {
            *eaten = (*kcal).min(*room).min(self.year);
            *room -= *eaten;
            self.year -= *eaten;
        }
        eaten
    }
}

/// What a trial division of a place makes, as far as its people can eat it, and what they need in a year, in kcal.
#[derive(Clone, Copy, Debug)]
pub struct Division {
    /// The food made that its people can eat.
    pub food: u128,
    /// The food they need.
    pub need: u128,
}

impl Division {
    /// Count the food in `made`, a year's units of every good by its index, for people who need `need`: fresh food in the
    /// month it comes and no further than that month's part of the need, and food that keeps as far as they may hold it.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    pub fn of(rules: &Rules, made: &[u128], need: u128) -> Result<Self, DataError> {
        let foods = foods(rules, need / YEAR_KCAL, |good| made[good] > 0)?;
        let mut room = Room::endless(&foods, need);
        let food = foods
            .iter()
            .enumerate()
            .flat_map(|(at, food)| room.eat(at, &food.year(made[food.good])))
            .sum();
        Ok(Self { food, need })
    }

    /// What the food falls short of the need.
    #[must_use]
    pub const fn short(self) -> u128 {
        self.need.saturating_sub(self.food)
    }

    /// Whether the levels that lead from the division `last` to this one are kept: the place makes its need, or both are
    /// short and this one by less.
    #[must_use]
    pub const fn follows(self, last: Self) -> bool {
        self.short() == 0 || self.short() < last.short()
    }
}

#[cfg(test)]
#[path = "months_food_tests.rs"]
mod tests;
