//! Homes that burn hardwood and pay for it with oats (CK-762, CK-925).

use crate::fixtures::settle_the_rest;
use crate::{PlaceState, Rules};
use ck_economy::fixtures::add_building;
use ck_economy::fixtures::fuel_homes::Homes;
use ck_economy::fixtures::good;
use ck_economy::fixtures::place;
use ck_economy::fixtures::set_price;
use ck_economy::fixtures::small;

/// A place of these homes. The first wants oats and has wool to pay with; the others have oats to pay with.
pub fn homes(rules: &Rules, homes: Homes<'_>) -> PlaceState {
    let mut place = place(rules, 1);
    // A hundred days make a home's year a round number.
    place.dh_month_days = vec![9, 9, 9, 9, 8, 8, 8, 8, 8, 8, 8, 8];
    place.pops = vec![place.pops[0].clone(); homes.len()];
    for (pop, &(people, _)) in homes.iter().enumerate() {
        let mut one = place.clone();
        small(&mut one, people);
        place.pops[pop] = one.pops.swap_remove(pop);
    }
    settle_the_rest(rules, &mut place, &["hardwood"]);
    for (pop, &(_, hardwood)) in homes.iter().enumerate() {
        for item in 0..rules.goods.len() {
            if rules.goods[item].category_supplied("fuel", 1) > 0 {
                place.pops[pop].stock[item] = 0;
            }
        }
        place.pops[pop].consumption.hearth_milli = 0;
        place.pops[pop].stock[good(rules, "hardwood")] = hardwood;
        if pop > 0 {
            place.pops[pop].stock[good(rules, "oats")] += 1_000_000;
        }
    }
    let oats = &mut place.pops[0].stock[good(rules, "oats")];
    *oats /= 2;
    // Its wool is worth little here, so that it puts its wood on sale first.
    let wool = good(rules, "wool");
    place.pops[0].stock[wool] += 90_000;
    place.prices_milli[wool] = 1;
    for (id, price) in [("hardwood", 10), ("oats", 1)] {
        set_price(rules, &mut place, id, price);
    }
    let pool = add_building(rules, &mut place, "farm", 1);
    place.buildings[pool].levels = 0;
    place
}
