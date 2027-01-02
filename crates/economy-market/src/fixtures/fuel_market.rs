//! Hunger thresholds, funded clothing and fuel exchange.

use ck_economy::fixtures::{PEASANT, capacity, good, place, rules, set_price, small};
use ck_economy::{PlaceState, Rules};
use ck_economy_consumption::fixtures::{spare, want};

/// Each pop has enough food, no fuel above its hearth target, and the starter has oats to exchange.
#[must_use]
pub fn fuel_fixture(pops: usize) -> (Rules, PlaceState, u64) {
    let mut rules = rules();
    let wool_index = good(&rules, "wool");
    rules.goods[wool_index].stacked_outside = true;
    let mut place = place(&rules, pops);
    small(&mut place, 10);
    for kind in &mut rules.pop_types {
        kind.fuel_need_milli_day = 2;
    }
    capacity(&mut rules, &mut place, PEASANT, 10_000_000);
    for pop in 0..pops {
        for id in ["oats", "barley", "white_fish", "honey"] {
            spare(&rules, &mut place, pop, id, 0);
        }
        let target = ck_economy::fuel::fuel_year_target(&rules, &place, &place.pops[pop]).unwrap();
        place.pops[pop].consumption.hearth_milli = u64::try_from(target).unwrap();
    }
    spare(&rules, &mut place, PEASANT, "oats", 50);
    spare(&rules, &mut place, PEASANT, "wool", 1000);
    for pop in 1..pops {
        want(&rules, &mut place, pop, "oats", 30);
        // An offered fuel load funds a bounded order; extra stock isolates fuel routing from the order budget.
        spare(&rules, &mut place, pop, "wool", 1000);
    }
    set_price(&rules, &mut place, "oats", 10);
    set_price(&rules, &mut place, "peat", 60);
    set_price(&rules, &mut place, "hardwood", 100);
    let target = place.pops[PEASANT].consumption.hearth_milli;
    (rules, place, target)
}
