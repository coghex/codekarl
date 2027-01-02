//! A farm that one home owns and another works for wages (CK-796).

#![expect(
    clippy::unwrap_used,
    reason = "test fixtures: a failure to build one is a failing test"
)]

use ck_sim::Date;

use crate::Rules;

/// Everyone eats oats.
pub const OATS: &[(&str, u16)] = &[("oats", 1000)];
pub const OWNERS: usize = 0;
pub const HANDS: usize = 1;
pub const MORE_HANDS: usize = 2;

pub const FOODS: [&str; 6] = [
    "oats",
    "cow_milk",
    "white_fish",
    "butter",
    "buttermilk",
    "ale",
];

pub fn at(month: u8, day: u8, hour: u8) -> Date {
    Date {
        year: 768,
        month,
        day,
        hour,
    }
}

pub fn method(rules: &Rules, id: &str) -> usize {
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = farm.unwrap().methods.iter();
    methods.position(|method| method.id == id).unwrap()
}
