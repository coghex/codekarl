//! The same farms with stores that have room for a number of pounds (CK-822).

pub use super::farm;
use crate::{Rules, fixtures};

pub const CURER: [(&str, u32); 1] = [("fish_curing", 1)];

pub const CATCH: [(&str, u64); 3] = [("white_fish", 91), ("sea_salt", 10), ("hardwood", 20)];

/// The rules of the evening cases. What the recipes use up lies outside the store, so that no room comes free as it goes.
pub fn rules(raw: &str, a_year: u64) -> Rules {
    let mut rules = super::rules(raw, a_year);
    for id in ["white_fish", "cow_milk", "sea_salt", "hardwood"] {
        let good = fixtures::good(&rules, id);
        rules.goods[good].stacked_outside = true;
    }
    rules
}

/// The kept food whose room the cases count.
pub fn cured(rules: &Rules) -> usize {
    fixtures::good(rules, "cured_fish")
}

/// Farms whose stores hold a hundred litres: their fish and salt, and what a day of work leaves, as pounds cured, fish and salt.
pub const FULL_STORES: [([u64; 2], [u64; 3]); 3] = [
    // Four pounds are the most that the farm keeps. They take eleven fish and a pound of salt.
    ([96, 10], [4, 85, 9]),
    // The eleven litres of the fish make room for 2.4, past the 8.6 that the store has too many.
    ([103, 14], [4, 92, 13]),
    // With nine litres too many they do not, and those of the salt do not count.
    ([105, 10], [0, 105, 10]),
];

/// What `a_little_less_each_time` comes to: the pounds cured, the fish left, and how often the batch was planned again. Each plan finds
/// room for one pound less than it makes. After four of them the fish that it opens no longer count.
pub const FIVE_PLANS: ([u64; 2], usize) = ([899, 101], 5);
