//! Farms that boil bones, and their year on the answer of today.

use crate::fixtures::good_at;
use crate::fixtures::level_farms::boiler_farm as boilers;
use crate::forecast::joint_projection::{JointProjection, LookUpkeep, current_joint_projection};
use crate::fuel::after_homes::asked;
use ck_economy::fractions::Fraction;
use ck_economy::{FarmlandQuality, PlaceState, Rules};

pub const YEAR: u16 = 769;

/// A farm of [`boilers`] with bone for ten batches and few tools, so that its store has room.
pub fn roomy(levels: &[&str], wood: u64) -> (Rules, PlaceState) {
    let (rules, mut place) = boilers(levels, wood);
    let farm = &mut place.buildings[0];
    farm.stock[good_at(&rules, "bone")] = 200;
    farm.stock[good_at(&rules, "iron_tools")] = 10;
    (rules, place)
}

/// The first building's year on today's answer, with this to spare for it.
pub fn year(rules: &Rules, place: &PlaceState, spare: &[Fraction]) -> JointProjection {
    let prices = &place.prices_milli;
    let asked = asked(rules, place, 0, YEAR, prices).unwrap();
    let building = asked.as_ref().unwrap_or(&place.buildings[0]);
    let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
    let context = LookUpkeep {
        place,
        quality: &FarmlandQuality::uniform(1000),
        reserved: &vec![0; rules.goods.len()],
        spare,
        salting: None,
    };
    current_joint_projection(rules, building, kind.unwrap(), YEAR, 9, prices, &context).unwrap()
}

/// So many units of one good, and of no other.
pub fn only(rules: &Rules, id: &str, units: u128) -> Vec<Fraction> {
    let mut goods = vec![Fraction::integer(0); rules.goods.len()];
    goods[good_at(rules, id)] = Fraction::integer(units);
    goods
}

pub fn named(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|good| good.id == id).unwrap()
}
