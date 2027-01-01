//! Worker selection from quitter and unemployed pools.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The shared fixture checks source protection and a committed move."
)]
fn quitter_pools_keep_targeted_workers_and_count_both_sexes_with_one_leave_slot() {
    use population::{Population, Sex};
    let mut rules = demography_fixture_rules();
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    for method in &mut farm.methods {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_target = Some(SexShares {
                    women: 600,
                    men: 400,
                });
            }
        }
    }
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 5;
    place.pops[0].cells.women.adults = 5;
    place.pops[0].workers = 10;
    place.pops[0].dependents = 0;
    let source = add_building(&rules, &mut place, "farm", 1);
    let destination = add_building(&rules, &mut place, "farm", 1);
    place.buildings[source].method_levels = vec![1, 0, 0, 0];
    place.buildings[destination].method_levels = vec![1, 0, 0, 0];
    place.buildings[source]
        .wage_offers
        .insert("peasant_labour".into(), 1);
    let staff = Employment {
        workers: 10,
        jobs: BTreeMap::from([("peasant_labour".into(), 10)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { men: 5, women: 5 })]),
        labour: BTreeMap::new(),
    };
    place.buildings[source].employment[0] = staff.clone();
    place.pops[0].employment[source] = staff;
    let named = [Population::default()];
    let leave = [1];
    let eligible = [true];
    let input = place_hiring::QuitterInputs {
        named: &named,
        destination_building: destination,
        destination_job: "peasant_labour",
        offer: 100_000,
        leave: &leave,
        eligible: &eligible,
        pass: 1,
        pop_types: &[],
        placed: None,
    };
    let first = place_hiring::quitters(&rules, &place, &input).unwrap();
    assert_eq!(first.iter().find(|c| c.sex == Sex::Man).unwrap().count, 5);
    assert_eq!(first.iter().find(|c| c.sex == Sex::Woman).unwrap().count, 5);
    let second = place_hiring::QuitterInputs { pass: 2, ..input };
    let fallback = place_hiring::quitters(&rules, &place, &second).unwrap();
    assert_eq!(fallback.len(), 1);
    assert_eq!((fallback[0].sex, fallback[0].count), (Sex::Man, 5));
    let mut moved = place.clone();
    let mut remaining = 1;
    assert!(
        place_hiring::move_quitter(
            &rules,
            &mut moved,
            &named[0],
            &fallback[0],
            destination,
            "peasant_labour",
            &mut remaining
        )
        .is_ok()
    );
    assert_eq!(remaining, 0);
    assert_eq!(
        moved.buildings[source].employment[0].sex_jobs["peasant_labour"].men,
        4
    );
    assert_eq!(
        moved.buildings[destination].employment[0].sex_jobs["peasant_labour"].men,
        1
    );
    assert_eq!(
        moved.pops[0].employment[source],
        moved.buildings[source].employment[0]
    );
    assert_eq!(
        moved.pops[0].employment[destination],
        moved.buildings[destination].employment[0]
    );
    let before = moved.clone();
    assert!(
        place_hiring::move_quitter(
            &rules,
            &mut moved,
            &named[0],
            &fallback[0],
            destination,
            "peasant_labour",
            &mut remaining
        )
        .is_err()
    );
    assert_eq!(moved, before);
    let zero = [0];
    let blocked = place_hiring::QuitterInputs {
        leave: &zero,
        ..second
    };
    assert!(
        place_hiring::quitters(&rules, &place, &blocked)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn one_target_surplus_counts_eligible_workers_from_each_pop_until_taken() {
    use population::{Population, Sex};
    let mut rules = demography_fixture_rules();
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    for method in &mut farm.methods {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_target = Some(SexShares {
                    women: 600,
                    men: 400,
                });
            }
        }
    }
    let mut place = place(&rules, 2);
    for pop in &mut place.pops {
        pop.cells = Population::default();
        pop.kind = "peasant".into();
    }
    place.pops[0].cells.men.adults = 4;
    place.pops[0].cells.women.adults = 5;
    place.pops[0].workers = 9;
    place.pops[0].dependents = 0;
    place.pops[1].cells.men.adults = 1;
    place.pops[1].workers = 1;
    place.pops[1].dependents = 0;
    let source = add_building(&rules, &mut place, "farm", 1);
    let destination = add_building(&rules, &mut place, "farm", 1);
    place.buildings[source].method_levels = vec![1, 0, 0, 0];
    place.buildings[destination].method_levels = vec![1, 0, 0, 0];
    place.buildings[source]
        .wage_offers
        .insert("peasant_labour".into(), 1);
    for (pop, men, women) in [(0, 4, 5), (1, 1, 0)] {
        let staff = Employment {
            workers: men + women,
            jobs: BTreeMap::from([("peasant_labour".into(), men + women)]),
            sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { women, men })]),
            labour: BTreeMap::new(),
        };
        place.buildings[source].employment[pop] = staff.clone();
        place.pops[pop].employment[source] = staff;
    }
    let named = [Population::default(), Population::default()];
    let leave = [1, 1];
    let eligible = [true, true];
    let input = place_hiring::QuitterInputs {
        named: &named,
        destination_building: destination,
        destination_job: "peasant_labour",
        offer: 100_000,
        leave: &leave,
        eligible: &eligible,
        pass: 2,
        pop_types: &[],
        placed: None,
    };
    let available = place_hiring::quitters(&rules, &place, &input).unwrap();
    assert_eq!(
        available
            .iter()
            .map(|entry| (entry.pop, entry.sex, entry.count))
            .collect::<Vec<_>>(),
        vec![(0, Sex::Man, 4), (1, Sex::Man, 1)]
    );
    let mut remaining = 1;
    place_hiring::move_quitter(
        &rules,
        &mut place,
        &named[0],
        &available[0],
        destination,
        "peasant_labour",
        &mut remaining,
    )
    .unwrap();
    assert!(
        place_hiring::quitters(&rules, &place, &input)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn selected_unemployed_hire_uses_the_home_pool_without_changing_the_carry() {
    use population::{Population, Sex};
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 2;
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 3;
    place.pops[0].dependents = 0;
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let pool = level_job_pools(definition, &[1, 0, 0, 0])
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "peasant_labour")
        .unwrap();
    let mut named = Population::default();
    named.men.adults = 1;
    let pools = place_hiring::unemployed_pools(
        &rules,
        &place,
        std::slice::from_ref(&named),
        &pool.job,
        &[true],
    )
    .unwrap();
    assert_eq!(pools[0].people, SexCounts { men: 1, women: 1 });
    place_hiring::hire_unemployed(
        &rules,
        &mut place,
        &named,
        0,
        building,
        &pool.job,
        pool.places,
        Sex::Woman,
    )
    .unwrap();
    assert!(place.buildings[building].hire_carries.is_empty());
    let remaining = place_hiring::unemployed_pools(
        &rules,
        &place,
        std::slice::from_ref(&named),
        &pool.job,
        &[true],
    )
    .unwrap();
    assert_eq!(remaining[0].people, SexCounts { men: 1, women: 0 });
    let before = place.clone();
    assert!(
        place_hiring::hire_unemployed(
            &rules,
            &mut place,
            &named,
            0,
            building,
            &pool.job,
            pool.places,
            Sex::Woman
        )
        .is_err()
    );
    assert_eq!(place, before);
}

#[test]
fn next_hire_chooses_once_across_quitters_unemployment_and_movement() {
    use population::{Population, Sex};
    let mut rules = demography_fixture_rules();
    fixtures::hire_kinds(&mut rules, "farm", &["peasant"]);
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let source = add_building(&rules, &mut place, "farm", 1);
    let target = add_building(&rules, &mut place, "farm", 1);
    for i in [source, target] {
        place.buildings[i].method_levels = vec![1, 0, 0, 0];
    }
    place.buildings[source]
        .wage_offers
        .insert("peasant_labour".into(), 1);
    let entry = &mut place.buildings[source].employment[0];
    assert!(entry.add_sex_job("peasant_labour", Sex::Man, 1));
    let copy = entry.clone();
    place.pops[0].employment[source] = copy;
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let mut pool = level_job_pools(definition, &[1, 0, 0, 0])
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "peasant_labour")
        .unwrap();
    pool.job.sex_target = None;
    pool.job.sex_max = None;
    let named = [Population::default()];
    let eligible = [true];
    let leave = [1];
    let movement = [place_hiring::MovementPool {
        source_place: 1,
        source_pop: 0,
        people: SexCounts { men: 0, women: 3 },
        destination_kind: "labourer".into(),
        local: false,
        idle: SexCounts::default(),
    }];
    let carry = population::HireCarry::default();
    let input = place_hiring::NextInputs {
        named: &named,
        eligible: &eligible,
        leave: &leave,
        movement: &movement,
        building: target,
        job: &pool.job,
        places: pool.places,
        offer: 100_000,
        pass: 2,
        carry: &carry,
        placed: None,
    };
    let selected = place_hiring::next_hire(&rules, &place, &input)
        .unwrap()
        .unwrap();
    assert_eq!(
        (selected.choice.sex, selected.choice.women_share),
        (Sex::Man, 800)
    );
    let place_hiring::HireSource::Quitter(quitter) = selected.source else {
        panic!("quitter goes first");
    };
    let mut remaining = 1;
    place_hiring::move_quitter(
        &rules,
        &mut place,
        &named[0],
        &quitter,
        target,
        &pool.job.id,
        &mut remaining,
    )
    .unwrap();
    let mut next_carry = carry.clone();
    assert!(next_carry.hired(selected.choice.women_share, selected.choice.sex));
    let next_leave = [remaining];
    let next = place_hiring::NextInputs {
        carry: &next_carry,
        leave: &next_leave,
        ..input
    };
    let selected = place_hiring::next_hire(&rules, &place, &next)
        .unwrap()
        .unwrap();
    assert_eq!(
        (selected.choice.sex, selected.choice.women_share),
        (Sex::Woman, 1000)
    );
    assert!(matches!(
        selected.source,
        place_hiring::HireSource::Unemployed(0)
    ));
}

/// A farm of one household whose method has two more jobs, `millers` and `smiths`, of the farmhands' kind and any sex.
struct Farm {
    rules: Rules,
    economy: EconomyState,
    ledger: place_movement::StagedLedger,
    named: Vec<Vec<population::Population>>,
    leave: Vec<Vec<u64>>,
}

impl Farm {
    /// `men` farmhands, each offer by job.
    fn new(men: u64, offers: [(&str, u64); 3]) -> Self {
        let mut rules = demography_fixture_rules();
        fixtures::hire_kinds(&mut rules, "farm", &["peasant"]);
        let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        let mut hand = farm.methods[0].jobs[0].clone();
        hand.sex_target = None;
        hand.sex_max = None;
        farm.methods[0].jobs = ["peasant_labour", "millers", "smiths"]
            .map(|id| ProductionJob {
                id: id.into(),
                ..hand.clone()
            })
            .to_vec();
        let mut place = place(&rules, 1);
        place.pops[0].kind = "peasant".into();
        place.pops[0].cells = population::Population::default();
        place.pops[0].cells.men.adults = men;
        place.pops[0].workers = men;
        place.pops[0].dependents = 0;
        let farm = add_building(&rules, &mut place, "farm", 1);
        place.buildings[farm].method_levels = vec![1, 0, 0, 0];
        for (job, offer) in offers {
            place.buildings[farm].wage_offers.insert(job.into(), offer);
        }
        let entry = &mut place.buildings[farm].employment[0];
        assert!(entry.add_sex_job("peasant_labour", population::Sex::Man, men));
        place.pops[0].employment[farm] = entry.clone();
        let economy = state_of(place);
        let ledger = place_movement::StagedLedger::snapshot_world(&rules, &economy).unwrap();
        Self {
            rules,
            economy,
            ledger,
            named: vec![vec![population::Population::default()]],
            leave: vec![vec![5]],
        }
    }

    /// One turn of a job in the second pass, returning how many it hired.
    fn turn(&mut self, id: &str, budget: u64) -> u64 {
        let building = &self.economy.places[0].buildings[0];
        let mut definitions = self.rules.buildings.iter();
        let definition = definitions.find(|item| item.id == "farm").unwrap();
        let pool = building_job_pools(definition, building)
            .unwrap()
            .into_iter()
            .find(|pool| pool.job.id == id)
            .unwrap();
        let input = place_hiring::TurnInputs {
            destination_place: 0,
            destination_building: 0,
            job: &pool.job,
            places: pool.places,
            offer: building.wage_offers[id],
            pass: 2,
            budget,
            nearby: &BTreeMap::new(),
            degree_hours: 0,
        };
        place_hiring::run_turn(
            &self.rules,
            &mut self.economy,
            &mut self.ledger,
            &mut self.named,
            &mut self.leave,
            &input,
        )
        .unwrap()
        .hired
    }

    fn men(&self, job: &str) -> u64 {
        let place = &self.economy.places[0];
        assert_eq!(
            place.pops[0].employment[0],
            place.buildings[0].employment[0]
        );
        place.buildings[0].employment[0]
            .sex_jobs
            .get(job)
            .map_or(0, |counts| counts.men)
    }
}

#[test]
fn ck873_a_better_job_of_the_same_building_needs_more_than_the_margin() {
    let offers = |millers| {
        [
            ("peasant_labour", 100_000),
            ("millers", millers),
            ("smiths", 0),
        ]
    };
    assert_eq!(Farm::new(2, offers(120_000)).turn("millers", 1), 0);
    let mut farm = Farm::new(2, offers(121_000));
    assert_eq!(
        farm.turn("peasant_labour", 1),
        0,
        "nobody applies for the job they have"
    );
    let owners = resolve_owner_shares(&mut farm.economy.places[0].clone(), 0).unwrap();
    assert_eq!(farm.turn("millers", 1), 1);
    assert_eq!((farm.men("peasant_labour"), farm.men("millers")), (1, 1));
    assert_eq!(farm.leave[0], [4], "one leave slot");
    assert_eq!(
        farm.economy.places[0].buildings[0].employment[0].workers, 2,
        "nobody left the building"
    );
    assert_eq!(
        resolve_owner_shares(&mut farm.economy.places[0], 0).unwrap(),
        owners
    );
}

#[test]
fn ck873_nobody_changes_jobs_twice_in_one_month() {
    let offers = [
        ("peasant_labour", 100_000),
        ("millers", 150_000),
        ("smiths", 200_000),
    ];
    let mut farm = Farm::new(1, offers);
    assert_eq!(farm.turn("millers", 1), 1);
    let before = farm.economy.clone();
    assert_eq!(
        farm.turn("smiths", 5),
        0,
        "the new miller stays until the next month"
    );
    assert_eq!((&farm.economy, &farm.leave[0]), (&before, &vec![4]));
    // Even a stale choice of them is refused at the commit, with nothing changed.
    let mut stale = first_quitter(&farm, "smiths");
    stale.job = "millers".into();
    let ledger = format!("{:?}", farm.ledger);
    let mut leave = 4;
    assert!(
        farm.ledger
            .move_local_quitter(
                &farm.rules,
                &mut farm.economy.places[0],
                0,
                &farm.named[0][0],
                &stale,
                0,
                "smiths",
                &mut leave,
            )
            .is_err()
    );
    assert_eq!((leave, farm.economy), (4, before));
    assert_eq!(format!("{:?}", farm.ledger), ledger);
}

/// The first quitter for a job, whether they were placed this month or not.
fn first_quitter(farm: &Farm, job: &str) -> place_hiring::Quitter {
    let input = place_hiring::QuitterInputs {
        named: &farm.named[0],
        destination_building: 0,
        destination_job: job,
        offer: 200_000,
        leave: &[1],
        eligible: &[true],
        pass: 2,
        pop_types: &[],
        placed: None,
    };
    let mut rows = place_hiring::quitters(&farm.rules, &farm.economy.places[0], &input).unwrap();
    rows.remove(0)
}

#[test]
fn ck873_a_move_to_the_job_they_have_changes_nothing() {
    let offers = [
        ("peasant_labour", 100_000),
        ("millers", 150_000),
        ("smiths", 0),
    ];
    let farm = Farm::new(2, offers);
    let quitter = first_quitter(&farm, "millers");
    let mut place = farm.economy.places[0].clone();
    let mut leave = 1;
    let mut attempt = |job: &str, leave: &mut u64| {
        let named = &farm.named[0][0];
        place_hiring::move_quitter(&farm.rules, &mut place, named, &quitter, 0, job, leave).is_ok()
    };
    assert!(!attempt("peasant_labour", &mut leave));
    assert!(!attempt("no such job", &mut leave));
    assert_eq!(leave, 1);
    assert_eq!(place, farm.economy.places[0]);
}

#[test]
fn ck873_who_was_placed_this_month_is_not_recruited_again() {
    let offers = [
        ("peasant_labour", 100_000),
        ("millers", 150_000),
        ("smiths", 200_000),
    ];
    // Moved by the building itself before the turns.
    let mut farm = Farm::new(1, offers);
    let moved = |source: &str, destination: &str| {
        ck_economy::internal::trade_tests::worker_settlement::InternalMove {
            pop: 0,
            source: source.into(),
            destination: destination.into(),
            sex: population::Sex::Man,
            left: 0,
        }
    };
    farm.ledger
        .record_internal(
            0,
            0,
            &[
                moved("smiths", "millers"),
                moved("millers", "peasant_labour"),
            ],
        )
        .unwrap();
    let man = population::Sex::Man;
    assert_eq!(farm.ledger.placed(0, 0, 0, "millers", man), 0);
    assert_eq!(farm.ledger.placed(0, 0, 0, "peasant_labour", man), 1);
    assert_eq!(farm.turn("smiths", 5), 0);
    // Hired out of no work, beside one who was there before.
    let mut farm = Farm::new(1, offers);
    let pop = &mut farm.economy.places[0].pops[0];
    pop.cells.men.adults = 2;
    pop.workers = 2;
    farm.ledger = place_movement::StagedLedger::snapshot_world(&farm.rules, &farm.economy).unwrap();
    assert_eq!(farm.turn("peasant_labour", 1), 1);
    assert_eq!(farm.turn("smiths", 5), 1, "only the older farmhand");
    assert_eq!((farm.men("peasant_labour"), farm.men("smiths")), (1, 1));
}

#[test]
fn ck873_a_job_left_empty_by_the_months_passes_takes_a_worker_from_a_lower_one() {
    let mut farm = Farm::new(
        1,
        [
            ("peasant_labour", 1_000_000),
            ("millers", 1_000_000),
            ("smiths", 0),
        ],
    );
    (farm.rules.hire_pm, farm.rules.leave_pm) = (1000, 1000);
    let mut defs = farm.rules.buildings.iter_mut();
    let def = defs.find(|item| item.id == "farm").unwrap();
    // The miller's place ranks first. Only the other farm has the smith's, for men and for twice the pay.
    let mut smith = def.methods[0].jobs.pop().unwrap();
    smith.places = 1;
    smith.sex_max = Some(SexShares {
        women: 0,
        men: 1000,
    });
    def.methods[0].jobs[1].places = 1;
    def.methods[0].jobs[1].manager = true;
    def.methods[1].jobs = vec![smith];
    let place = &mut farm.economy.places[0];
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 2;
    let mut entry = Employment::default();
    assert!(entry.add_sex_job("millers", population::Sex::Man, 1));
    assert!(entry.add_sex_job("peasant_labour", population::Sex::Woman, 1));
    place.buildings[0].employment[0] = entry.clone();
    place.pops[0].employment[0] = entry;
    let other = add_building(&farm.rules, place, "farm", 1);
    place.buildings[other].method_levels = vec![0, 1, 0, 0];
    for building in [0, other] {
        fixtures::sync_levels(&farm.rules, &mut place.buildings[building]);
    }
    let offers = &mut place.buildings[other].wage_offers;
    offers.insert("smiths".into(), 2_000_000);
    let id = place.id.clone();
    let prices = vec![place.prices_milli.clone()];
    place_hiring::fill_places(
        &farm.rules,
        &mut farm.economy,
        &place_hiring::FillInputs {
            named: &BTreeMap::from([(id, vec![population::Population::default()])]),
            nearby: &BTreeMap::new(),
            degree_hours: &BTreeMap::new(),
            placement: Some(place_hiring::FillPlacement {
                year: 768,
                month: 3,
                month_days: 31,
                prices: &prices,
                quality: &BTreeMap::new(),
            }),
        },
    )
    .unwrap();
    let place = &farm.economy.places[0];
    let jobs = |building: usize| {
        let entry = &place.buildings[building].employment[0];
        assert_eq!(place.pops[0].employment[building], *entry);
        entry.sex_jobs.clone()
    };
    assert_eq!(
        jobs(other),
        BTreeMap::from([("smiths".to_owned(), SexCounts { men: 1, women: 0 })])
    );
    assert_eq!(
        jobs(0),
        BTreeMap::from([("millers".to_owned(), SexCounts { men: 0, women: 1 })])
    );
}

/// Whether the farm commits this choice to a job. If not, nothing has changed.
fn commits(farm: &mut Farm, quitter: &place_hiring::Quitter, job: &str) -> bool {
    let before = (farm.economy.clone(), format!("{:?}", farm.ledger));
    let mut leave = 3;
    let moved = farm.ledger.move_local_quitter(
        &farm.rules,
        &mut farm.economy.places[0],
        0,
        &farm.named[0][0],
        quitter,
        0,
        job,
        &mut leave,
    );
    if moved.is_err() {
        assert_eq!(leave, 3);
        assert_eq!((farm.economy.clone(), format!("{:?}", farm.ledger)), before);
    }
    moved.is_ok()
}

#[test]
fn ck873_a_choice_holds_for_its_own_job_and_only_while_it_qualifies() {
    let offers = [
        ("peasant_labour", 100_000),
        ("millers", 150_000),
        ("smiths", 0),
    ];
    let choose = || {
        let farm = Farm::new(2, offers);
        let quitter = first_quitter(&farm, "millers");
        (farm, quitter)
    };
    let (mut farm, quitter) = choose();
    assert!(
        !commits(&mut farm, &quitter, "smiths"),
        "chosen for the mill"
    );
    assert!(commits(&mut farm, &quitter, "millers"));
    // Their own job has come to pay as well.
    let (mut farm, quitter) = choose();
    let building = &mut farm.economy.places[0].buildings[0];
    building
        .wage_offers
        .insert("peasant_labour".into(), 200_000);
    assert!(!commits(&mut farm, &quitter, "millers"));
    // The mill takes another kind now.
    let (mut farm, quitter) = choose();
    let mut buildings = farm.rules.buildings.iter_mut();
    let definition = buildings.find(|item| item.id == "farm").unwrap();
    definition.methods[0].jobs[1].pop_types = vec!["labourer".into()];
    assert!(!commits(&mut farm, &quitter, "millers"));
    // Their job has come to keep its men.
    let (mut farm, quitter) = choose();
    let mut buildings = farm.rules.buildings.iter_mut();
    let definition = buildings.find(|item| item.id == "farm").unwrap();
    definition.methods[0].jobs[0].sex_target = Some(SexShares {
        women: 0,
        men: 1000,
    });
    assert!(!commits(&mut farm, &quitter, "millers"));
}
