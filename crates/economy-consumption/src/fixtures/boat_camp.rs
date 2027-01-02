//! A place with a camp of levels that cut across the water by boat.

use crate::boat_wear::{set_ways, validate};
use crate::{BuildingState, Date};
use crate::{EconomyState, LandCounts, LevelRecord, Rules};
use ck_economy::fixtures::good_at;
use ck_economy::fixtures::islands::{SHORE, island};
use ck_economy::fixtures::{
    building_state, flatten_pasture, level, prepare_test_people, shipped,
    shipped_production_fixture,
};
use ck_economy::ore_claims::OreReach;
use ck_economy::ore_claims::across_water::{ByGround, CutReach};
use ck_economy::ore_claims::free_ground::CutGround::Forest;
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

/// A place with a camp of levels that all cut across the water by one class of boat, unless a last one stands on own ground.
pub struct Camp {
    pub rules: Rules,
    pub state: EconomyState,
    pub lands: BTreeMap<String, LandCounts>,
}

impl Camp {
    pub fn new(class: &str, across: u32, own: bool) -> Self {
        let mut rules = shipped();
        flatten_pasture(&mut rules);
        let mut shore = SHORE.to_vec();
        shore.extend([14, 15, 16, 17].map(|index| (Forest, index, 1_118, 6_000)));
        let place = island(&rules, ByGround::default(), &[(class, None, &shore)]);
        let mut state = shipped_production_fixture(&rules);
        // The camp stands in for the fixture's farm, and only its peasants work there.
        let levels = across + u32::from(own);
        let mut camp = building_state(&rules, "lumber_camp", levels, 3);
        camp.owner_type = Some("peasant".into());
        camp.employment = vec![crate::Employment::default(); 3];
        camp.units = 5 * levels;
        camp.method_levels = vec![levels];
        camp.level_records = Self::records(&rules, &place, across, own).into();
        let definition = Self::definition(&rules);
        for job in &definition.methods[0].jobs {
            camp.wage_offers.insert(job.id.clone(), 1);
        }
        (camp.method_suitability, camp.herd_grazing_sums) =
            ck_economy::derive_level_sums(&rules, definition, &camp.level_records).unwrap();
        state.places[0].buildings = vec![camp];
        for pop in &mut state.places[0].pops {
            pop.employment = vec![crate::Employment::default()];
        }
        let land = LandCounts {
            land_cells: BTreeMap::from([("forest".into(), 4)]),
            ore_reach: Some(place),
            ..LandCounts::default()
        };
        let lands = BTreeMap::from([(state.places[0].id.clone(), land)]);
        let mut camp = Self {
            rules,
            state,
            lands,
        };
        set_ways(&camp.rules, &camp.lands, &mut camp.state).unwrap();
        camp.staff();
        crate::rehydrate_market_prices(&camp.rules, &mut camp.state).unwrap();
        camp
    }

    pub fn land(&self) -> &LandCounts {
        &self.lands[&self.state.places[0].id]
    }

    pub fn definition(rules: &Rules) -> &crate::BuildingType {
        rules
            .buildings
            .iter()
            .find(|kind| kind.id == "lumber_camp")
            .unwrap()
    }

    fn records(rules: &Rules, place: &OreReach, across: u32, own: bool) -> Vec<LevelRecord> {
        let method = &Self::definition(rules).methods[0];
        let mut reach = CutReach::of(rules, place, method).unwrap();
        let mut records = Vec::new();
        for number in 0..across {
            let cut = reach.level(|_| false).unwrap();
            let held = cut.claim.clone().unwrap().cells;
            reach.without(|cell| held.contains(&cell));
            let mut record = level(number, 0, Some("forest"), 13);
            record.ore_claim = cut.claim;
            record.ore_factor_pm = cut.carriage.factor_pm;
            record.weight_pm = cut.carriage.weight_pm;
            record.boat = cut.boat;
            records.push(record);
        }
        if own {
            records.push(level(across, 0, Some("forest"), 13));
        }
        records
    }

    /// Fills every place of the working levels with the peasants.
    pub fn staff(&mut self) {
        let place = &mut self.state.places[0];
        let camp = &mut place.buildings[0];
        let pools = crate::building_job_pools(Self::definition(&self.rules), camp).unwrap();
        let people: u64 = pools.iter().map(|pool| pool.places).sum();
        let mut job = crate::Employment::default();
        for pool in pools.iter().filter(|pool| pool.places > 0) {
            job.jobs.insert(pool.job.id.clone(), pool.places);
        }
        job.workers = people;
        camp.employment[0] = job.clone();
        place.pops[0].employment[0] = job;
        place.pops[0].workers = place.pops[0].workers.max(people);
        prepare_test_people(place);
    }

    pub fn level(&mut self, level: usize) -> &mut LevelRecord {
        &mut self.state.places[0].buildings[0].level_records[level]
    }
}

impl Camp {
    /// One day's staffed days for the camp, as the tools' schedule gives them out.
    pub fn work(&mut self, people: u64) {
        let camp = &mut self.state.places[0].buildings[0];
        let definition = Self::definition(&self.rules);
        let pools = crate::building_job_pools(definition, camp).unwrap();
        crate::upkeep::schedule_daily(definition, camp, &pools, &[people * 1_000_000], 365)
            .unwrap();
    }

    pub fn building(&self) -> &BuildingState {
        &self.state.places[0].buildings[0]
    }

    pub fn balance(&self, level: usize) -> ExactRatio {
        self.building().level_records[level].boat_wear.days.clone()
    }

    pub fn stock(&mut self, good: &str, units: u64) {
        let good = good_at(&self.rules, good);
        self.state.places[0].buildings[0].stock[good] = units;
    }

    pub fn held(&self, good: &str) -> u64 {
        self.building().stock[good_at(&self.rules, good)]
    }

    /// The game after a save and a load, or what refuses it.
    pub fn loaded(&self, now: Date) -> Result<EconomyState, String> {
        use ck_sim::Canonical;
        let bytes = self.state.to_bytes().unwrap();
        let mut state = EconomyState::from_bytes(&bytes).unwrap();
        set_ways(&self.rules, &self.lands, &mut state)?;
        validate(&self.rules, &state, now)?;
        Ok(state)
    }
}

pub fn part(numerator: u128, denominator: u128) -> ExactRatio {
    ExactRatio::from_unsigned(numerator, denominator)
}
