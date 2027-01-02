//! Whose the opened feed is, what goes first, and what a save may hold (CK-887).

use super::*;
use crate::fixtures::stored_feed_tests_owners::key;

#[test]
fn ck887_a_save_with_impossible_open_feed_is_refused() {
    let (rules, mut place) = place_with(&[("cattle_herding", "pasture")], &[]);
    own(&mut place, 0, 0, 0);
    let house = storehouse(&rules, &mut place);
    let [husks, straw, hemp] = ["husks", "straw", "hemp"].map(|id| good(&rules, id));
    let unit = unit_ticks(&rules, husks).unwrap();
    let of = |good: usize, ticks: u64, age: u128| {
        let mut feed = OpenFeed::default();
        feed.ticks.insert(key(good), ticks);
        feed.ages.set(key(good), age);
        feed
    };
    let in_building = |holder, feed| {
        let mut place = place.clone();
        place.buildings[house].recipe_state.open_feed = BTreeMap::from([(holder, feed)]);
        let state = crate::fixtures::world(vec![place]);
        let problem = crate::validate_level_records(&rules, &state).err();
        problem.is_some_and(|problem| {
            assert!(problem.contains("opened feed"), "{problem}");
            true
        })
    };
    let at_home = |feed| {
        let mut place = place.clone();
        place.pops[0].consumption.open_feed = feed;
        let state = crate::fixtures::world(vec![place]);
        crate::validate_food_state(&rules, &state).is_err()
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
