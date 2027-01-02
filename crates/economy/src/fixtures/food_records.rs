//! A home's record of a year's food, in days of its burn (CK-786, CK-925).

use crate::food_energy::{FoodHistory, YearFood};

/// A day of a household's burn, in kcal.
pub const DAY: u64 = 1_000;

/// A record in this month whose year brought these days of burn, by month, on the first days and on the other days. `so_far` of the
/// month in progress have come on its other days.
pub fn record(month: u8, first: [u64; 12], other: [u64; 12], so_far: u64) -> FoodHistory {
    let kcal = |days: [u64; 12]| days.map(|days| days * DAY);
    let year = YearFood {
        first: kcal(first),
        other: kcal(other),
        so_far: so_far * DAY,
    };
    FoodHistory::of_year(&year, month).unwrap()
}

/// `each` in every month but this one, which has `there`.
pub fn months(each: u64, month: usize, there: u64) -> [u64; 12] {
    let mut months = [each; 12];
    months[month - 1] = there;
    months
}
