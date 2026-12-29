//! What a level's distance does on the 1st: the pause decision and the rank of its job read it, the wage offer does not
//! (CK-748).

use super::*;
use crate::population::Sex;

const OWNER: usize = 0;
const HAND: usize = 2;

/// A camp of the peasants with one level whose November is worth 1,000 at the place itself, half of it a by-product, and
/// ten fellers from the household `fellers`, at an offer of 60 each. Tools cost nothing and none are missing.
fn camp(fellers: usize, factor_pm: u16) -> (Rules, PlaceState) {
    let mut rules = crate::fixtures::shipped();
    let method = &mut rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "lumber_camp")
        .unwrap()
        .methods[0];
    method.annual_output = BTreeMap::from([("hardwood".into(), 2)]);
    method.byproducts = BTreeMap::from([("brushwood".into(), 2)]);
    let mut place = crate::fixtures::place(&rules, 3);
    let index = crate::swap_tests::add_building(&rules, &mut place, "lumber_camp", 1);
    assert_eq!(index, 0);
    place.prices_milli.fill(0);
    set_prices(&rules, &mut place, 1000);
    let building = &mut place.buildings[0];
    building.units = 5;
    building.method_levels = vec![1];
    let mut record = crate::tests::level(0, 0, Some("forest"), 13);
    record.ore_factor_pm = factor_pm;
    building.level_records = vec![record].into();
    building.heir = Some(u32::try_from(OWNER).unwrap());
    building.wage_offers = BTreeMap::from([("fellers".into(), 60)]);
    building
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 1000);
    assert!(building.employment[fellers].add_sex_job("fellers", Sex::Man, 10));
    place.pops[fellers].employment[0] = building.employment[fellers].clone();
    (rules, place)
}

/// The price of what the camp makes: its level's month at the place itself.
fn set_prices(rules: &Rules, place: &mut PlaceState, price: u64) {
    for good in ["hardwood", "brushwood"] {
        place.prices_milli[crate::tests::good_at(rules, good)] = price;
    }
}

/// The 1st of November: whether the camp's level is paused after it.
fn paused(rules: &Rules, place: &mut PlaceState) -> bool {
    monthly_pause(rules, place, 11, &crate::FarmlandQuality::uniform(1000)).unwrap();
    place.buildings[0].level_records[0].paused
}

#[test]
fn a_level_whose_part_of_the_month_does_not_pay_its_fellers_is_paused() {
    for (factor, expected) in [(1000, false), (700, false), (500, true)] {
        let (rules, mut place) = camp(HAND, factor);
        assert_eq!(paused(&rules, &mut place), expected, "{factor}");
    }
}

#[test]
fn a_distant_level_that_just_pays_its_fellers_stays_as_it_was() {
    let (rules, mut place) = camp(HAND, 600);
    assert!(!paused(&rules, &mut place));
    place.buildings[0].level_records[0].paused = true;
    assert!(paused(&rules, &mut place));
    // Three tenths of a thousandth above nothing is a profit: the part of the month is not rounded.
    place.prices_milli[crate::tests::good_at(&rules, "hardwood")] = 1001;
    assert!(!paused(&rules, &mut place));
}

#[test]
fn owners_fell_at_any_distance() {
    let (rules, mut place) = camp(OWNER, 500);
    assert!(!paused(&rules, &mut place));
}

#[test]
fn a_distant_level_works_again_when_its_part_pays() {
    let (rules, mut place) = camp(HAND, 500);
    assert!(paused(&rules, &mut place));
    assert_eq!(place.buildings[0].employment[HAND].workers, 0);
    set_prices(&rules, &mut place, 1400);
    assert!(!paused(&rules, &mut place));
}

#[test]
fn the_offer_does_not_read_the_distance() {
    let offers = |factor| {
        let (rules, mut place) = camp(HAND, factor);
        let quality = crate::FarmlandQuality::uniform(1000);
        commit_wage_offers(&rules, &mut place, None, 11, &quality).unwrap();
        place.buildings[0].wage_offers.clone()
    };
    // Two fifths of the month at the place itself, for each of the ten.
    assert_eq!(offers(1000), BTreeMap::from([("fellers".into(), 40)]));
    assert_eq!(offers(500), offers(1000));
}

/// The camp with no tools at all, which makes half, and nothing to pay for them.
fn camp_without_tools(fellers: usize, factor_pm: u16) -> (Rules, PlaceState) {
    let (rules, mut place) = camp(fellers, factor_pm);
    place.buildings[0].recipe_state.pantry_milli.clear();
    (rules, place)
}

#[test]
fn a_camp_without_tools_loses_half_of_what_it_brings_home() {
    for (fellers, offer, factor, expected) in [
        (OWNER, 60, 400, false),
        (HAND, 20, 500, false),
        (HAND, 20, 400, false),
        (HAND, 20, 300, true),
    ] {
        let (rules, mut place) = camp_without_tools(fellers, factor);
        place.buildings[0]
            .wage_offers
            .insert("fellers".into(), offer);
        assert_eq!(paused(&rules, &mut place), expected, "{fellers} {factor}");
    }
}

#[test]
fn the_bill_for_tools_is_paid_in_full_at_any_distance() {
    // 500 brought home, less a tool of 100 opened from the camp's store, against wages of 450 and of 400.
    for (offer, expected) in [(45, true), (40, false)] {
        let (rules, mut place) = camp_without_tools(HAND, 500);
        let tools = crate::tests::good_at(&rules, "iron_tools");
        place.prices_milli[tools] = 100;
        place.buildings[0].stock[tools] = 1;
        place.buildings[0]
            .wage_offers
            .insert("fellers".into(), offer);
        let quality = crate::FarmlandQuality::uniform(1000);
        let def = definition(&rules, &place.buildings[0]).unwrap();
        assert_eq!(
            monthly_forecast_values(&rules, &place, 0, def, 11, 30, &quality).unwrap(),
            [ExactRatio::from_signed(-100, 1)]
        );
        assert_eq!(paused(&rules, &mut place), expected, "{offer}");
    }
}

#[test]
fn the_offer_of_a_camp_without_tools_keeps_the_full_loss() {
    let quality = crate::FarmlandQuality::uniform(1000);
    let payday = |factor, stands_paused| {
        let (rules, mut place) = camp_without_tools(HAND, factor);
        place.buildings[0].level_records[0].paused = stands_paused;
        let forecasts =
            commit_wage_offers_for_days(&rules, &mut place, None, 11, 30, &quality).unwrap();
        let def = definition(&rules, &place.buildings[0]).unwrap();
        // The pause decision reads the same from payday as when it reckons for itself.
        let own = monthly_forecast_values(&rules, &place, 0, def, 11, 30, &quality).unwrap();
        assert_eq!(forecasts[0], own);
        (place.buildings[0].wage_offers["fellers"], forecasts)
    };
    let half = |part: i128| vec![vec![ExactRatio::from_signed(-part, 1)]];
    for stands_paused in [false, true] {
        assert_eq!(payday(1000, stands_paused), (20, half(500)));
        assert_eq!(payday(400, stands_paused), (20, half(200)));
    }
}

/// A farm of two turf levels, each with its own job and no tools: `far` at this factor, and `near` on own bog, which
/// makes this much peat in a year.
fn two_turf_levels(far_pm: u16, near_annual: u64) -> (Rules, PlaceState) {
    let (mut rules, mut place) = fixture(100, "oats");
    crate::fixtures::without_byproducts(&mut rules);
    let peat = crate::tests::good_at(&rules, "peat");
    place.prices_milli[peat] = 1000;
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    let turf = def
        .methods
        .iter()
        .find(|method| method.id == "turf_cutting")
        .unwrap()
        .clone();
    def.methods = [("far", 16_000), ("near", near_annual)]
        .into_iter()
        .map(|(id, annual)| {
            let mut method = turf.clone();
            method.id = id.into();
            method.jobs[0].id = id.into();
            method.annual_output = BTreeMap::from([("peat".into(), annual)]);
            method.made_by = BTreeMap::from([("peat".into(), id.into())]);
            method
        })
        .collect();
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    let building = &mut place.buildings[0];
    building.method_levels = vec![1, 1];
    building.production_carries.truncate(2);
    building.method_suitability.truncate(2);
    building.level_records = (0..2)
        .map(|number| crate::tests::level(number, number, Some("bog"), 13))
        .collect();
    building.level_records[0].ore_factor_pm = far_pm;
    building.employment.fill(crate::Employment::default());
    building.wage_offers = BTreeMap::from([("far".into(), 60), ("near".into(), 60)]);
    (rules, place)
}

/// The order of the farm's jobs in August, with a forecast or, as where people are placed without one, none.
fn ranks(rules: &Rules, place: &PlaceState, forecast: Option<&[ExactRatio]>) -> Vec<String> {
    ranked_jobs(
        rules,
        &place.pops,
        &place.prices_milli,
        &place.buildings[0],
        definition(rules, &place.buildings[0]).unwrap(),
        &[1000, 0, 0],
        8,
        31,
        &crate::FarmlandQuality::uniform(1000),
        forecast,
        &place.waters,
    )
    .unwrap()
}

#[test]
fn a_distant_turf_level_ranks_below_its_like_on_own_bog() {
    let (rules, place) = two_turf_levels(1000, 16_000);
    let alike = ["far", "near"];
    assert_eq!(ranks(&rules, &place, None), alike, "as declared");
    let (rules, place) = two_turf_levels(500, 16_000);
    assert_eq!(ranks(&rules, &place, None), ["near", "far"]);
}

#[test]
fn a_distant_turf_level_without_tools_keeps_its_rank_over_a_poorer_one() {
    // Of 8,000 loads in the month at its place the far level brings home 3,600, and half of that without tools: 1,800. The
    // near one makes 1,600, so 800. With the loss of the full 8,000 the far one would make nothing.
    let (rules, place) = two_turf_levels(450, 3_200);
    let def = definition(&rules, &place.buildings[0]).unwrap();
    let quality = crate::FarmlandQuality::uniform(1000);
    let forecast = monthly_forecast_values(&rules, &place, 0, def, 8, 31, &quality).unwrap();
    let loss = |loads: i128| ExactRatio::from_signed(-loads * 1000, 1);
    assert_eq!(forecast, [loss(1_800), loss(800)]);
    assert_eq!(ranks(&rules, &place, Some(&forecast)), ["far", "near"]);
}
