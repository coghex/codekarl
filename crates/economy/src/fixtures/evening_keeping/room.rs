//! The same farms with stores that have room for a number of pounds (CK-822).

pub use super::farm;
use crate::population::Sex;
use crate::stock_receipts::{own_store_room, receipt_room};
use crate::{PlaceState, Rules, fixtures};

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

/// Leaves a building's store room for `units` more cured fish, its own make or from outside.
pub fn building_leaves(rules: &Rules, place: &mut PlaceState, index: usize, units: u64) {
    let good = cured(rules);
    let building = &place.buildings[index];
    let room = if building.kind == "barn" || building.kind == "granary" {
        receipt_room(rules, building, good).unwrap()
    } else {
        own_store_room(rules, building, good).unwrap()
    };
    place.buildings[index].stock[good] += room - units;
}

/// A barn or granary of the first home's, with room for `room` pounds of cured fish if it has a keeper.
pub fn add_store(
    rules: &Rules,
    place: &mut PlaceState,
    kind: &str,
    staffed: bool,
    room: u64,
) -> usize {
    let index = fixtures::add_building(rules, place, kind, 1);
    let building = &mut place.buildings[index];
    building.heir = Some(0);
    building.storage = Some(crate::StorageIdentity {
        owner_type: "peasant".into(),
    });
    if staffed {
        assert!(building.employment[0].add_sex_job("keepers", Sex::Man, 1));
    }
    if room > 0 {
        building_leaves(rules, place, index, room);
    }
    index
}

/// Rules under which the fish and the salt lie in the store, a pound of fish in a litre, and the wood outside. The farm of
/// `full_of_fish` keeps no more than four pounds of cured fish.
pub fn indoor_rules() -> Rules {
    let mut rules = super::rules("oats", 0);
    let wood = fixtures::good(&rules, "hardwood");
    rules.goods[wood].stacked_outside = true;
    let volume = |id| rules.goods[fixtures::good(&rules, id)].volume_ml;
    assert_eq!(
        ["white_fish", "sea_salt", "cured_fish"].map(volume),
        [1000, 400, 600]
    );
    let good = cured(&rules);
    let empty = farm(&rules, &CURER, 1, &[]);
    let room = |rules: &Rules| own_store_room(rules, &empty.buildings[0], good).unwrap();
    let (mut low, mut high) = (0, rules.goods[good].pop_limit_milli);
    while high - low > 1 {
        let limit = low.midpoint(high);
        rules.goods[good].pop_limit_milli = limit;
        if room(&rules) < 4 {
            low = limit;
        } else {
            high = limit;
        }
    }
    rules.goods[good].pop_limit_milli = high;
    assert_eq!(room(&rules), 4);
    rules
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
