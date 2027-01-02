//! Saves with impossible open feed (CK-887).

use ck_economy::internal::production_tests::saved_feed;
use ck_economy::internal::production_tests::state_records::{Holder, MOST_UNITS, unit_ticks};
use ck_economy::validate_food_state;
use ck_economy_production::fixtures::{good, own, storehouse, world};
use ck_economy_world::fixtures::open_feed::place_with;
use ck_economy_world::fixtures::stored_feed_tests_owners::key;
use ck_economy_world::validate_level_records;
use std::collections::BTreeMap;

#[test]
fn ck887_a_save_with_impossible_open_feed_is_refused() {
    let (rules, mut place) = place_with(&[("cattle_herding", "pasture")], &[]);
    own(&mut place, 0, 0, 0);
    let house = storehouse(&rules, &mut place);
    let [husks, straw, hemp] = ["husks", "straw", "hemp"].map(|id| good(&rules, id));
    let unit = unit_ticks(&rules, husks).unwrap();
    let of = |good: usize, ticks: u64, age: u128| saved_feed(key(good), ticks, age);
    let in_building = |holder, feed| {
        let mut place = place.clone();
        place.buildings[house].recipe_state.open_feed = BTreeMap::from([(holder, feed)]);
        let state = world(vec![place]);
        let problem = validate_level_records(&rules, &state).err();
        problem.is_some_and(|problem| {
            assert!(problem.contains("opened feed"), "{problem}");
            true
        })
    };
    let at_home = |feed| {
        let mut place = place.clone();
        place.pops[0].consumption.open_feed = feed;
        let state = world(vec![place]);
        validate_food_state(&rules, &state).is_err()
    };
    let (share, account) = (Holder::Share(0), Holder::Account(0));
    for holder in [share, account] {
        // Nobody has a whole sack open in a building. Homes that were joined may have more.
        assert!(!in_building(holder, of(husks, unit - 1, 0)));
        assert!(in_building(holder, of(husks, unit, 0)));
    }
    assert!(!at_home(of(husks, MOST_UNITS * unit, 0)));
    for (good, ticks, age) in [
        (husks, u64::MAX, 0),
        (straw, u64::MAX, 0),
        (husks, MOST_UNITS * unit + 1, 0),
        (husks, 0, 0),
        (husks, 1, u128::MAX),
        (hemp, 1, 0),
    ] {
        let feed = of(good, ticks, age);
        assert!(in_building(share, feed.clone()) && in_building(account, feed.clone()));
        assert!(at_home(feed));
    }
    let nobody = key(place.pops.len());
    for holder in [Holder::Share(nobody), Holder::Account(nobody)] {
        assert!(in_building(holder, of(husks, 1, 0)));
    }
}
