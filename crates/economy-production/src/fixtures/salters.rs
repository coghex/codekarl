//! Farms that salt beside other work.

use crate::fixtures::farm_plans::{FarmOf, place_of};
use crate::fixtures::{good_at, shipped};
use ck_economy::fractions::Fraction;
use ck_economy::internal::salting::GOOD;
use ck_economy::{PlaceState, Rules};
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

/// Fresh pork, salt and barrels for more than a level can salt in a year.
pub const PLENTY: [(&str, u64); 4] = [
    ("pork", 40_000),
    ("sea_salt", 10_000),
    ("hardwood", 1000),
    ("iron_tools", 100),
];

/// The levels of a farm, and what its store holds.
pub type Farm = (Vec<(&'static str, u32)>, Vec<(&'static str, u64)>);

pub fn salters(levels: u32, stock: &[(&'static str, u64)]) -> Farm {
    (vec![("meat_salting", levels)], stock.to_vec())
}

/// The shipped rules, but everyone eats oats, and salted meat for a tenth of their food.
pub fn rules() -> Rules {
    let mut rules = shipped();
    for diet in rules.diet_profiles.values_mut() {
        *diet = BTreeMap::from([("oats".into(), 900), (GOOD.into(), 100)]);
    }
    let salted = good_at(&rules, GOOD);
    rules.goods[salted].pop_limit_milli = 1_000_000_000;
    rules
}

/// Farms with these levels and stores, and so many people beside them.
pub fn place(rules: &Rules, farms: &[Farm], eat: u64) -> PlaceState {
    let farms = farms.iter().map(|(levels, stock)| FarmOf {
        levels,
        units: levels.iter().map(|(_, count)| count).sum::<u32>() + 1,
        stock,
    });
    let mut place = place_of(rules, &farms.collect::<Vec<_>>());
    place.pops[0].workers = eat;
    place
}

pub fn prices(rules: &Rules) -> Vec<u64> {
    rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect()
}

/// Whether an amount is so many units, but for what each month of the year leaves of a thousandth.
pub fn near(amount: &Fraction, units: &ExactRatio) -> bool {
    let amount = amount.to_exact_ratio();
    amount <= *units && amount > units - ExactRatio::from_unsigned(12, 1000)
}
