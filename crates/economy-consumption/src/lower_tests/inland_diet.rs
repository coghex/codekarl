//! Tests for inland diet.

use crate::food_targets::projected_buy_units;
use crate::{food_target_units, normalized_diet_shares};
use ck_economy::fixtures::{direct_diet_fixture, good_at, inland_pop};

#[test]
fn inland_pops_keep_the_profile_share_of_every_other_food() {
    let rules = direct_diet_fixture();
    let oats = good_at(&rules, "oats");
    assert_eq!(
        normalized_diet_shares(&rules, &rules.diet_profiles["peasant"]).unwrap()[oats],
        400
    );
    assert_eq!(
        normalized_diet_shares(&rules, &rules.diet_profiles["clergy"]).unwrap()[oats],
        350
    );
    // 100 peasants at 2,400 kcal for 240 days, 40% oats, rounded up to units.
    assert_eq!(
        food_target_units(&rules, "peasant", 100, oats, 240),
        Ok(568)
    );
}

#[test]
fn the_start_up_projection_sees_the_whole_diet_at_a_place_with_no_sea() {
    let rules = direct_diet_fixture();
    let pop = inland_pop(&rules, "peasant", 100, &[]);
    assert_eq!(
        projected_buy_units(&rules, std::slice::from_ref(&pop), "oats"),
        Ok(863)
    );
    assert_eq!(
        projected_buy_units(&rules, std::slice::from_ref(&pop), "white_fish"),
        // CK-518 r27 §4.1 changes fish from 1,320 to 370 kcal/lb.
        Ok(7102)
    );
}
