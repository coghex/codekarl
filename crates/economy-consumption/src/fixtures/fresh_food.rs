//! Fresh food counts in the month it comes (CK-776 slice 4).

use ck_economy::fixtures::good_at;
use ck_economy::fractions::Fraction;
use ck_economy::{PlaceState, Rules};
use ck_economy_production::internal::start_formulas::YEAR_KCAL;

pub const PEOPLE: u64 = 2000;

/// The year's fish of the people in kcal: 30 parts in 1,000 of what they eat.
pub const FISH_YEAR: u128 = PEOPLE as u128 * YEAR_KCAL * 30 / 1000;

/// What one level of sea fishing lands of white fish in a year, and the food in a pound of it.
pub const LANDED: u128 = 37_458;

/// The shipped rules, but white fish comes in five months only: a fifth in each month from May to September.
pub fn sea_rules() -> Rules {
    let mut rules = ck_economy::fixtures::shipped();
    let season = vec![0, 0, 0, 0, 200, 200, 200, 200, 200, 0, 0, 0];
    rules.seasons.insert("white_fish".into(), season);
    rules
}

/// A place without a building, whose people all work and have nobody to keep.
pub fn people(rules: &Rules) -> PlaceState {
    let mut place = ck_economy::fixtures::place(rules, 1);
    place.pops[0].workers = PEOPLE;
    place.pops[0].dependents = 0;
    place
}

pub fn made(rules: &Rules, goods: &[(&str, u128)]) -> Vec<Fraction> {
    let mut made = vec![Fraction::integer(0); rules.goods.len()];
    for (good, units) in goods {
        made[good_at(rules, good)] = Fraction::integer(*units);
    }
    made
}

/// More of the food that keeps than anyone may hold, so that nobody goes hungry.
pub const FULL: [(&str, u128); 4] = [
    ("oats", 1_000_000_000),
    ("barley", 1_000_000_000),
    ("peas_beans", 1_000_000_000),
    ("butter", 1_000_000_000),
];
