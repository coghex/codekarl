//! The replayed year sums a building's fields each by its own ground (CK-706).

use super::*;
use crate::tests::field_ground::{pasture_and_bog, two_fields};
use ck_sim::exact_ratio::ExactRatio;

/// What one October day brings of a harvest that falls in October alone, as a year's units.
fn year(annual: u64, land: &LandCounts) -> ExactRatio {
    let (rules, state) = two_fields(annual);
    let place = &state.places[0];
    let day = date(768, 10, 9, 0);
    let mut production = Production::new(&rules, place, day).unwrap();
    let whole = production
        .day(&rules, &place.buildings[0], land, 0, day)
        .unwrap();
    let oats = good(&rules, "oats");
    (ExactRatio::from(whole[oats]) + &production.carry[0][0][oats]) * ExactRatio::from(31_u64)
}

#[test]
fn a_replayed_day_uses_the_ground_of_each_field() {
    let mut land = pasture_and_bog();
    // 5,500 × (0.7 × 600 + 0.5 × 300) / 550; the paused field makes nothing.
    assert_eq!(year(5_500, &land), ExactRatio::from(5_700_u64));
    // Nothing is rounded before the whole units: 5 × (420 + 150) / 550.
    assert_eq!(year(5, &land), ExactRatio::from_unsigned(57, 11));
    // Without a count for pasture that field takes the average of 400: 2,800 + 1,500.
    land.fertile_cells_by_terrain.remove("pasture");
    assert_eq!(year(5_500, &land), ExactRatio::from(4_300_u64));
}
