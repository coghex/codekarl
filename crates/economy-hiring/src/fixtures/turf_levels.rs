//! A farm with a near and a distant level of turf.

use crate::job_ranking::ranked_jobs;
use ck_economy::fixtures::{good_at, level, without_byproducts};
use ck_economy::internal::hiring::staffed_production::definition;
use ck_economy::{Employment, FarmlandQuality, PlaceState, Rules};
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

/// A farm of two turf levels, each with its own job and no tools: `far` at this factor, and `near` on own bog, which
/// makes this much peat in a year.
pub fn two_turf_levels(far_pm: u16, near_annual: u64) -> (Rules, PlaceState) {
    let (mut rules, mut place) = ck_economy::fixtures::two_producers(100, "oats");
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
pub fn ranks(rules: &Rules, place: &PlaceState, forecast: Option<&[ExactRatio]>) -> Vec<String> {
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
