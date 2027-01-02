//! Households of grown men beside a camp and a farm (CK-745).

use super::{add_building, hire_kinds, place, shipped, sync_levels};
use crate::{
    PlaceState, Rules,
    population::{Population, Sex},
};

pub const CAMP: (&str, &str) = ("lumber_camp", "fellers");

pub const FARM: (&str, &str) = ("farm", "peasant_labour");

/// The shipped rules, with no limit for the month, nobody leaving work, and `camp` and `farm` places on the first level of each for
/// either sex.
pub fn rules(camp: u16, farm: u16) -> Rules {
    let mut rules = shipped();
    hire_kinds(&mut rules, CAMP.0, &["peasant", "labourer"]);
    rules.hire_pm = 1000;
    rules.leave_pm = 0;
    for ((kind, job), places) in [(CAMP, camp), (FARM, farm)] {
        let building = rules.buildings.iter_mut().find(|b| b.id == kind).unwrap();
        let job = building.methods[0].jobs.iter_mut().find(|j| j.id == job);
        let job = job.unwrap();
        (job.places, job.sex_target, job.sex_max) = (places, None, None);
    }
    rules
}

/// Households of grown men, by kind.
pub fn households(rules: &Rules, all: &[(&str, u64)]) -> PlaceState {
    let mut place = place(rules, all.len());
    for (index, (pop, &(kind, men))) in place.pops.iter_mut().zip(all).enumerate() {
        pop.id = ck_sim::pop_id(index as u64 + 1);
        pop.kind = kind.into();
        pop.cells = Population::default();
        pop.cells.men.adults = men;
        (pop.workers, pop.dependents) = (men, 0);
    }
    place
}

/// One level of a building where each household has so many hands.
pub fn building(rules: &Rules, place: &mut PlaceState, what: (&str, &str), hands: &[u64]) -> usize {
    let index = add_building(rules, place, what.0, 1);
    let building = &mut place.buildings[index];
    building.method_levels[0] = 1;
    sync_levels(rules, building);
    building.wage_offers.insert(what.1.into(), 100_000);
    for (pop, &hands) in hands.iter().enumerate() {
        if hands > 0 {
            assert!(place.buildings[index].employment[pop].add_sex_job(what.1, Sex::Man, hands));
            place.pops[pop].employment[index] = place.buildings[index].employment[pop].clone();
        }
    }
    index
}

/// The hands of each household, which both records must give alike.
pub fn hands(place: &PlaceState, building: usize) -> Vec<u64> {
    let of = |pop: usize| &place.buildings[building].employment[pop];
    (0..place.pops.len())
        .map(|pop| {
            assert_eq!(&place.pops[pop].employment[building], of(pop));
            of(pop).workers
        })
        .collect()
}
