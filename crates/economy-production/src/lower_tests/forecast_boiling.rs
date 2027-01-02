//! Boilers in the forecast of a year, on the fuel that homes can spare (CK-809).

use crate::fixtures::boilers::{named, only, roomy, year};
use crate::fixtures::good_at;
use crate::fixtures::level_farms::boiler_farm as farm;
use crate::forecast::joint_projection::{JointProjection, LookUpkeep, current_joint_projection};
use crate::fuel::after_homes::{asked, weighed};
use crate::recipe::monthly_projection::monthly_recipe_values;
use ck_economy::fractions::{Fraction, SignedFraction};
use ck_economy::internal::fuel::after_homes::set_weighed;
use ck_economy::{FarmlandQuality, PlaceState, Rules};
use ck_sim::exact_ratio::ExactRatio;

const YEAR: u16 = 768;

/// The tallow of twelve months, in units, on the answer that `place` gives today.
fn a_year(rules: &Rules, place: &PlaceState) -> Fraction {
    let prices = &place.prices_milli;
    let asked = asked(rules, place, 0, YEAR, prices).unwrap();
    let building = asked.as_ref().unwrap_or(&place.buildings[0]);
    let kind = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let context = LookUpkeep {
        place,
        quality: &FarmlandQuality::uniform(1000),
        reserved: &vec![0; rules.goods.len()],
        spare: &[],
        salting: None,
    };
    let run = || {
        current_joint_projection(rules, building, kind, YEAR, 9, prices, &context)
            .unwrap()
            .output[named(rules, "tallow")]
        .clone()
    };
    // A second run starts from the same allowance.
    let made = run();
    assert_eq!(made, run());
    made
}

/// A year of the farm's work on today's answer.
fn projected(rules: &Rules, place: &PlaceState) -> JointProjection {
    let prices = &place.prices_milli;
    let asked = asked(rules, place, 0, YEAR, prices).unwrap();
    let building = asked.as_ref().unwrap_or(&place.buildings[0]);
    let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
    let context = LookUpkeep {
        place,
        quality: &FarmlandQuality::uniform(1000),
        reserved: &vec![0; rules.goods.len()],
        spare: &[],
        salting: None,
    };
    current_joint_projection(rules, building, kind.unwrap(), YEAR, 9, prices, &context).unwrap()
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
fn ck809_one_free_load_fires_no_more_than_its_batches_in_a_year() {
    let (rules, place) = farm(&["bone_boiling"], 1);
    let made = a_year(&rules, &place);
    // 1,000 thousandths of heat at 272 a batch: 3.68 pounds, whatever the bones.
    assert!(made.cmp(&Fraction::integer(3)).is_gt());
    assert!(made.cmp(&Fraction::ratio(1000, 272)).is_le());
}

#[test]
fn ck809_brushwood_still_to_come_lights_no_boiler() {
    let (rules, place) = farm(&["mixed_farming", "bone_boiling"], 0);
    assert_eq!(a_year(&rules, &place), Fraction::integer(0));
    let (rules, place) = farm(&["mixed_farming", "bone_boiling"], 1);
    assert!(
        a_year(&rules, &place)
            .cmp(&Fraction::ratio(1000, 272))
            .is_le()
    );
}

#[test]
fn ck809_a_cold_owner_stops_the_boiler_for_the_whole_look() {
    let (rules, mut place) = farm(&["bone_boiling"], 500);
    assert!(a_year(&rules, &place).cmp(&Fraction::integer(100)).is_gt());
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.hearth_milli = 0;
    assert_eq!(a_year(&rules, &place), Fraction::integer(0));
}

#[test]
fn ck809_the_boilers_job_is_ranked_by_todays_spare_fuel() {
    let (rules, mut place) = farm(&["bone_boiling"], 500);
    let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
    let month = |place: &PlaceState| {
        let prices = &place.prices_milli;
        let mut building = place.buildings[0].clone();
        let spare = weighed(&rules, place, 0, YEAR, prices).unwrap();
        set_weighed(&mut building, spare);
        monthly_recipe_values(&rules, kind.unwrap(), &building, 9, 30, prices)
            .unwrap()
            .remove(0)
    };
    assert!(month(&place) > ExactRatio::ZERO);
    place.pops[0].consumption.hearth_milli = 0;
    place.pops[0].stock.fill(0);
    assert_eq!(month(&place), ExactRatio::ZERO);
}

#[test]
fn ck809_a_look_pays_for_the_wood_burnt_and_not_for_the_load_opened() {
    let (rules, mut whole) = farm(&["bone_boiling"], 1);
    // One batch and no more: twenty pounds of bone.
    whole.buildings[0].stock[named(&rules, "bone")] = 20;
    let mut open = whole.clone();
    open.buildings[0].stock[named(&rules, "hardwood")] = 0;
    open.buildings[0]
        .recipe_state
        .pantry_milli
        .insert("hardwood".to_owned(), 1000);
    let price = |place: &PlaceState, id: &str| u128::from(place.prices_milli[named(&rules, id)]);
    let mut bare = whole.clone();
    bare.buildings[0].stock[named(&rules, "bone")] = 0;
    let upkeep = projected(&rules, &bare).debit;
    for place in [&whole, &open] {
        let year = projected(&rules, place);
        assert_eq!(year.output[named(&rules, "tallow")], Fraction::integer(1));
        let bone = Fraction::integer(20 * price(place, "bone"));
        let wood = Fraction::ratio(272 * price(place, "hardwood"), 1000);
        assert_eq!(year.debit.saturating_sub(&upkeep), bone.add(&wood));
        assert_eq!(year.burnt_heat, Fraction::ratio(272, 1000));
        // The load that it opens is not among the goods that the building uses, for its heat is counted already.
        assert_eq!(year.used[named(&rules, "hardwood")], 0);
    }
    // Dear wood turns the batch into a loss, opened before or not.
    let gain = |place: &PlaceState| {
        let year = projected(&rules, place);
        let made = Fraction::integer(price(place, "tallow"));
        SignedFraction::difference(&made, &year.debit.saturating_sub(&upkeep)).positive()
    };
    assert!(gain(&whole) && gain(&open));
    for place in [&mut whole, &mut open] {
        place.prices_milli[named(&rules, "hardwood")] *= 5;
    }
    assert!(!gain(&whole) && !gain(&open));
}
