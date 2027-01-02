//! The wear of level boats through the days, the 1st of the month, saves and losses. The level by currach has nine places, 7,000
//! thousandths of an hour under way and a cycle of 27,000: its hide is due after 29,160/7 staffed days.

use std::collections::BTreeMap;

use super::*;
use crate::ore_claims::OreReach;
use crate::ore_claims::across_water::tests::{SHORE, boat, island};
use crate::ore_claims::across_water::{ByGround, CutReach};
use crate::ore_claims::free_ground::CutGround::Forest;
use crate::tests::good_at;

/// A place with a camp of levels that all cut across the water by one class of boat, unless a last one stands on own ground.
pub(crate) struct Camp {
    pub(crate) rules: Rules,
    pub(crate) state: EconomyState,
    lands: BTreeMap<String, LandCounts>,
}

fn days(whole: u128) -> ExactRatio {
    ExactRatio::from(whole)
}

pub(crate) fn part(numerator: u128, denominator: u128) -> ExactRatio {
    ExactRatio::from_unsigned(numerator, denominator)
}

fn at(year: u16, month: u8, day: u8) -> Date {
    Date {
        year,
        month,
        day,
        hour: 12,
    }
}

impl Camp {
    pub(crate) fn new(class: &str, across: u32, own: bool) -> Self {
        let mut rules = crate::fixtures::shipped();
        crate::tests::flatten_pasture(&mut rules);
        let mut shore = SHORE.to_vec();
        shore.extend([14, 15, 16, 17].map(|index| (Forest, index, 1_118, 6_000)));
        let place = island(&rules, ByGround::default(), &[(class, None, &shore)]);
        let mut state = crate::tests::shipped_production_fixture(&rules);
        // The camp stands in for the fixture's farm, and only its peasants work there.
        let levels = across + u32::from(own);
        let mut camp = crate::swap_tests::building_state(&rules, "lumber_camp", levels, 3);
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
            crate::derive_level_sums(&rules, definition, &camp.level_records).unwrap();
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

    pub(crate) fn land(&self) -> &LandCounts {
        &self.lands[&self.state.places[0].id]
    }

    fn definition(rules: &Rules) -> &crate::BuildingType {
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
            let mut record = crate::tests::level(number, 0, Some("forest"), 13);
            record.ore_claim = cut.claim;
            record.ore_factor_pm = cut.carriage.factor_pm;
            record.weight_pm = cut.carriage.weight_pm;
            record.boat = cut.boat;
            records.push(record);
        }
        if own {
            records.push(crate::tests::level(across, 0, Some("forest"), 13));
        }
        records
    }

    /// Fills every place of the working levels with the peasants.
    fn staff(&mut self) {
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
        crate::tests::prepare_test_people(place);
    }

    /// One day's staffed days for the camp, as the tools' schedule gives them out.
    fn work(&mut self, people: u64) {
        let camp = &mut self.state.places[0].buildings[0];
        let definition = Self::definition(&self.rules);
        let pools = crate::building_job_pools(definition, camp).unwrap();
        crate::upkeep::schedule_daily(definition, camp, &pools, &[people * 1_000_000], 365)
            .unwrap();
    }

    fn building(&self) -> &BuildingState {
        &self.state.places[0].buildings[0]
    }

    pub(crate) fn level(&mut self, level: usize) -> &mut LevelRecord {
        &mut self.state.places[0].buildings[0].level_records[level]
    }

    fn balance(&self, level: usize) -> ExactRatio {
        self.building().level_records[level].boat_wear.days.clone()
    }

    fn stock(&mut self, good: &str, units: u64) {
        let good = good_at(&self.rules, good);
        self.state.places[0].buildings[0].stock[good] = units;
    }

    fn held(&self, good: &str) -> u64 {
        self.building().stock[good_at(&self.rules, good)]
    }

    /// The game after a save and a load, or what refuses it.
    fn loaded(&self, now: Date) -> Result<EconomyState, String> {
        use ck_sim::Canonical;
        let bytes = self.state.to_bytes().unwrap();
        let mut state = EconomyState::from_bytes(&bytes).unwrap();
        set_ways(&self.rules, &self.lands, &mut state)?;
        validate(&self.rules, &state, now)?;
        Ok(state)
    }
}

#[test]
fn a_loaded_balance_is_no_more_than_the_months_noons_allow() {
    let mut camp = Camp::new("currach", 1, false);
    let evening = |day| Date {
        hour: 13,
        ..at(768, 12, day)
    };
    camp.level(0).boat_wear.days = days(4_300);
    assert!(camp.loaded(evening(15)).is_ok());
    assert!(camp.loaded(at(768, 12, 15)).is_err(), "before that noon");
    camp.work(9);
    assert_eq!(camp.balance(0), days(4_309));
    assert!(camp.loaded(evening(16)).is_ok());
    camp.level(0).boat_wear.days = days(4_301);
    let refused = camp.loaded(evening(15)).unwrap_err();
    assert!(refused.contains("more days than there were"), "{refused}");
    // A fraction that no game reaches, though small, would outgrow the save of the day after.
    let long = ExactRatio::new(1.into(), (num_bigint::BigInt::from(1) << 16_383) + 1);
    camp.level(0).boat_wear.days = long;
    let refused = camp.loaded(evening(15)).unwrap_err();
    assert!(refused.contains("whole millionths"), "{refused}");
    camp.level(0).boat_wear.days = part(4_300 * 7 + 1, 7);
    assert!(camp.loaded(evening(15)).is_ok());
    camp.level(0).boat_wear.days = part(4_300 * 3 + 1, 3);
    assert!(camp.loaded(evening(15)).is_err());
    // Before the noon of a 1st the month before has not been settled.
    camp.level(0).boat_wear.days = days(4_444);
    assert!(camp.loaded(at(769, 1, 1)).is_ok());
    assert!(
        camp.loaded(Date {
            hour: 13,
            ..at(769, 1, 1)
        })
        .is_err()
    );
    camp.level(0).boat_wear.days = days(5_820);
    for month in 1..=12 {
        assert!(camp.loaded(at(769, month, 28)).is_err());
    }
    camp.level(0).paused = true;
    camp.level(0).boat_wear.days = days(4_444);
    assert!(camp.loaded(evening(2)).is_ok());
    camp.level(0).boat_wear.days = days(4_445);
    assert!(camp.loaded(evening(2)).is_err());
}

#[test]
fn a_barge_takes_hardwood_and_a_way_without_metres_nothing() {
    let mut camp = Camp::new("barge", 1, false);
    let way = Some(BoatWay {
        under_way: 0,
        cycle: 20_000,
    });
    // It keeps no balance: not of a day's work, and a save with a millionth is refused.
    camp.level(0).boat_wear.way = way;
    camp.work(10);
    assert_eq!(camp.balance(0), ExactRatio::ZERO);
    let now = at(769, 1, 5);
    assert_eq!(validate(&camp.rules, &camp.state, now), Ok(()));
    camp.level(0).boat_wear.days = part(1, 1_000_000);
    assert!(validate(&camp.rules, &camp.state, now).is_err());
    let barge = boat(&camp.rules, "barge");
    assert_eq!(camp.level(0).boat, barge);
    camp.level(0).boat_wear.days = days(4_000);
    let locks =
        crate::contracts::PlaceEstateLocks::snapshot(&camp.state.places[0], &camp.state.contracts)
            .unwrap();
    let wood = good_at(&camp.rules, "hardwood");
    camp.stock("hardwood", 5);
    let mut taken = vec![0; camp.rules.goods.len()];
    settle(&camp.rules, &mut camp.state.places[0], &locks, &mut taken).unwrap();
    assert_eq!((camp.held("hardwood"), taken[wood]), (5, 0));
    set_ways(&camp.rules, &camp.lands, &mut camp.state).unwrap();
    // Four loads for 4,000 staffed days: each is due after 720 x 10 x 31,667 / (24 x 11,667).
    settle(&camp.rules, &mut camp.state.places[0], &locks, &mut taken).unwrap();
    let due = part(720 * 10 * 31_667, 24 * 11_667);
    let paid = (days(4_000) / &due).floor();
    assert_eq!(camp.balance(0), days(4_000) - &paid * &due);
    assert_eq!(days(taken[wood].into()), paid);
    assert_eq!(camp.held("hardwood") + taken[wood], 5);
}
