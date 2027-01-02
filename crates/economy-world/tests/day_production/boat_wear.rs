//! Whole-day boat-wear tests (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use ck_economy::internal::testing::{
    add_boat_wear_day, boat_wear_days, boat_wear_way, level_all_places, set_boat_wear_days,
    take_boat_wear_way,
};
use ck_economy_consumption::internal::testing::boat_wear_due_days;
use ck_economy_world::boat_wear as econ_boat_wear;
use ck_economy_world::daily_ledger::Phase;
use ck_economy_world::fixtures::islands::{SHORE, island};
use ck_economy_world::ore_claims::OreReach;
use ck_economy_world::ore_claims::across_water::{ByGround, CutReach};
use ck_economy_world::ore_claims::free_ground::CutGround::Forest;
use ck_sim::exact_ratio::ExactRatio;

use super::*;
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
        camp.employment = vec![Employment::default(); 3];
        camp.units = 5 * levels;
        camp.method_levels = vec![levels];
        camp.level_records = Self::records(&rules, &place, across, own).into();
        let definition = Self::definition(&rules);
        for job in &definition.methods[0].jobs {
            camp.wage_offers.insert(job.id.clone(), 1);
        }
        (camp.method_suitability, camp.herd_grazing_sums) =
            derive_level_sums(&rules, definition, &camp.level_records).unwrap();
        state.places[0].buildings = vec![camp];
        for pop in &mut state.places[0].pops {
            pop.employment = vec![Employment::default()];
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
        econ_boat_wear::set_ways(&camp.rules, &camp.lands, &mut camp.state).unwrap();
        camp.staff();
        rehydrate_market_prices(&camp.rules, &mut camp.state).unwrap();
        camp
    }

    fn definition(rules: &Rules) -> &BuildingType {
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
    fn staff(&mut self) {
        let place = &mut self.state.places[0];
        let camp = &mut place.buildings[0];
        let pools = building_job_pools(Self::definition(&self.rules), camp).unwrap();
        let people: u64 = pools.iter().map(|pool| pool.places).sum();
        let mut job = Employment::default();
        for pool in pools.iter().filter(|pool| pool.places > 0) {
            job.jobs.insert(pool.job.id.clone(), pool.places);
        }
        job.workers = people;
        camp.employment[0] = job.clone();
        place.pops[0].employment[0] = job;
        place.pops[0].workers = place.pops[0].workers.max(people);
        prepare_test_people(place);
    }

    /// One day's staffed days for the camp, as the tools' schedule gives them out.
    fn work(&mut self, people: u64) {
        let camp = &mut self.state.places[0].buildings[0];
        let definition = Self::definition(&self.rules);
        let pools = building_job_pools(definition, camp).unwrap();
        upkeep::schedule_daily(definition, camp, &pools, &[people * 1_000_000], 365).unwrap();
    }

    fn noon(&mut self, date: Date) -> ProductionLedger {
        run_daily_economy_with_land(
            &self.rules,
            &mut self.state,
            date,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &self.lands,
        )
        .unwrap()
    }

    fn building(&self) -> &BuildingState {
        &self.state.places[0].buildings[0]
    }

    pub(crate) fn level(&mut self, level: usize) -> &mut LevelRecord {
        &mut self.state.places[0].buildings[0].level_records[level]
    }

    fn balance(&self, level: usize) -> ExactRatio {
        boat_wear_days(&self.building().level_records[level])
    }

    fn worn_hours(&self) -> ExactRatio {
        let record = &self.building().level_records[0];
        let method = &Self::definition(&self.rules).methods[0];
        let due = boat_wear_due_days(&self.rules, method, record)
            .unwrap()
            .unwrap();
        self.balance(0) / due * ExactRatio::from(2_880)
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
        econ_boat_wear::set_ways(&self.rules, &self.lands, &mut state)?;
        econ_boat_wear::validate(&self.rules, &state, now)?;
        Ok(state)
    }
}

fn due() -> ExactRatio {
    part(29_160, 7)
}

#[test]
fn a_months_work_and_the_new_year_add_up_to_the_boats_hours() {
    let mut camp = Camp::new("currach", 1, false);
    let way = boat_wear_way(camp.level(0)).unwrap();
    assert_eq!((way.under_way, way.cycle), (7_000, 27_000));
    let method = &Camp::definition(&camp.rules).methods[0];
    let record = &camp.building().level_records[0];
    assert_eq!(level_all_places(record, method), Some(9));
    assert_eq!(
        boat_wear_due_days(&camp.rules, method, record).unwrap(),
        Some(due())
    );
    for (people, staffed, hours) in [(9, 270, part(560, 3)), (6, 180, part(1_120, 9))] {
        set_boat_wear_days(camp.level(0), ExactRatio::ZERO);
        for _ in 0..30 {
            camp.work(people);
        }
        assert_eq!(camp.balance(0), days(staffed));
        assert_eq!(camp.worn_hours(), hours);
    }

    // Six and two thirds a day: each day's part of a millionth is dropped.
    set_boat_wear_days(camp.level(0), ExactRatio::ZERO);
    for _ in 0..3 {
        add_boat_wear_day(camp.level(0), &part(20, 3));
    }
    assert_eq!(camp.balance(0), part(19_999_998, 1_000_000));

    // The tools' counter starts again on 1 January; the boat's does not.
    set_boat_wear_days(camp.level(0), ExactRatio::ZERO);
    for _ in 0..31 {
        camp.work(9);
    }
    assert_eq!(camp.balance(0), days(279));
    assert_eq!(camp.worn_hours(), part(1_736, 9));
    camp.noon(at(769, 1, 1));
    assert!(camp.balance(0) <= days(288));
    let worked = &camp.building().level_records[0].upkeep_year["tools"];
    assert!(worked.worker_days_micro <= 9_000_000);
    set_boat_wear_days(camp.level(0), days(288));
    for _ in 2..=31 {
        camp.work(9);
    }
    assert_eq!(camp.balance(0), days(558));
}

#[test]
fn a_hide_is_taken_once_on_the_1st_and_the_level_works_on() {
    let mut camp = Camp::new("currach", 1, false);
    set_boat_wear_days(camp.level(0), days(4_160));
    camp.work(9);
    let before = camp.balance(0);
    assert!(before >= due());
    camp.stock("hides", 1);
    let ledger = camp.noon(at(769, 1, 1));
    let hides = good_at(&camp.rules, "hides");
    let day = ledger.places[0].daily.as_ref().unwrap();
    assert!(day.segments.iter().all(daily_ledger::Segment::reconciles));
    let paid: Vec<_> = day
        .segments
        .iter()
        .filter_map(|segment| Some((segment.phase, segment.left.get("boat wear")?[hides])))
        .collect();
    assert_eq!(paid, [(Phase::Payday, 1)]);
    assert_eq!(
        (ledger.boat_wear[hides], ledger.places[0].boat_wear[hides]),
        (1, 1)
    );
    assert_eq!(camp.held("hides"), 0);
    let worked = &camp.building().level_records[0].upkeep_year["tools"];
    let today = part(worked.worker_days_micro.into(), 1_000_000);
    assert!(today > ExactRatio::ZERO);
    assert_eq!(camp.balance(0), before - due() + today);
    assert!(!camp.level(0).paused);
}

#[test]
fn without_a_hide_the_boat_stays_home_until_one_is_there_and_its_season_comes() {
    // A second level stands on own ground and has no boat.
    let mut camp = Camp::new("currach", 1, true);
    let record = camp.level(0).clone();
    set_boat_wear_days(camp.level(0), due());
    let wood = good_at(&camp.rules, "hardwood");
    camp.noon(at(769, 1, 1));
    let working = |camp: &Camp| -> Vec<bool> {
        let levels = &camp.building().level_records;
        levels.iter().map(|record| !record.paused).collect()
    };
    assert_eq!(working(&camp), [false, true]);
    assert_eq!(camp.balance(0), due());
    let level = camp.level(0).clone();
    assert_eq!(
        (
            level.ore_factor_pm,
            level.weight_pm,
            level.boat,
            &level.ore_claim
        ),
        (
            record.ore_factor_pm,
            record.weight_pm,
            record.boat,
            &record.ore_claim
        )
    );
    let pools = building_job_pools(Camp::definition(&camp.rules), camp.building()).unwrap();
    assert_eq!(pools.iter().map(|pool| pool.places).sum::<u64>(), 10);
    assert!(camp.building().employment[0].workers <= 10);

    // Alone, it makes nothing and hires nobody.
    let mut alone = Camp::new("currach", 1, false);
    set_boat_wear_days(alone.level(0), due());
    for day in 1..=2 {
        assert_eq!(alone.noon(at(769, 1, day)).produced[wood], 0);
        assert_eq!(alone.building().employment[0].workers, 0);
    }

    // Saved and loaded in arrears, it is the same game.
    {
        use ck_sim::Canonical;
        let loaded = camp.loaded(at(769, 1, 2)).unwrap();
        assert_eq!(loaded.places[0].buildings, camp.state.places[0].buildings);
        assert_eq!(loaded.to_bytes().unwrap(), camp.state.to_bytes().unwrap());
    }

    // Without wood a level is worth nothing and offers nothing, so it stays as it is, and paused, it waits for November.
    camp.level(1).paused = true;
    let definition = Camp::definition(&camp.rules);
    let building = &mut camp.state.places[0].buildings[0];
    (building.method_suitability, building.herd_grazing_sums) =
        derive_level_sums(&camp.rules, definition, &building.level_records).unwrap();
    building.employment[0] = Employment::default();
    camp.state.places[0].pops[0].employment[0] = Employment::default();
    camp.noon(at(769, 3, 1));
    assert_eq!(working(&camp), [false, false]);
    camp.stock("hides", 1);
    camp.noon(at(769, 4, 1));
    assert_eq!((camp.held("hides"), camp.balance(0)), (0, ExactRatio::ZERO));
    assert_eq!(working(&camp), [false, false]);
    for month in 5..=11 {
        camp.noon(at(769, month, 1));
        assert_eq!(working(&camp), [month == 11; 2], "{month}");
    }
}

#[test]
fn an_abandoned_camps_owing_boat_stays_home_for_whoever_comes() {
    let mut camp = Camp::new("currach", 2, false);
    let place = &mut camp.state.places[0];
    place.buildings[0].abandoned = true;
    place.buildings[0].employment[0] = Employment::default();
    place.pops[0].employment[0] = Employment::default();
    set_boat_wear_days(camp.level(0), due() + days(100));
    set_boat_wear_days(camp.level(1), due() - days(1));
    camp.noon(at(769, 1, 1));
    assert_eq!((camp.level(0).paused, camp.level(1).paused), (true, false));
    assert_eq!(camp.balance(0), due() + days(100));
    // Somebody takes the camp up that afternoon: the save is still one the game has reached.
    camp.state.places[0].buildings[0].abandoned = false;
    camp.staff();
    let afternoon = Date {
        hour: 13,
        ..at(769, 1, 1)
    };
    assert!(camp.loaded(afternoon).is_ok());
    assert_eq!(camp.building().employment[0].workers, 9);
}

#[test]
fn of_two_levels_due_the_earlier_has_the_one_hide() {
    let mut camp = Camp::new("currach", 2, false);
    for level in 0..2 {
        set_boat_wear_days(camp.level(level), due());
    }
    camp.stock("hides", 1);
    camp.noon(at(769, 1, 1));
    assert_eq!(camp.held("hides"), 0);
    assert_eq!((camp.level(0).paused, camp.level(1).paused), (false, true));
    assert!(camp.balance(0) <= days(9));
    assert_eq!(camp.balance(1), due());
}

#[test]
fn a_noon_that_knows_the_land_works_out_a_missing_way_and_one_that_does_not_counts_nothing() {
    let mut camp = Camp::new("currach", 1, false);
    let way = take_boat_wear_way(camp.level(0));
    let mut elsewhere = camp.state.clone();
    run_daily_economy(&camp.rules, &mut elsewhere, at(769, 1, 1)).unwrap();
    let record = &elsewhere.places[0].buildings[0].level_records[0];
    assert_eq!(boat_wear_days(record), ExactRatio::ZERO);
    assert!(!record.paused);
    assert!(econ_boat_wear::validate(&camp.rules, &camp.state, at(769, 1, 1)).is_err());
    // The way is no part of the state that two games are compared by.
    let mut known = camp.state.clone();
    econ_boat_wear::set_ways(&camp.rules, &camp.lands, &mut known).unwrap();
    assert_eq!(known, camp.state);
    camp.noon(at(769, 1, 1));
    assert_eq!(boat_wear_way(camp.level(0)), way);
    assert!(camp.balance(0) > ExactRatio::ZERO);
}
