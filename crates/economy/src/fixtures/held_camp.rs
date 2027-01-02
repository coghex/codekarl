//! A camp whose levels a boat reaches (CK-740).

use super::{add_building, level, two_producers};
use crate::{
    BuildingState, Employment, PlaceState, Rules, building_job_pools, derive_level_sums,
    population::Sex, staffed_production::definition,
};

/// The weight and the factor of a level on the place's own ground.
pub const PLAIN: (u16, u16) = (1000, 1000);

/// Those of a level across 6,000 metres by currach.
pub const HELD: (u16, u16) = (475, 402);

/// Those of a level that a barge reaches.
pub const BARGE: (u16, u16) = (686, 686);

/// A place with a camp of levels of these weights and factors; all but those on the place's own ground have a boat.
pub fn camp(levels: &[(u16, u16)]) -> (Rules, PlaceState, usize) {
    let (rules, mut place) = two_producers(300, "oats");
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.prices_milli.fill(1000);
    place.pops[0].workers = 50;
    place.pops[0].dependents = 10;
    let count = u32::try_from(levels.len()).unwrap();
    let index = add_building(&rules, &mut place, "lumber_camp", count);
    let camp = &mut place.buildings[index];
    camp.owner_type = Some("peasant".into());
    camp.units = 5 * count;
    camp.method_levels = vec![count];
    camp.level_records = (0..count)
        .zip(levels)
        .map(|(number, &(weight_pm, factor_pm))| {
            let mut record = level(number, 0, Some("forest"), 13);
            record.weight_pm = weight_pm;
            record.ore_factor_pm = factor_pm;
            record.boat = ((weight_pm, factor_pm) != PLAIN).then_some(0);
            record
        })
        .collect();
    let def = definition(&rules, camp).unwrap();
    (camp.method_suitability, camp.herd_grazing_sums) =
        derive_level_sums(&rules, def, &camp.level_records).unwrap();
    (rules, place, index)
}

/// The camp's places.
pub fn places(rules: &Rules, camp: &BuildingState) -> u64 {
    let def = definition(rules, camp).unwrap();
    building_job_pools(def, camp).unwrap()[0].places
}

/// So many fellers, and nobody else at the camp.
/// Employs so many of the place's peasants as fellers.
pub fn employ(place: &mut PlaceState, camp: usize, people: u64) {
    let entry = &mut place.buildings[camp].employment[0];
    *entry = Employment::default();
    assert!(entry.add_sex_job("fellers", Sex::Man, people));
    place.pops[0].employment[camp] = place.buildings[camp].employment[0].clone();
}
