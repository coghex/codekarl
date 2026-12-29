//! A boiler of bones burns nothing that comes from outside its building (CK-776 slice 3 with CK-809): fuel that other buildings
//! have to spare neither lights it nor gets into its store.

use super::boiling::farm as boilers;
use super::chain_support::{FarmOf, place_of};
use super::chains::{Case, coast, named};
use super::*;
use crate::tests::good_at;

const YEAR: u16 = 769;

/// A farm that cuts more turf than the homes and a boiler burn.
const CUTTERS: FarmOf<'static> = FarmOf {
    levels: &[("turf_cutting", 20)],
    units: 100,
    stock: &[("iron_tools", 2000)],
};

/// A farm of [`boilers`] with bone for ten batches and few tools, so that its store has room.
pub(super) fn roomy(levels: &[&str], wood: u64) -> (Rules, PlaceState) {
    let (rules, mut place) = boilers(levels, wood);
    let farm = &mut place.buildings[0];
    farm.stock[good_at(&rules, "bone")] = 200;
    farm.stock[good_at(&rules, "iron_tools")] = 10;
    (rules, place)
}

/// The first building's year on today's answer, with this to spare for it.
pub(super) fn year(rules: &Rules, place: &PlaceState, spare: &[Fraction]) -> JointProjection {
    let prices = &place.prices_milli;
    let asked = crate::fuel::after_homes::asked(rules, place, 0, YEAR, prices).unwrap();
    let building = asked.as_ref().unwrap_or(&place.buildings[0]);
    let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
    let context = LookUpkeep {
        place,
        quality: &crate::FarmlandQuality::uniform(1000),
        reserved: &vec![0; rules.goods.len()],
        spare,
        salting: None,
    };
    current_joint_projection(rules, building, kind.unwrap(), YEAR, 9, prices, &context).unwrap()
}

/// So many units of one good, and of no other.
pub(super) fn only(rules: &Rules, id: &str, units: u128) -> Vec<Fraction> {
    let mut goods = vec![Fraction::integer(0); rules.goods.len()];
    goods[good_at(rules, id)] = Fraction::integer(units);
    goods
}

#[test]
fn another_buildings_wood_lights_no_boiler() {
    let made = |place: &PlaceState, rules: &Rules, spare: &[Fraction]| {
        year(rules, place, spare).output[good_at(rules, "tallow")].clone()
    };
    let (rules, none) = roomy(&["bone_boiling"], 0);
    let wood = only(&rules, "hardwood", 500);
    assert_eq!(made(&none, &rules, &wood), Fraction::integer(0));
    // One free load of its own fires 1,000/272 batches in a year, whatever others could give.
    let (rules, mut own) = roomy(&["bone_boiling"], 1);
    let tallow = made(&own, &rules, &wood);
    assert!(tallow.cmp(&Fraction::integer(3)).is_gt());
    assert!(tallow.cmp(&Fraction::ratio(1000, 272)).is_le());
    // Bone comes to it from others as any input does.
    own.buildings[0].stock[good_at(&rules, "bone")] = 0;
    let bone = only(&rules, "bone", 500);
    assert_eq!(made(&own, &rules, &wood), Fraction::integer(0));
    assert!(made(&own, &rules, &bone).positive());
}

#[test]
fn a_brewer_beside_a_boiler_gets_no_wood_for_its_barrels() {
    // Turf fires the boiler. Brewing asks for no wood, but its barrels would take what is in the store.
    let (rules, mut place) = roomy(&["bone_boiling", "brewing"], 0);
    let [tallow, ale] = ["tallow", "ale"].map(|id| good_at(&rules, id));
    let farm = &mut place.buildings[0];
    farm.stock[good_at(&rules, "peat")] = 1;
    farm.stock[good_at(&rules, "barley")] = 1000;
    let alone = year(&rules, &place, &[]);
    let beside = year(&rules, &place, &only(&rules, "hardwood", 500));
    assert!(alone.output[tallow].positive() && alone.output[ale].positive());
    assert_eq!(beside.output, alone.output);
    assert_eq!(beside.used, alone.used);
    assert_eq!(beside.debit, alone.debit);
}

#[test]
fn ck820_another_buildings_tallow_boils_no_soap() {
    let (rules, mut place) = roomy(&["bone_boiling"], 1);
    place.pops[0].stock[good_at(&rules, "tallow")] = 500;
    place.buildings[0].stock[good_at(&rules, "bone")] = 0;
    let soap = good_at(&rules, "soap");
    let tallow = only(&rules, "tallow", 500);
    assert_eq!(
        year(&rules, &place, &tallow).output[soap],
        Fraction::integer(0)
    );
    place.buildings[0].stock[good_at(&rules, "tallow")] = 5;
    assert_eq!(
        year(&rules, &place, &tallow).output[soap],
        Fraction::integer(5)
    );
}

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
