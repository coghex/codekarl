//! One who takes a job at a farm with a mill.

use super::*;
use crate::fixtures::{
    level_farms::{hire_at_farm, mill_farm},
    own, shipped,
};

const MONTH: u8 = 9;
const FARM: &[&str] = &["mixed_farming", "brewing", "beekeeping", "hand_milling"];

/// A farm with a field, a brewer and bees, some grain, a mill, and room for one unit more.
struct Farm {
    rules: Rules,
    place: PlaceState,
}

impl Farm {
    fn of(rules: Rules, levels: &[&str]) -> Self {
        let place = mill_farm(&rules, levels);
        Self { rules, place }
    }

    fn employ(&mut self, pop: usize, job: &str, count: u64) {
        hire_at_farm(&mut self.place, pop, job, count);
    }

    fn building(&self) -> &BuildingState {
        &self.place.buildings[0]
    }

    fn def(&self) -> &BuildingType {
        self.rules.building_def("farm").unwrap()
    }

    fn quality(&self) -> FarmlandQuality {
        FarmlandQuality::uniform(self.rules.fertility_reference_pm)
    }
}

/// Who loses his work in the building may take an open place at the mill, but only if there is no other.
#[test]
fn a_released_worker_takes_an_open_mill_last() {
    for (open, paid, takes) in [
        (true, 1_000_000_000, "peasant_labour"),
        (false, 1_000_000_000, "miller"),
        (false, 0, ""),
    ] {
        let mut farm = Farm::of(shipped(), FARM);
        own(&mut farm.place, 0, 0, 0);
        for pool in building_job_pools(farm.def(), farm.building()).unwrap() {
            let kept_open = u64::from(open && pool.job.id == "peasant_labour");
            if pool.job.id != "miller" {
                farm.employ(0, &pool.job.id, pool.places - kept_open);
            }
        }
        let offers = &mut farm.place.buildings[0].wage_offers;
        for offer in offers.values_mut() {
            *offer = 1_000_000_000;
        }
        offers.insert("miller".into(), paid);
        let freed = Freed::worker(0, population::Sex::Man, None);
        let mut buildings = farm.place.buildings.clone();
        offer_released(
            &farm.rules,
            &farm.place.prices_milli,
            &farm.place.pops,
            &mut buildings,
            0,
            farm.def(),
            MONTH,
            30,
            &farm.quality(),
            vec![freed],
            &[false, false],
            None,
            &farm.place.waters,
        )
        .unwrap();
        let before = &farm.building().employment[0].jobs;
        let mut jobs = buildings[0].employment[0].jobs.iter();
        let taken = jobs.find(|(id, count)| before.get(*id) != Some(count));
        let taken = taken.map_or("", |(id, _)| id.as_str());
        assert_eq!(taken, takes, "{open} {paid}");
    }
}
