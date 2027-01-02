//! A boiler of bones burns nothing that comes from outside its building (CK-776 slice 3 with CK-809): fuel that other buildings
//! have to spare neither lights it nor gets into its store.

use super::chain_support::{FarmOf, place_of};
use super::chains::{Case, coast, named};
pub(super) use ck_economy_production::fixtures::boilers::{only, roomy, year};

/// A farm that cuts more turf than the homes and a boiler burn.
const CUTTERS: FarmOf<'static> = FarmOf {
    levels: &[("turf_cutting", 20)],
    units: 100,
    stock: &[("iron_tools", 2000)],
};

#[test]
fn the_search_asks_for_the_boilers_fire_by_itself() {
    let rules = crate::fixtures::shipped();
    let set = |fuel: (&str, u64), neighbours: &[FarmOf<'_>]| {
        let stock = [("bone", 1_000_000), fuel];
        let levels = [("beekeeping", 1)];
        let farm = FarmOf {
            levels: &levels,
            units: 9,
            stock: &stock,
        };
        let mut place = place_of(&rules, &[farm]);
        let others = place_of(&rules, neighbours);
        place.buildings.extend(others.buildings);
        let jobs = others.pops[0].employment.clone();
        place.pops[0].employment.extend(jobs);
        let case = Case {
            rules: &rules,
            place,
            land: coast(),
            forecast: &[],
        };
        case.set(&[], "bone_boiling", 1)
    };
    let alone = named(&[("bone_boiling", 1)], &[]);
    let [none, turf, tallow] = [("peat", 0), ("peat", 5000), ("tallow", 5000)];
    assert_ne!(set(none, &[]), alone);
    assert_eq!(set(none, &[CUTTERS]), set(none, &[]));
    assert_eq!(set(turf, &[]), alone);
    assert_eq!(set(turf, &[CUTTERS]), alone);
    // Tallow gives heat, but no home burns it, so it is no fire for the boiler either.
    assert_eq!(set(tallow, &[]), set(none, &[]));
}
