//! The paths on which food comes into a building or leaves it without its workers' part (CK-796).

use crate::contracts::PlaceEstateLocks;
use crate::fixtures::workers_farm::{HANDS, OWNERS};
use crate::spoilage;

#[test]
fn a_trader_loads_only_what_lies_past_the_part() {
    let load = |owed: u64| {
        // The owners' diet has no oats, so their home counts on none of the farm's.
        let mut farm = ck_economy_consumption::fixtures::workers_farm::Farm::new(
            &[("barley", 1000)],
            &["mixed_farming"],
            &[],
        );
        farm.owes(HANDS, owed);
        farm.makes("oats", 100);
        assert_eq!(farm.part("oats"), owed);
        let oats = farm.good("oats");
        let locks = PlaceEstateLocks::snapshot(&farm.place, &farm.book).unwrap();
        let empty = vec![0; farm.rules.goods.len()];
        let mut wanted = empty.clone();
        wanted[oats] = 100;
        let prices = farm.place.prices_milli.clone();
        let (rules, place) = (&farm.rules, &farm.place);
        let mut store = ck_economy_consumption::internal::food_lots::FoodStore::plain(
            rules, place, &locks, &prices,
        )
        .unwrap();
        let taken = crate::trade::take(
            &farm.rules,
            &mut farm.place,
            &prices,
            OWNERS,
            &wanted,
            &vec![0; farm.rules.herd_species.len()],
            &locks,
            &empty,
            &mut spoilage::Ages::default(),
            false,
            &mut store,
        )
        .unwrap();
        assert_eq!(farm.store("oats"), 100 - taken.goods[oats]);
        assert_eq!(farm.part("oats"), owed);
        taken.goods[oats]
    };
    // The farm keeps some seed back whoever it owes.
    assert!(load(40) > 0);
    assert_eq!(load(40) + 40, load(0));
}
