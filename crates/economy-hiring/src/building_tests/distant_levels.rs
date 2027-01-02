//! The order of the jobs of levels at a distance.

use crate::fixtures::turf_levels::ranks;
use crate::fixtures::turf_levels::two_turf_levels;

#[test]
fn a_distant_turf_level_ranks_below_its_like_on_own_bog() {
    let (rules, place) = two_turf_levels(1000, 16_000);
    let alike = ["far", "near"];
    assert_eq!(ranks(&rules, &place, None), alike, "as declared");
    let (rules, place) = two_turf_levels(500, 16_000);
    assert_eq!(ranks(&rules, &place, None), ["near", "far"]);
}
