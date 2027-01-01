//! Worker placement.

use super::*;

#[test]
fn released_sex_jobs_use_the_frozen_recipe_forecast_for_ranking() {
    use crate::population::Sex;
    let (rules, mut place, def) = ranked_transfer_fixture();
    place.pops[0].workers = 1;
    let man = || Freed {
        pop: 0,
        sex: Sex::Man,
        job: None,
    };
    let prices = place.prices_milli.clone();
    let mut fresh = place.buildings.clone();
    let mut frozen = fresh.clone();
    offer_released(
        &rules,
        &prices,
        &place.pops,
        &mut fresh,
        0,
        &def,
        1,
        31,
        &crate::FarmlandQuality::uniform(1000),
        vec![man()],
        &[true, false],
        None,
        &place.waters,
    )
    .unwrap();
    let forecast = vec![
        ExactRatio::ZERO,
        ExactRatio::from(1_000_000_000_000_i64),
        ExactRatio::ZERO,
    ];
    offer_released(
        &rules,
        &prices,
        &place.pops,
        &mut frozen,
        0,
        &def,
        1,
        31,
        &crate::FarmlandQuality::uniform(1000),
        vec![man()],
        &[true, false],
        Some(&forecast),
        &place.waters,
    )
    .unwrap();
    assert_eq!(fresh[0].employment[0].jobs.get("high"), Some(&1));
    assert_eq!(frozen[0].employment[0].jobs.get("middle"), Some(&1));
}

#[test]
fn placement_moves_the_lowest_ranked_source_first() {
    let (rules, mut place, def) = ranked_transfer_fixture();
    place.buildings[0].employment[0]
        .jobs
        .insert("middle".into(), 1);
    place.buildings[0].employment[1]
        .jobs
        .insert("low".into(), 1);
    for (pop, entry) in place
        .pops
        .iter_mut()
        .zip(&mut place.buildings[0].employment)
    {
        entry.workers = entry.jobs.values().sum();
        pop.employment[0] = entry.clone();
    }
    place_internal(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings,
        &def,
        0,
        1,
        &crate::FarmlandQuality::uniform(1000),
        &[],
    )
    .unwrap();
    assert_eq!(
        place.buildings[0].employment[0].jobs.get("middle"),
        Some(&1)
    );
    assert_eq!(place.buildings[0].employment[1].jobs.get("high"), Some(&1));
}

#[test]
fn placement_keeps_held_workers_and_respects_the_destination_sex_limit() {
    use crate::{SexCounts, SexShares, population::Sex};
    let (rules, mut place, mut def) = ranked_transfer_fixture();
    def.methods[0].jobs[0].sex_max = Some(SexShares {
        men: 0,
        women: 1000,
    });
    let entry = &mut place.buildings[0].employment[0];
    assert!(entry.add_sex_job("low", Sex::Man, 1));
    assert!(entry.add_sex_job("low", Sex::Woman, 2));
    place.pops[0].workers = 3;
    place.pops[0].employment[0] = entry.clone();
    let held = vec![BTreeMap::from([(
        "low".into(),
        SexCounts { men: 0, women: 1 },
    )])];
    place_internal(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings,
        &def,
        0,
        1,
        &crate::FarmlandQuality::uniform(1000),
        &held,
    )
    .unwrap();
    let entry = &place.buildings[0].employment[0];
    assert_eq!(entry.sex_jobs["high"], SexCounts { men: 0, women: 1 });
    assert_eq!(entry.sex_jobs["middle"], SexCounts { men: 1, women: 0 });
    assert_eq!(entry.sex_jobs["low"], SexCounts { men: 0, women: 1 });
    assert!(entry.sex_totals_valid());
    assert_eq!(place.pops[0].employment[0], *entry);
    let mut invalid = place.buildings[0].clone();
    invalid.employment[0].sex_jobs.clear();
    let pools = level_job_pools(&def, &invalid.method_levels).unwrap();
    let high = pools.iter().find(|pool| pool.job.id == "high").unwrap();
    assert!(transfer_sex(&invalid, "low", high, 0, &[], true).is_err());
}

#[test]
fn switch_settlement_keeps_sex_rosters_and_offers_released_workers_places() {
    use crate::population::Sex;
    let (rules, mut place, def) = ranked_transfer_fixture();
    assert!(place.buildings[0].employment[0].add_sex_job("low", Sex::Man, 2));
    assert!(place.buildings[0].employment[1].add_sex_job("low", Sex::Woman, 1));
    place.pops[0].workers = 2;
    place.pops[1].workers = 1;
    let when = ck_sim::GameTime::from_date(Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 12,
    })
    .unwrap();
    settle_sex_jobs(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings,
        &mut place.trade,
        &def,
        0,
        &place.id,
        when,
        42,
        1,
        &crate::FarmlandQuality::uniform(1000),
        None,
        &place.waters,
    )
    .unwrap();
    assert!(
        place.buildings[0]
            .employment
            .iter()
            .all(crate::Employment::sex_totals_valid)
    );
    assert_eq!(
        place.buildings[0]
            .employment
            .iter()
            .map(|entry| entry.workers)
            .sum::<u64>(),
        3
    );
    assert_eq!(
        place.buildings[0]
            .employment
            .iter()
            .map(|entry| entry.jobs.get("low").copied().unwrap_or(0))
            .sum::<u64>(),
        1
    );
    for (pop, entry) in place.pops.iter().zip(&place.buildings[0].employment) {
        assert_eq!(&pop.employment[0], entry);
    }
}

#[test]
fn switch_settlement_flags_the_newest_held_place_before_a_home_worker() {
    use crate::{
        away::AwayRow,
        population::Sex,
        trade_data::{Hands, Job, JobKind},
    };
    let (rules, mut place, mut def) = ranked_transfer_fixture();
    def.methods[2].jobs[0].places = 2;
    assert!(place.buildings[0].employment[0].add_sex_job("low", Sex::Man, 3));
    place.pops[0].workers = 3;
    for started in [10, 20] {
        let row = AwayRow {
            building: Some(0),
            job: Some("low".into()),
            sex: Sex::Man,
            count: 1,
            flagged: 0,
            disease: BTreeMap::new(),
            conditions: BTreeMap::new(),
            plague: [1, 0, 0, 0],
        };
        place.trade.jobs.push(Job {
            number: started,
            pop: 0,
            kind: JobKind::Held { origin: vec![] },
            made: started,
            need_goods: vec![],
            need_animals: vec![],
            stock: vec![],
            animals: vec![],
            fleece: BTreeMap::new(),
            conditions: crate::herd_condition::Conditions::default(),
            hands: Some(Hands {
                pop: 0,
                count: 1,
                by_building: vec![(0, 1)],
                rows: vec![row],
                started,
                done: 100,
                paid: vec![],
            }),
            given_up: None,
        });
    }
    let when = ck_sim::GameTime::from_date(Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 12,
    })
    .unwrap();
    settle_sex_jobs(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings,
        &mut place.trade,
        &def,
        0,
        &place.id,
        when,
        42,
        1,
        &crate::FarmlandQuality::uniform(1000),
        None,
        &place.waters,
    )
    .unwrap();
    assert_eq!(
        place.trade.jobs[0].hands.as_ref().unwrap().rows[0].flagged,
        0
    );
    assert_eq!(
        place.trade.jobs[1].hands.as_ref().unwrap().rows[0].flagged,
        1
    );
    assert_eq!(place.buildings[0].employment[0].sex_jobs["low"].men, 2);
}

#[test]
fn flagged_returns_try_ranked_jobs_with_the_returning_sex() {
    use crate::{SexShares, away::AwayRow, population::Sex};
    let (mut rules, mut place, _) = ranked_transfer_fixture();
    let farm = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    farm.methods[0].jobs[0].sex_max = Some(SexShares {
        men: 0,
        women: 1000,
    });
    for pop in &mut place.pops {
        pop.employment[0] = crate::Employment::default();
    }
    let row = |sex, flagged| AwayRow {
        building: Some(0),
        job: Some("low".into()),
        sex,
        count: 1,
        flagged,
        disease: BTreeMap::new(),
        conditions: BTreeMap::new(),
        plague: [1, 0, 0, 0],
    };
    offer_flagged_returns(
        &rules,
        &mut place,
        0,
        &[row(Sex::Man, 1), row(Sex::Woman, 1), row(Sex::Man, 0)],
        1,
        &crate::FarmlandQuality::uniform(1000),
        ck_sim::GameTime::from_date(Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        })
        .unwrap()
        .hours(),
    )
    .unwrap();
    let entry = &place.buildings[0].employment[0];
    assert_eq!(entry.sex_jobs["middle"].men, 1);
    assert_eq!(entry.sex_jobs["high"].women, 1);
    assert_eq!(entry.workers, 2);
    assert_eq!(entry, &place.pops[0].employment[0]);
}

/// The row of one of the peasants' men who comes back after his place in `job` was released.
fn released_man(building: usize, job: &str) -> crate::away::AwayRow {
    crate::away::AwayRow {
        building: Some(u32::try_from(building).unwrap()),
        job: Some(job.into()),
        sex: crate::population::Sex::Man,
        count: 1,
        flagged: 1,
        disease: BTreeMap::new(),
        conditions: BTreeMap::new(),
        plague: [1, 0, 0, 0],
    }
}

/// An abandoned camp's place before and after a peasant whose place there was released comes back to an offer `below` their minimum.
fn return_to_an_abandoned_camp(below: u64) -> (Rules, PlaceState, PlaceState) {
    use crate::swap_tests::PEASANT;
    let mut rules = crate::fixtures::shipped();
    crate::swap_tests::hire_kinds(&mut rules, "lumber_camp", &["peasant", "labourer"]);
    let mut place = crate::fixtures::place(&rules, 3);
    let camp = add_abandoned_camp(&rules, &mut place, below);
    let before = place.clone();
    let rows = [released_man(camp, "fellers")];
    offer_flagged_returns(
        &rules,
        &mut place,
        PEASANT,
        &rows,
        1,
        &crate::FarmlandQuality::uniform(1000),
        0,
    )
    .unwrap();
    (rules, before, place)
}

#[test]
fn a_worker_who_returns_to_an_abandoned_building_takes_it_up_again() {
    let (rules, _, place) = return_to_an_abandoned_camp(0);
    let camp = &place.buildings[0];
    assert_eq!(camp.employment[0].sex_jobs["fellers"].men, 1);
    assert_eq!(camp.employment[0], place.pops[0].employment[0]);
    assert!(!camp.abandoned, "the worker's pop takes the camp up");
    assert_eq!(camp.heir, Some(0));
    // The new owner's own claims lapse, as a hire's do; the labourer is still owed.
    assert_eq!(camp.wage_arrears, BTreeMap::from([(2, 300)]));
    assert!(camp.wage_current.is_empty());
    let mut state = crate::fixtures::world(vec![place]);
    crate::validate_wage_state(&rules, &state).unwrap();
    crate::validate_level_records(&rules, &state).unwrap();
    crate::run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 2,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(
        state.places[0].buildings[0].level_records[0].paydays, 1,
        "payday counts the camp"
    );
}

#[test]
fn a_worker_who_returns_to_an_abandoned_building_and_takes_no_job_leaves_it_so() {
    let (_, before, after) = return_to_an_abandoned_camp(1);
    assert!(after.buildings[0].abandoned);
    assert_eq!(after, before);
}

#[test]
fn a_keeper_who_returns_to_a_storehouse_leaves_it_to_its_owners() {
    use crate::swap_tests::PEASANT;
    let after = [0, 1].map(|keepers| {
        let (rules, mut place, store) = storehouse_after_a_peasant_farm(keepers);
        let rows = [released_man(store, "keepers")];
        offer_flagged_returns(
            &rules,
            &mut place,
            PEASANT,
            &rows,
            1,
            &crate::FarmlandQuality::uniform(1000),
            0,
        )
        .unwrap();
        let building = &place.buildings[store];
        let (abandoned, heir) = (building.abandoned, building.heir);
        let owners = crate::resolve_owner_shares(&mut place, store).unwrap();
        (keepers, abandoned, heir, owners)
    });
    assert_eq!(
        after,
        [0, 1].map(|keepers| (keepers, false, None, vec![1000, 0, 0]))
    );
}

#[test]
fn returns_to_a_storehouse_and_a_refusing_camp_change_only_the_storehouse() {
    use crate::swap_tests::PEASANT;
    for keepers in [0, 1] {
        let (rules, mut place, store) = storehouse_after_a_peasant_farm(keepers);
        let mut expected = place.clone();
        let mut whole = place.clone();
        crate::resolve_owner_shares(&mut whole, store).unwrap();
        expected.buildings[store] = whole.buildings[store].clone();
        let rows = [released_man(0, "fellers"), released_man(store, "keepers")];
        offer_flagged_returns(
            &rules,
            &mut place,
            PEASANT,
            &rows,
            1,
            &crate::FarmlandQuality::uniform(1000),
            0,
        )
        .unwrap();
        assert_eq!(place, expected);
    }
}

#[test]
fn completed_build_offers_its_flagged_hands_another_job() {
    use crate::{
        away::AwayRow,
        population::Sex,
        trade_data::{Hands, Job, JobKind},
    };
    let (rules, mut place, _) = ranked_transfer_fixture();
    for pop in &mut place.pops {
        pop.employment[0] = crate::Employment::default();
    }
    let date = Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 2,
    };
    let now = ck_sim::GameTime::from_date(date).unwrap().hours();
    place.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: now - 1,
        need_goods: vec![],
        need_animals: vec![],
        stock: vec![],
        animals: vec![],
        fleece: BTreeMap::new(),
        conditions: crate::herd_condition::Conditions::default(),
        hands: Some(Hands {
            pop: 0,
            count: 1,
            by_building: vec![(0, 1)],
            rows: vec![AwayRow {
                building: Some(0),
                job: Some("low".into()),
                sex: Sex::Woman,
                count: 1,
                flagged: 1,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [1, 0, 0, 0],
            }],
            started: now - 1,
            done: now,
            paid: vec![],
        }),
        given_up: None,
    });
    let id = place.id.clone();
    let mut state = crate::EconomyState {
        supper: crate::SupperState::default(),
        contracts: crate::contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: crate::Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: crate::OpeningPeasantReservations::default(),
        places: vec![place],
        trade: crate::TradeCounters::default(),
    };
    crate::run_trade_hour_with_quality(
        &rules,
        &mut state,
        date,
        &BTreeMap::from([(id, crate::FarmlandQuality::uniform(1000))]),
    )
    .unwrap();
    let place = &state.places[0];
    assert_eq!(place.buildings[0].employment[0].sex_jobs["high"].women, 1);
    assert_eq!(
        place.pops[0].employment[0],
        place.buildings[0].employment[0]
    );
    assert!(place.trade.jobs.is_empty());
}

/// Two peasant households on a farm whose jobs offer nothing. The first has 3 workers on a level that has just paused; the second
/// has 1 on a method with 3 open places. Returns who works at that method once the 3 are freed, by person and sex or in counts.
fn after_a_pause(heir: Option<u32>, by_sex: bool) -> [u64; 2] {
    use crate::population::Sex;
    let (rules, mut place, mut def) = ranked_transfer_fixture();
    def.methods[1].jobs[0].places = 4;
    def.methods[2].jobs[0].places = 3;
    place.pops[0].workers = 3;
    for pop in &mut place.pops {
        pop.consumption.necessities_pm = 1000;
        pop.consumption.food_part_pm = 1000;
    }
    let farm = &mut place.buildings[0];
    farm.heir = heir;
    farm.wage_offers.values_mut().for_each(|offer| *offer = 0);
    farm.level_records.remove(0);
    farm.method_levels[0] = 0;
    farm.levels = 2;
    farm.level_records[1].paused = true;
    assert!(farm.employment[0].add_sex_job("low", Sex::Man, 3));
    assert!(farm.employment[1].add_sex_job("middle", Sex::Man, 1));
    for (pop, entry) in place.pops.iter_mut().zip(&farm.employment) {
        pop.employment[0] = entry.clone();
    }
    if by_sex {
        let when = ck_sim::GameTime::from_date(Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        })
        .unwrap();
        settle_sex_jobs(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            &mut place.buildings,
            &mut place.trade,
            &def,
            0,
            &place.id,
            when,
            42,
            1,
            &crate::FarmlandQuality::uniform(1000),
            None,
            &place.waters,
        )
        .unwrap();
    } else {
        for entry in &mut place.buildings[0].employment {
            entry.sex_jobs.clear();
        }
        trim_and_rank_jobs(
            &rules,
            &place.prices_milli,
            &mut place.pops,
            &mut place.buildings,
            &def,
            0,
            1,
            &crate::FarmlandQuality::uniform(1000),
        )
        .unwrap();
    }
    [0, 1].map(|pop| {
        let entry = &place.buildings[0].employment[pop];
        assert_eq!(entry, &place.pops[pop].employment[0]);
        assert_eq!(
            entry.workers,
            entry.jobs.get("middle").copied().unwrap_or(0)
        );
        entry.workers
    })
}

#[test]
fn freed_owners_take_an_open_place_whatever_it_pays_and_hired_workers_do_not() {
    for by_sex in [true, false] {
        // Both households own the farm by their work, though the first no longer works there when it is offered a place.
        assert_eq!(after_a_pause(None, by_sex), [3, 1], "by sex: {by_sex}");
        // The second household has inherited it, so the first is hired.
        assert_eq!(after_a_pause(Some(1), by_sex), [0, 1], "by sex: {by_sex}");
    }
}

#[test]
fn a_worker_home_from_a_trip_is_asked_nothing_only_where_his_household_owns() {
    use crate::swap_tests::PEASANT;
    // The camp of the nobles offers 1 less than the peasants' least pay.
    for (heir, abandoned, taken) in [(None, true, 0), (Some(2), false, 0), (Some(0), false, 1)] {
        let mut rules = crate::fixtures::shipped();
        crate::swap_tests::hire_kinds(&mut rules, "lumber_camp", &["peasant", "labourer"]);
        let mut place = crate::fixtures::place(&rules, 3);
        let camp = add_abandoned_camp(&rules, &mut place, 1);
        place.buildings[camp].abandoned = abandoned;
        place.buildings[camp].heir = heir;
        // The second row must be judged as the first was, not by a household that the first made an owner.
        let rows = [released_man(camp, "fellers"), released_man(camp, "fellers")];
        offer_flagged_returns(
            &rules,
            &mut place,
            PEASANT,
            &rows,
            1,
            &crate::FarmlandQuality::uniform(1000),
            0,
        )
        .unwrap();
        assert_eq!(
            place.buildings[camp].employment[PEASANT].workers,
            2 * taken,
            "heir {heir:?}"
        );
    }
}
