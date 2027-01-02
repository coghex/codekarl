//! What was eaten early counts at the next pass of spoilage, and only there (CK-832).

use super::*;
use crate::state_records::work::FoodPart;
use crate::{PlaceState, Rules, fixtures, swap_tests};

const AGE: u128 = 375_000;

/// A place with a farm that holds ten pounds of fish, which lose four a night, and three of which are the workers'.
fn farm() -> (Rules, PlaceState, usize) {
    let mut rules = fixtures::shipped();
    let fish = fixtures::good(&rules, "white_fish");
    rules.goods[fish].spoil_ppm = 400_000;
    for kind in &mut rules.buildings {
        kind.spoil_pm.goods.clear();
        kind.spoil_pm.classes.clear();
        kind.spoil_pm.default_pm = 1000;
    }
    let mut place = fixtures::place(&rules, 1);
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.stock[fish] = 10;
    let key = u32::try_from(fish).unwrap();
    building.recipe_state.stock_spoilage.set(key, AGE);
    let part = FoodPart {
        units: 3,
        counts: 3,
        carry: 0,
    };
    building.workers_part.foods.insert(key, part);
    (rules, place, fish)
}

#[test]
fn a_saved_count_is_of_fresh_food_with_units_and_a_possible_age() {
    let (rules, _, fish) = farm();
    let key = u32::try_from(fish).unwrap();
    let count = |good: usize, units, age| {
        let mut early = EatenEarly::default();
        early.add(u32::try_from(good).unwrap(), units, age).unwrap();
        early
    };
    assert!(valid(&count(fish, 2, 0), &rules.goods));
    assert!(valid(&count(fish, 2, 3_000_000), &rules.goods));
    assert!(!valid(&count(fish, 2, 3_000_001), &rules.goods));
    for good in [fixtures::good(&rules, "oats"), rules.goods.len()] {
        assert!(!valid(&count(good, 2, 0), &rules.goods));
    }
    // A row twice, and a row without units.
    for rows in [vec![(key, 1_u64), (key, 1)], vec![(key, 0)]] {
        let mut bytes = Vec::new();
        encode_length(rows.len(), &mut bytes).unwrap();
        for (good, units) in rows {
            good.encode(&mut bytes).unwrap();
            units.encode(&mut bytes).unwrap();
            0_u128.encode(&mut bytes).unwrap();
        }
        assert!(EatenEarly::decode(&mut Reader::new(&bytes)).is_err());
    }
}
