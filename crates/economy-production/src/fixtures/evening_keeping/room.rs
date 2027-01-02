//! The same farms with stores that have room for a number of pounds (CK-822).

pub use ck_economy::fixtures::evening_keeping::room::*;

use crate::live_caps::{own_store_room, receipt_room};
use ck_economy::population::Sex;
use ck_economy::{PlaceState, Rules, fixtures};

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
    building.storage = Some(ck_economy::StorageIdentity {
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
    let mut rules = fixtures::evening_keeping::rules("oats", 0);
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
