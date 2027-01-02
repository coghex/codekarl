//! Light for services (CK-801): the lamps, the light opened for them, and the month of it that a church keeps.

use crate::building_market_sells;
use ck_economy::fixtures::church_light::{choir, even_rules};
use ck_economy::fixtures::good_at;

#[test]
fn a_church_offers_only_the_light_past_its_month() {
    let rules = even_rules();
    let (tallow, wax) = (good_at(&rules, "tallow"), good_at(&rules, "beeswax"));
    let mut state = choir(&rules, 25, &["monastery", "farm"]);
    let place = &mut state.places[0];
    for (held, offered) in [([3, 2], [1, 2]), ([1, 2], [0, 1]), ([0, 0], [0, 0])] {
        for building in &mut place.buildings {
            building.stock[tallow] = held[0];
            building.stock[wax] = held[1];
        }
        let prices = place.prices_milli.clone();
        let sells = building_market_sells(&rules, place, &prices).unwrap();
        assert_eq!([sells[0][tallow], sells[0][wax]], offered);
        assert_eq!(
            [sells[1][tallow], sells[1][wax]],
            held.map(u128::from),
            "a farm keeps none"
        );
    }
}
