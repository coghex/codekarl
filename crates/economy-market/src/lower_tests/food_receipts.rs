//! Tests for food receipts.

use super::*;

#[test]
fn farms_keep_what_their_owner_counts_on_and_an_unowned_one_offers_nothing() {
    let rules = tiny_rules();
    let people = |dependents| {
        let mut pop = reserve_test_pop(20 - dependents);
        pop.dependents = dependents;
        pop.cells = population::Population::opening(pop.workers, dependents, false);
        pop
    };
    // What a home without a farm would keep in its own store.
    let alone = reserve_test_place(people(7), Vec::new());
    let counted = u64::try_from(live_food_targets(&rules, &alone, 0).unwrap()[0]).unwrap();
    assert!(counted > 100);
    for (stocks, offered) in [
        (vec![(1, counted + 180)], 180),
        (vec![(1, counted), (3, 500)], 500),
        (vec![(1, 100), (1, counted - 90), (0, 30)], 10),
        (vec![(1, 40), (1, counted - 41)], 0),
    ] {
        let farms = stocks
            .iter()
            .map(|&(workers, stock)| reserve_test_building(workers, stock))
            .collect();
        let place = reserve_test_place(people(7), farms);
        let orders = daily_market_orders(&rules, &place).unwrap();
        assert_eq!(orders.sell_units[0], offered, "{stocks:?}");
    }
}
