//! The farm and the demesne of the demographic tests, with few methods and known jobs.

use super::{herd_rules, shipped};
use crate::Rules;

/// Four-method fixture for the existing demographic transition witnesses. Animal-method integration has separate shipped-rule tests.
pub fn demography_fixture_rules() -> Rules {
    let mut rules = herd_rules();
    let shipped = shipped();
    let source = shipped
        .buildings
        .iter()
        .find(|building| building.id == "demesne")
        .unwrap();
    let farm = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    farm.methods.truncate(4);
    let demesne = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "demesne")
        .unwrap();
    let jobs = [
        ("milking", "milkers", 2),
        ("cattle_herding", "herder", 1),
        ("butchering", "butcher", 1),
    ]
    .into_iter()
    .map(|(method, job, places)| {
        let mut value = source
            .methods
            .iter()
            .find(|item| item.id == method)
            .unwrap()
            .jobs
            .iter()
            .find(|item| item.id == job)
            .unwrap()
            .clone();
        value.places = places;
        value
    })
    .collect::<Vec<_>>();
    demesne.methods.truncate(1);
    demesne.methods[0].jobs.extend(jobs);
    rules
}
