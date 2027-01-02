//! What a herd offers and wants at its standard level.

use crate::fixtures::{PEASANT, cattle_farm, herd_rules, place};
use crate::internal::market::herd_levels;
use ck_economy::internal::market_tests::herd_standard_level;

#[test]
fn the_standard_level_is_seventy_per_cent_rounded_down_and_the_two_thirds_level_is_read_nowhere() {
    let rules = herd_rules();
    assert_eq!(rules.herd_standard_pm, 700);
    assert_eq!(herd_standard_level(&rules, 10), 7);
    assert_eq!(herd_standard_level(&rules, 12), 8);
    assert_eq!(herd_standard_level(&rules, 1), 0);
    // Ten a level: 7 is the standard; two thirds of 10 would be 6, so 7 would offer one and 6 would want none.
    for (count, offer, want) in [(10, 3, 0), (8, 1, 0), (7, 0, 0), (6, 0, 1), (0, 0, 7)] {
        let mut place = place(&rules, 3);
        let farm = cattle_farm(&rules, &mut place, count, &[(PEASANT, 1)]);
        let levels = herd_levels(&rules, &place.buildings[farm]).unwrap();
        assert_eq!(levels[0], (offer, want), "a herd of {count}");
    }
}
