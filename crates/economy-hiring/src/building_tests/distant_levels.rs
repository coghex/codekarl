//! The order of the jobs of levels at a distance.

use super::*;
use crate::fixtures::{good_at, level, without_byproducts};

/// A farm of two turf levels, each with its own job and no tools: `far` at this factor, and `near` on own bog, which
/// makes this much peat in a year.
fn two_turf_levels(far_pm: u16, near_annual: u64) -> (Rules, PlaceState) {
    let (mut rules, mut place) = fixture(100, "oats");
    without_byproducts(&mut rules);
    let peat = good_at(&rules, "peat");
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
        .map(|number| level(number, number, Some("bog"), 13))
        .collect();
    building.level_records[0].ore_factor_pm = far_pm;
    building.employment.fill(Employment::default());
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
        &FarmlandQuality::uniform(1000),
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
    let quality = FarmlandQuality::uniform(1000);
    let forecast = monthly_forecast_values(&rules, &place, 0, def, 8, 31, &quality).unwrap();
    let loss = |loads: i128| ExactRatio::from_signed(-loads * 1000, 1);
    assert_eq!(forecast, [loss(1_800), loss(800)]);
    assert_eq!(ranks(&rules, &place, Some(&forecast)), ["far", "near"]);
}
