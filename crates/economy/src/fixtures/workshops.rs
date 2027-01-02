//! A workshop with its crew, and the first day of its quarter (CK-657).

use std::collections::BTreeMap;

use ck_sim::Date;

use crate::{Employment, PlaceState, Rules, craft_workshop, fixtures, workshop_earnings};

/// A workshop of `kind` with a full crew from the first pop.
pub fn workshop(kind: &str, pops: usize, levels: u32) -> (Rules, PlaceState) {
    let rules = fixtures::shipped();
    let mut place = fixtures::place(&rules, pops);
    let job = &rules
        .buildings
        .iter()
        .find(|definition| definition.id == kind)
        .unwrap()
        .methods[0]
        .jobs[0];
    let mut building = craft_workshop(&rules, pops, kind, levels, Some("isles".into())).unwrap();
    let places = u64::from(job.places) * u64::from(levels);
    building.employment[0] = Employment {
        workers: places,
        jobs: BTreeMap::from([(job.id.clone(), places)]),
        ..Employment::default()
    };
    for (pop, employment) in place.pops.iter_mut().zip(&building.employment) {
        pop.employment.push(employment.clone());
    }
    place.buildings.push(building);
    (rules, place)
}

/// The first day of a quarter: count the one that ended.
pub fn quarter_day(rules: &Rules, place: &mut PlaceState, month: u8) {
    let date = Date {
        year: 769,
        month,
        day: 1,
        hour: 12,
    };
    workshop_earnings::close_quarters(rules, place, date).unwrap();
}
