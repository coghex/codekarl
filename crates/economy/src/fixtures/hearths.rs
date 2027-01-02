//! Homes that burn manure, wood or tallow.

#![expect(
    clippy::indexing_slicing,
    reason = "test fixtures: a failure to build one is a failing test"
)]

use crate::fixtures::{good as at, place as fixture_place, shipped};
pub use crate::manure::MANURE;
use crate::{PlaceState, Rules};

pub const FUELS: [&str; 3] = ["hardwood", MANURE, "tallow"];

pub fn stock_of(rules: &Rules, stock: &[u64]) -> [u64; 3] {
    FUELS.map(|id| stock[at(rules, id)])
}

/// Peasants of one person each, with nothing, where the dearer a fuel burns the cheaper it is.
pub fn homes(rules: &Rules, count: usize) -> PlaceState {
    let mut place = fixture_place(rules, count);
    place.dh_months = vec![0; 12];
    for pop in &mut place.pops {
        pop.kind = "peasant".into();
        pop.workers = 1;
        pop.dependents = 0;
        pop.cells = crate::population::Population::default();
        pop.stock.fill(0);
        pop.consumption.hearth_milli = 0;
        pop.consumption.comfort_milli = 0;
    }
    for (id, price) in [("tallow", 1), (MANURE, 1000), ("hardwood", 100_000)] {
        place.prices_milli[at(rules, id)] = price;
    }
    place
}

/// The shipped rules where the only fuels are these.
pub fn only_fuels(ids: &[&str]) -> Rules {
    let mut rules = shipped();
    for good in &mut rules.goods {
        if good.category_supplied("fuel", 1) > 0 && !ids.contains(&good.id.as_str()) {
            good.supplies.insert("fuel".into(), 0);
        }
    }
    rules
}
