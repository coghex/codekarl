//! What the market has left for sale counts in the look (CK-790).

use super::boiler_receipts::{only, roomy, year};
use super::boiling::a_first_boiler;
use super::chain_support::{FarmOf, method_at, place_of};
use super::chains::{Case, coast, named, with_cows};
use super::spare::{PAN, forecast, whole};
use super::*;
use crate::tests::good_at;

const YEAR: u16 = 769;

/// Leaves these units for the look of the building at `index`.
fn on_offer(rules: &Rules, place: &mut PlaceState, index: usize, lots: &[(&str, u64)]) {
    let lots = lots.iter().map(|(id, units)| (good_at(rules, id), *units));
    place.buildings[index].recipe_state.look_lots = lots.collect();
}

#[test]
fn ck790_the_larger_of_the_lot_and_what_is_to_spare_counts_by_good() {
    let rules = crate::fixtures::shipped();
    let (salt, peat) = (good_at(&rules, "sea_salt"), good_at(&rules, "peat"));
    let mut place = place_of(&rules, &[PAN]);
    let mut spare = vec![Fraction::integer(0); rules.goods.len()];
    spare[salt] = Fraction::integer(150);
    assert_eq!(with_lots(spare.clone(), &place.buildings[0]), spare);
    on_offer(&rules, &mut place, 0, &[("sea_salt", 200), ("peat", 10)]);
    let pool = with_lots(spare.clone(), &place.buildings[0]);
    assert_eq!(pool[salt], Fraction::integer(200));
    assert_eq!(pool[peat], Fraction::integer(10));
    on_offer(&rules, &mut place, 0, &[("sea_salt", 100)]);
    assert_eq!(with_lots(spare.clone(), &place.buildings[0]), spare);
}

#[test]
fn ck790_two_fuels_on_offer_feed_a_pan_no_further_than_its_use() {
    let rules = crate::fixtures::shipped();
    let salt = good_at(&rules, "sea_salt");
    let boiled = |lots: &[(&str, u64)]| {
        let mut place = place_of(&rules, &[PAN]);
        on_offer(&rules, &mut place, 0, lots);
        let year = forecast(&rules, &place, 0).1;
        let burnt = rules.goods.iter().zip(&year.used);
        let burnt = burnt.map(|(good, units)| good.category_supplied("fuel", u128::from(*units)));
        (whole(&year.output[salt]), burnt.sum::<u128>())
    };
    let (none, peat, wood) = (
        boiled(&[]),
        boiled(&[("peat", 200)]),
        boiled(&[("hardwood", 150)]),
    );
    assert_eq!(none.0, 0);
    let both = boiled(&[("peat", 200), ("hardwood", 150)]);
    assert!(both.0 > peat.0.max(wood.0), "{both:?} {peat:?} {wood:?}");
    // A full year of the pan burns 388.62 of fuel.
    let plenty = boiled(&[("peat", 5000), ("hardwood", 5000)]);
    assert!((380_000..=390_000).contains(&plenty.1), "{plenty:?}");
}

/// A farm with cows and their milkers and room for a dairy, without salt.
fn herd(rules: &Rules, levels: &[(&str, u32)]) -> PlaceState {
    let farm = FarmOf {
        levels,
        units: 4,
        stock: &[],
    };
    with_cows(rules, place_of(rules, &[farm]))
}

#[test]
fn ck790_salt_for_sale_starts_a_dairy_alone() {
    let rules = crate::fixtures::shipped();
    let bare = herd(&rules, &[("cattle_herding", 1), ("milking", 1)]);
    let mut place = bare.clone();
    on_offer(&rules, &mut place, 0, &[("sea_salt", 200)]);
    let farm = Case {
        rules: &rules,
        place: place.clone(),
        land: coast(),
        forecast: &[],
    };
    let alone = named(&[("cheese_making", 1)], &[]);
    assert_eq!(farm.set(&[], "cheese_making", 1), alone);
    // A set that cannot be fed leaves the lot to the next.
    assert_eq!(farm.set(&[], "salt_boiling", 9), None);
    assert_eq!(farm.set(&[], "cheese_making", 1), alone);

    let mut prices = vec![0; rules.goods.len()];
    prices[good_at(&rules, "cow_cheese")] = 1000;
    let jobs = BTreeMap::from([("cow_cheese".to_owned(), 1_000_000)]);
    let answer = |place: &PlaceState| {
        let land = LandCounts::default();
        let look = look_in_year(&rules, place, &land, 0, 12, Some(YEAR), &prices, &jobs).unwrap();
        look.answer.map(|index| look.moves[index].method)
    };
    assert_eq!(answer(&bare), None);
    assert_eq!(answer(&place), Some(method_at(&rules, "cheese_making")));
}

#[test]
fn ck790_a_standing_dairy_is_forecast_with_the_lot_and_its_suppliers_are_not() {
    let rules = crate::fixtures::shipped();
    let cheese = good_at(&rules, "cow_cheese");
    let levels = [("cattle_herding", 1), ("milking", 1), ("cheese_making", 1)];
    let mut place = herd(&rules, &levels);
    let made = |place: &PlaceState| whole(&forecast(&rules, place, 0).1.output[cheese]);
    assert_eq!(made(&place), 0);
    let mut prices = vec![0; rules.goods.len()];
    prices[cheese] = 1000;
    let jobs = BTreeMap::from([("cow_cheese".to_owned(), 1_000_000)]);
    let moves = |place: &PlaceState| {
        let land = coast();
        let look = look_in_year(&rules, place, &land, 0, 12, Some(YEAR), &prices, &jobs);
        look.unwrap().moves
    };
    let without = moves(&place);
    let standing = |place: &PlaceState| {
        let quality = crate::FarmlandQuality::uniform(1000);
        let base = wanted_base(&rules, place, &jobs, 12, &quality, YEAR, &prices, None).unwrap();
        base.joint_by_building[0].as_ref().unwrap().output[cheese].clone()
    };
    on_offer(&rules, &mut place, 0, &[("sea_salt", 200)]);
    assert!(made(&place) > 0);
    assert_ne!(moves(&place), without);
    assert_eq!(standing(&place), Fraction::integer(0));
}

#[test]
fn ck790_firewood_for_sale_lights_no_boiler() {
    let (rules, first) = roomy(&["mixed_farming"], 0);
    let without = a_first_boiler(&rules, &first);
    let mut offered = first.clone();
    on_offer(&rules, &mut offered, 0, &[("hardwood", 500)]);
    assert!(!without.1);
    assert_eq!(a_first_boiler(&rules, &offered), without);

    let (rules, mut standing) = roomy(&["bone_boiling"], 0);
    on_offer(&rules, &mut standing, 0, &[("hardwood", 500)]);
    let nothing = vec![Fraction::integer(0); rules.goods.len()];
    let lot = with_lots(nothing, &standing.buildings[0]);
    assert_eq!(lot, only(&rules, "hardwood", 500));
    let tallow = good_at(&rules, "tallow");
    let made = year(&rules, &standing, &lot).output[tallow].clone();
    assert_eq!(made, Fraction::integer(0));
}
