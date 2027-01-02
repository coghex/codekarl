//! Farms with animals, and what lies open of their feed (CK-886, CK-887).

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures: a failure to build one is a failing test"
)]

use ck_sim::exact_ratio::ExactRatio;

use crate::fixtures::good;
use crate::stored_feed::{Eater, Holder, Home, OpenFeed};
use crate::{PlaceState, Rules, fixtures};

/// A farm of the first household, with these levels on their ground and these animals. Its pasture is all alike.
pub fn place_with(levels: &[(&str, &str)], heads: &[(&str, u64)]) -> (Rules, PlaceState) {
    let rules = fixtures::shipped();
    let mut place = fixtures::place(&rules, 2);
    let farm = fixtures::add_building(&rules, &mut place, "farm", 1);
    fixtures::own(&mut place, farm, 0, 1);
    place.buildings.retain(|building| building.kind == "farm");
    let kind = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let building = &mut place.buildings[0];
    building.method_levels = vec![0; kind.methods.len()];
    let method = |id: &str| {
        kind.methods
            .iter()
            .position(|method| method.id == id)
            .unwrap()
    };
    for (level, _) in levels {
        building.method_levels[method(level)] += 1;
    }
    fixtures::sync_levels(&rules, building);
    let mut left = levels.to_vec();
    for record in &mut building.level_records {
        let id = &kind.methods[record.method as usize].id;
        let at = left.iter().position(|(level, _)| level == id).unwrap();
        record.ground = Some(left.remove(at).1.to_owned());
    }
    building.herds = vec![0; rules.herd_species.len()];
    for &(animal, count) in heads {
        building.herds[species(&rules, animal)] = count;
    }
    (rules, place)
}

pub fn species(rules: &Rules, animal: &str) -> usize {
    rules
        .herd_species
        .iter()
        .position(|species| species.animal == animal)
        .unwrap()
}

pub fn days(count: u64) -> ExactRatio {
    ExactRatio::from(count)
}

pub fn herd(rules: &Rules, building: usize, animal: &str, heads: u64, grazed: u64) -> Eater {
    Eater {
        home: Home::Building(building),
        species: species(rules, animal),
        heads,
        grazed: days(grazed),
    }
}

pub fn all(eater: &Eater) -> u64 {
    eater.heads
}

/// The kilograms of a good that lie open, in thousandths.
pub fn open(rules: &Rules, feed: &OpenFeed, id: &str) -> u64 {
    let key = u32::try_from(good(rules, id)).unwrap();
    feed.grams()
        .find(|row| row.0 == key)
        .map_or(0, |(_, grams)| grams)
}

pub fn part(place: &PlaceState, building: usize, holder: Holder) -> OpenFeed {
    let open = &place.buildings[building].recipe_state.open_feed;
    open.get(&holder).cloned().unwrap_or_default()
}
