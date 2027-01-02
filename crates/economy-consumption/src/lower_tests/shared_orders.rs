//! Opening orders and household demand for food, fuel and comfort.

use crate::internal::opening::projected_pop_orders;
use crate::internal::testing::projected_pop_order_units;

#[test]
fn shared_opening_order_matches_each_individual_good() {
    for rules in [
        ck_economy::fixtures::rules(),
        ck_economy::fixtures::shipped(),
    ] {
        let place = ck_economy::fixtures::place(&rules, 1);
        let pop = &place.pops[0];
        let expected = (0..rules.goods.len())
            .map(|good| projected_pop_order_units(&rules, pop, good).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(projected_pop_orders(&rules, pop).unwrap(), expected);
    }
}
