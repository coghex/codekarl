//! Homes that burn hardwood and pay for it with oats (CK-762, CK-925).

use crate::{
    PlaceState, Rules,
    fixtures::{add_building, good, place, rules, set_price, settle_the_rest, small},
};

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

pub fn held(rules: &Rules, place: &PlaceState, id: &str) -> Vec<u64> {
    let item = good(rules, id);
    place.pops.iter().map(|pop| pop.stock[item]).collect()
}
