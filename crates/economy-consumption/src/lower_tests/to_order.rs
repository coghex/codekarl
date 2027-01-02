//! Hand querns: grain ground to order, the stone it wears and what is left begun (CK-877).

use crate::fixtures::mill_days::{after_the_market, made};
use ck_economy::fixtures::good;
use ck_economy::fixtures::to_order::BARLEY_BAGS;
use ck_economy_production::fixtures::querns::Mill;

#[test]
fn a_home_that_the_noon_market_has_filled_gets_nothing_ground_and_the_others_keep_their_part() {
    for (next, expected) in [(None, 0), (Some((BARLEY_BAGS, Some(1), 2)), 2)] {
        let mut mill = Mill::cramped(&[]);
        let barley = good(&mill.rules, BARLEY_BAGS);
        for pop in &mut mill.place.pops {
            pop.stock.fill(0);
        }
        // Grain and stone lie open, and the store is full.
        for id in ["barley", "stone"] {
            mill.state().pantry_milli.insert(id.into(), 1000);
        }
        mill.fill_store();
        let orders: Vec<_> = [(BARLEY_BAGS, Some(0), 2)]
            .into_iter()
            .chain(next)
            .collect();
        mill.wants(&orders);
        let before = mill.place.buildings[0].recipe_state.clone();
        let (ledgers, _) = after_the_market(&mut mill, |place| {
            place.pops[0].stock[barley] = 1_000_000;
        });
        assert_eq!(made(&ledgers, barley), expected);
        let after = &mill.place.buildings[0].recipe_state;
        let made: u64 = after.to_order.orders.iter().map(|order| order.made).sum();
        assert_eq!(made, expected);
        let untouched = after.pantry_milli == before.pantry_milli
            && after.monthly_inputs == before.monthly_inputs
            && ck_economy::internal::consumption_tests::unfinished(&after.to_order)
                == ck_economy::internal::consumption_tests::unfinished(&before.to_order);
        assert_eq!(untouched, next.is_none());
    }
}
