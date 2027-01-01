//! The food of a place without the levels that a move gives up is that of a year of its own (CK-781).

use super::butchers::herd_farm;
use super::chain_support::{FarmOf, method_at, place_of};
use super::chains::coast;
use super::*;
use crate::tests::good_at;

const YEAR: u16 = 769;
const MONTH: u8 = 12;
const PRICE: u64 = 1000;

/// The rules where every diet names oats alone, so nobody orders fish or meat and only hunger pays for them.
fn oats_alone() -> Rules {
    let mut rules = crate::fixtures::shipped();
    for diet in rules.diet_profiles.values_mut() {
        *diet = BTreeMap::from([("oats".into(), 1000)]);
    }
    rules
}

/// Prices where nothing but `good` is worth anything.
fn only_priced(rules: &Rules, good: &str) -> Vec<u64> {
    let mut prices = vec![0; rules.goods.len()];
    prices[good_at(rules, good)] = PRICE;
    prices
}

/// What the recipes of the place's farm make of `good` in a forecast year.
fn makes(rules: &Rules, place: &PlaceState, good: &str) -> Fraction {
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let context = LookUpkeep {
        place,
        quality: &crate::FarmlandQuality::of(&coast()).unwrap(),
        reserved: &vec![0; rules.goods.len()],
        spare: &vec![Fraction::default(); rules.goods.len()],
        salting: None,
    };
    let building = &place.buildings[0];
    let prices = only_priced(rules, good);
    let year = current_joint_projection(rules, building, def, YEAR, MONTH, &prices, &context);
    year.unwrap().output[good_at(rules, good)].clone()
}

/// The units of `good` that a level of `given_up` is worth, by the move that puts bees in its place.
fn worth(rules: &Rules, place: &PlaceState, given_up: &str, good: &str) -> Fraction {
    let (method, bees) = (method_at(rules, given_up), method_at(rules, "beekeeping"));
    let prices = only_priced(rules, good);
    let none = BTreeMap::new();
    let look = look_in_year(rules, place, &coast(), 0, MONTH, Some(YEAR), &prices, &none).unwrap();
    let records = &place.buildings[0].level_records;
    let gives_it = |item: &&MoveLook| {
        let plan = item.plan.as_ref().unwrap();
        let mut records = records.iter();
        item.method == bees
            && plan.sources.len() == 1
            && plan.grounds.len() == 1
            && records
                .any(|record| record.number == plan.sources[0] && record.method as usize == method)
    };
    let item = look.moves.iter().find(gives_it).unwrap();
    item.staying.div(&Fraction::integer(PRICE.into()))
}

/// A farm that cures fish with the salt of its own pans, in a place with nothing else to eat.
fn curers(rules: &Rules, pans: u32) -> PlaceState {
    let mut place = place_of(
        rules,
        &[FarmOf {
            levels: &[("salt_boiling", pans), ("fish_curing", 8)],
            units: 40,
            stock: &[
                ("peat", 3000),
                ("white_fish", 500_000),
                ("iron_tools", 100),
                ("hardwood", 1000),
            ],
        }],
    );
    place.pops[0].workers = 2000;
    place
}

#[test]
fn a_pan_is_worth_the_fish_that_its_salt_lets_the_curers_make() {
    let rules = oats_alone();
    let two = curers(&rules, 2);
    let (with, without) = (
        makes(&rules, &two, "cured_fish"),
        makes(&rules, &curers(&rules, 1), "cured_fish"),
    );
    assert!(without.positive(), "the curers go on with less");
    let lost = with.saturating_sub(&without);
    assert!(lost.whole().unwrap() > 1000, "{with:?} {without:?}");
    assert_eq!(
        worth(&rules, &two, "salt_boiling", "cured_fish").whole(),
        lost.whole(),
        "{with:?} {without:?}"
    );
}

#[test]
fn a_cutter_is_worth_the_cuts_that_nobody_else_makes() {
    let rules = oats_alone();
    let farm = |cutters: u32| {
        let levels = [("pig_keeping", 2), ("butchering", cutters)];
        let mut place = herd_farm(&rules, &levels, ("pigs", 40), 60, 0);
        place.pops[0].workers = 2000;
        place
    };
    let pork = |cutters| makes(&rules, &farm(cutters), "pork");
    assert!(pork(1).positive());
    // All of it, and once: the cuts are paid for whether ordered or not (CK-783).
    assert_eq!(worth(&rules, &farm(1), "butchering", "pork"), pork(1));
    // The other of two cuts what it can of the same pigs.
    let lost = pork(2).saturating_sub(&pork(1));
    assert_eq!(worth(&rules, &farm(2), "butchering", "pork"), lost);
}
