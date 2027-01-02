//! A building whose jobs are for labourers, for monks or for both (CK-818).

use super::ranked_transfer_fixture;
use crate::{
    BuildingType, PlaceState, Rules,
    population::{Population, Sex},
};

/// The household of labourers.
pub const LABOURER: usize = 0;
/// The household of monks.
pub const MONK: usize = 1;

/// A building with a place in each of three jobs, the best first, that these kinds may hold; and two jobs of the definition, `closed`
/// for labourers and then monks and `shut` for monks, whose last levels are gone. Its people are labourers and monks.
pub struct House {
    pub rules: Rules,
    pub place: PlaceState,
    pub def: BuildingType,
}

impl House {
    /// The three jobs for these kinds.
    pub fn new(jobs: [&[&str]; 3]) -> Self {
        let (mut rules, mut place, mut def) = ranked_transfer_fixture();
        for (method, kinds) in def.methods.iter_mut().zip(jobs) {
            method.jobs[0].pop_types = kinds.iter().map(|&kind| kind.to_owned()).collect();
        }
        for (id, kinds) in [
            ("closed", &["labourer", "clergy"][..]),
            ("shut", &["clergy"]),
        ] {
            let mut method = def.methods[2].clone();
            method.id = id.into();
            method.jobs[0].id = id.into();
            method.jobs[0].pop_types = kinds.iter().map(|&kind| kind.to_owned()).collect();
            for maker in method.made_by.values_mut() {
                *maker = id.into();
            }
            def.methods.push(method);
        }
        let mut buildings = rules.buildings.iter_mut();
        *buildings.find(|item| item.id == def.id).unwrap() = def.clone();
        let goods = rules.goods.len();
        let building = &mut place.buildings[0];
        building.method_levels = vec![1, 1, 1, 0, 0];
        building.production_carries = vec![vec![0; goods]; 5];
        building.method_suitability = vec![vec![1000; goods]; 5];
        place.pops[LABOURER].kind = "labourer".into();
        place.pops[MONK].kind = "clergy".into();
        for pop in &mut place.pops {
            (pop.workers, pop.dependents) = (4, 0);
            pop.cells = Population::default();
            pop.cells.men.adults = 4;
        }
        Self { rules, place, def }
    }

    /// One man more of the household in the job.
    pub fn employ(&mut self, pop: usize, job: &str) {
        let entry = &mut self.place.buildings[0].employment[pop];
        assert!(entry.add_sex_job(job, Sex::Man, 1));
        self.place.pops[pop].employment[0] = entry.clone();
    }

    /// The jobs of the labourers and of the monks.
    pub fn jobs(&self) -> [Vec<&str>; 2] {
        [LABOURER, MONK].map(|pop| {
            let entry = &self.place.buildings[0].employment[pop];
            let rows = entry.jobs.iter();
            rows.flat_map(|(job, &count)| vec![job.as_str(); usize::try_from(count).unwrap()])
                .collect()
        })
    }
}
