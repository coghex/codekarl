//! Homes that burn hardwood and pay for it with oats (CK-762, CK-925).

use crate::fixtures::good;
use crate::fixtures::rules;
use crate::{PlaceState, Rules};

/// People and hardwood of each home; a home needs 100 loads a year for each of its people.
pub type Homes<'a> = &'a [(u64, u64)];

/// The common rules, with a month of 83 thousandths, room and carrying power for everything, and a load of fuel a day for each person.
/// Oats are a small coin that a seller wants thousands of.
pub fn fuel_rules() -> Rules {
    let mut rules = rules();
    rules.fuel_near_pm = 83;
    for item in &mut rules.goods {
        (item.volume_ml, item.weight_g) = (0, 1);
    }
    let [oats, peat] = ["oats", "peat"].map(|id| good(&rules, id));
    rules.goods[oats].kcal /= 1000;
    // Hardwood is the cheapest heat, so an order of fuel pays for all it lacks in hardwood.
    rules.goods[peat].base_price = 8;
    for kind in &mut rules.pop_types {
        kind.fuel_need_milli_day = 1000;
    }
    let farm = rules.buildings.iter_mut().find(|item| item.id == "farm");
    let farm = farm.unwrap();
    (
        farm.market_capacity_ml_per_unit,
        farm.market_capacity_g_per_unit,
    ) = (1_000_000_000, 1_000_000_000);
    rules
}

pub fn held(rules: &Rules, place: &PlaceState, id: &str) -> Vec<u64> {
    let item = good(rules, id);
    place.pops.iter().map(|pop| pop.stock[item]).collect()
}
