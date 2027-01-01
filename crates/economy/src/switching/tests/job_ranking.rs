//! Job ranking.

use super::*;

#[test]
fn placement_passes_over_a_worker_whose_minimum_exceeds_the_offer() {
    let (rules, mut place, mut def) = ranked_transfer_fixture();
    def.methods[2].jobs[0].places = 2;
    place.pops[0].consumption.necessities_pm = 1000;
    place.pops[0].consumption.food_part_pm = 1000;
    place.pops[1].consumption.necessities_pm = 0;
    place.pops[1].consumption.food_part_pm = 0;
    let minimum =
        crate::wages::pop_minimum_wage(&rules, &place.prices_milli, &place.pops[0], "peasant")
            .unwrap();
    assert!(minimum > 0);
    place.buildings[0]
        .wage_offers
        .insert("high".into(), minimum - 1);
    for i in 0..2 {
        place.buildings[0].employment[i]
            .jobs
            .insert("low".into(), 1);
        place.buildings[0].employment[i].workers = 1;
        place.pops[i].employment[0] = place.buildings[0].employment[i].clone();
    }
    // Keep the intermediate job full so only the high vacancy can accept a worker.
    def.methods[1].jobs[0].places = 0;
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
    assert_eq!(place.buildings[0].employment[0].jobs.get("low"), Some(&1));
    assert_eq!(place.buildings[0].employment[1].jobs.get("high"), Some(&1));
}

#[test]
fn manager_rank_precedes_a_more_profitable_job() {
    let (rules, mut place, mut def) = ranked_transfer_fixture();
    def.methods[1].jobs[0].manager = true;
    place.buildings[0].employment[0]
        .jobs
        .insert("low".into(), 1);
    place.buildings[0].employment[0].workers = 1;
    place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
    let profit = |method: usize| {
        monthly_level_profit(
            &rules,
            &place.pops,
            &place.prices_milli,
            &place.buildings[0],
            &def,
            &place.buildings[0].level_records[method],
            &[1000, 0, 0],
            1,
            &crate::FarmlandQuality::uniform(1000),
            &place.waters,
        )
        .unwrap()
    };
    assert_eq!(profit(0).cmp(&profit(1)), Ordering::Greater);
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
    assert!(!place.buildings[0].employment[0].jobs.contains_key("high"));
}

#[test]
fn released_workers_fill_higher_ranked_jobs_before_lower_ones() {
    let (rules, mut place, mut def) = ranked_transfer_fixture();
    place.pops[1].kind = "labourer".into();
    def.methods[2].jobs[0].pop_types = vec!["labourer".into()];
    def.methods[1].jobs[0].places = 0;
    for i in 0..2 {
        place.buildings[0].employment[i]
            .jobs
            .insert("removed".into(), 1);
        place.buildings[0].employment[i].workers = 1;
        place.pops[i].employment[0] = place.buildings[0].employment[i].clone();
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
    assert_eq!(place.buildings[0].employment[0].jobs.get("high"), Some(&1));
    assert_eq!(place.buildings[0].employment[1].jobs.get("low"), Some(&1));
}

#[test]
fn released_worker_skips_unaffordable_high_rank_for_the_next_job() {
    let (mut rules, mut place) = fixture(100, "oats");
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.pops[0].workers = 1;
    place.pops[0].consumption.necessities_pm = 1000;
    place.pops[0].consumption.food_part_pm = 1000;
    place.pops[0].kind = "peasant".into();
    place.pops[1].workers = 1;
    place.prices_milli.fill(1000);
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    let mut top = def.methods[0].clone();
    top.jobs = vec![crate::ProductionJob {
        activity: 2,
        sex_max: None,
        sex_target: None,
        id: "top".into(),
        places: 1,
        pop_types: vec!["peasant".into()],
        wage_weight_pm: 1000,
        manager: false,
    }];
    top.annual_output = BTreeMap::from([("oats".into(), 240_000_000)]);
    top.made_by.clear();
    let mut next = top.clone();
    next.jobs[0].id = "next".into();
    next.annual_output.insert("oats".into(), 12);
    def.methods = vec![top, next];
    let def = def.clone();
    let building = &mut place.buildings[0];
    building.abandoned = false;
    building.heir = Some(1);
    let mut other = building.level_records[0].clone();
    other.number = 1;
    other.method = 1;
    building.level_records.push(other);
    building.levels = 2;
    building.method_levels = vec![1, 1];
    building.wage_offers = BTreeMap::from([("top".into(), 0), ("next".into(), 1_000_000)]);
    building.employment.fill(crate::Employment::default());
    building.employment[0].jobs.insert("old".into(), 1);
    building.employment[0].workers = 1;
    place.pops[0].employment[0] = building.employment[0].clone();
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
    assert_eq!(
        place.buildings[0].employment[0].jobs,
        BTreeMap::from([("next".into(), 1)])
    );
}

#[test]
fn released_farm_owner_can_take_a_new_job_without_abandonment() {
    let (mut rules, mut place) = fixture(100, "oats");
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.pops[0].workers = 1;
    place.pops[0].kind = "peasant".into();
    place.prices_milli.fill(1000);
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    def.methods.truncate(1);
    def.methods[0].jobs[0].id = "new".into();
    def.methods[0].jobs[0].places = 1;
    def.methods[0].jobs[0].pop_types = vec!["peasant".into()];
    let def = def.clone();
    let building = &mut place.buildings[0];
    building.abandoned = false;
    building.heir = None;
    building.method_levels = vec![1];
    building.wage_offers = BTreeMap::from([("new".into(), 1_000_000)]);
    building.employment.fill(crate::Employment::default());
    building.employment[0].jobs.insert("old".into(), 1);
    building.employment[0].workers = 1;
    place.pops[0].employment[0] = building.employment[0].clone();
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
    assert_eq!(
        place.buildings[0].employment[0].jobs,
        BTreeMap::from([("new".into(), 1)])
    );
    assert!(!place.buildings[0].abandoned);
    assert_eq!(crate::resolve_owner_shares(&mut place, 0).unwrap()[0], 1000);
}

#[test]
fn placement_freezes_mixed_owner_ranking_without_a_move_back() {
    let (mut rules, mut place) = fixture(100, "oats");
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.pops[0].workers = 1;
    place.pops[1].workers = 2;
    place.pops[0].kind = "peasant".into();
    place.pops[1].kind = "peasant".into();
    place.prices_milli.fill(1000);
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    let mut a = def.methods[0].clone();
    a.jobs = vec![crate::ProductionJob {
        activity: 2,
        sex_max: None,
        sex_target: None,
        id: "a".into(),
        places: 2,
        pop_types: vec!["peasant".into()],
        wage_weight_pm: 1000,
        manager: false,
    }];
    a.annual_output = BTreeMap::from([("oats".into(), 240_000_000)]);
    a.made_by.clear();
    let mut b = a.clone();
    b.jobs[0].id = "b".into();
    def.methods = vec![a, b];
    let def = def.clone();
    let building = &mut place.buildings[0];
    building.abandoned = false;
    building.heir = Some(1);
    let mut other = building.level_records[0].clone();
    other.number = 1;
    other.method = 1;
    building.level_records.push(other);
    building.method_levels = vec![1, 1];
    building.levels = 2;
    building.wage_offers = BTreeMap::from([("a".into(), 8_000_000), ("b".into(), 8_000_000)]);
    building.employment.fill(crate::Employment::default());
    building.employment[0].jobs.insert("a".into(), 1);
    building.employment[0].workers = 1;
    building.employment[1].jobs = BTreeMap::from([("a".into(), 1), ("b".into(), 1)]);
    building.employment[1].workers = 2;
    for (pop, entry) in place.pops.iter_mut().zip(&building.employment) {
        pop.employment[0] = entry.clone();
    }
    for record in &place.buildings[0].level_records {
        assert!(
            monthly_level_profit(
                &rules,
                &place.pops,
                &place.prices_milli,
                &place.buildings[0],
                &def,
                record,
                &[0, 1000, 0],
                1,
                &crate::FarmlandQuality::uniform(1000),
                &place.waters,
            )
            .unwrap()
            .positive()
        );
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
        place.buildings[0].employment[0].jobs,
        BTreeMap::from([("b".into(), 1)])
    );
    assert_eq!(
        place.buildings[0].employment[1].jobs,
        BTreeMap::from([("a".into(), 1), ("b".into(), 1)])
    );
}

#[test]
fn placement_skips_a_blocked_manager_and_promotes_to_fillable_job() {
    let (mut rules, mut place) = fixture(100, "oats");
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.pops[0].workers = 10;
    place.pops[0].kind = "peasant".into();
    place.prices_milli.fill(1000);
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    let base = def.methods[0].clone();
    let mut manager = base.clone();
    manager.jobs = vec![crate::ProductionJob {
        activity: 2,
        sex_max: None,
        sex_target: None,
        id: "manager".into(),
        places: 1,
        pop_types: vec!["noble".into()],
        wage_weight_pm: 1000,
        manager: true,
    }];
    let mut maker = base.clone();
    maker.jobs = vec![crate::ProductionJob {
        activity: 2,
        sex_max: None,
        sex_target: None,
        id: "maker".into(),
        places: 1,
        pop_types: vec!["peasant".into()],
        wage_weight_pm: 1000,
        manager: false,
    }];
    maker.annual_output = BTreeMap::from([("oats".into(), 1000)]);
    let mut low = maker.clone();
    low.jobs[0].id = "low".into();
    low.annual_output.insert("oats".into(), 1);
    def.methods = vec![manager, maker, low];
    let def = def.clone();
    let building = &mut place.buildings[0];
    building.abandoned = false;
    building.heir = None;
    let record = building.level_records[0].clone();
    building.level_records = (0..3)
        .map(|method| {
            let mut r = record.clone();
            r.number = method;
            r.method = method;
            r
        })
        .collect();
    building.method_levels = vec![1, 1, 1];
    building.levels = 3;
    building.wage_offers = BTreeMap::from([
        ("manager".into(), 1_000_000),
        ("maker".into(), 1_000_000),
        ("low".into(), 1_000_000),
    ]);
    building.employment.fill(crate::Employment::default());
    building.employment[0].jobs.insert("low".into(), 1);
    building.employment[0].workers = 1;
    place.pops[0].employment[0] = building.employment[0].clone();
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
    assert_eq!(place.buildings[0].employment[0].jobs.get("maker"), Some(&1));
    assert!(!place.buildings[0].employment[0].jobs.contains_key("low"));
    assert!(
        !place.buildings[0].employment[0]
            .jobs
            .contains_key("manager")
    );
}

/// CK-873: a building with one place each in `high`, `middle` and `low`, by value, and these people in them.
fn staffed(at_work: &[(usize, &str)]) -> (Rules, PlaceState) {
    let (rules, mut place, _) = ranked_transfer_fixture();
    for pop in &mut place.pops {
        pop.employment[0] = crate::Employment::default();
    }
    for &(pop, job) in at_work {
        let entry = &mut place.buildings[0].employment[pop];
        assert!(entry.add_sex_job(job, crate::population::Sex::Man, 1));
        place.pops[pop].employment[0] = entry.clone();
    }
    (rules, place)
}

/// Fill these jobs after a loss, with so many in each job placed just before, and return who has which job.
fn lose(rules: &Rules, place: &mut PlaceState, jobs: &[&str], placed: u64) -> Vec<(usize, String)> {
    let workers = |place: &PlaceState| {
        let rows = place.buildings[0].employment.iter();
        rows.map(|entry| entry.workers).collect::<Vec<_>>()
    };
    let before = workers(place);
    let mut lost = LostJobs::default();
    for job in jobs {
        lost.add(0, (*job).into());
    }
    let day = Day {
        year: 768,
        month: 1,
        quality: None,
    };
    let placed = |_: usize, _: usize, _: &str, sex| match sex {
        crate::population::Sex::Man => placed,
        crate::population::Sex::Woman => 0,
    };
    fill_vacated_jobs(rules, place, &lost, &day, placed).unwrap();
    assert_eq!(workers(place), before, "nobody is hired or dismissed");
    let mut held = Vec::new();
    for (pop, entry) in place.buildings[0].employment.iter().enumerate() {
        assert_eq!(place.pops[pop].employment[0], *entry);
        for (job, count) in &entry.jobs {
            assert_eq!(entry.sex_jobs[job].men, *count);
            held.extend((0..*count).map(|_| (pop, job.clone())));
        }
    }
    held
}

fn held(rows: &[(usize, &str)]) -> Vec<(usize, String)> {
    rows.iter().map(|&(pop, job)| (pop, job.into())).collect()
}

#[test]
fn ck873_a_vacated_job_takes_one_worker_from_the_lowest_job_below_it() {
    let (rules, mut place) = staffed(&[(0, "low"), (1, "middle")]);
    assert_eq!(
        lose(&rules, &mut place, &["high"], 0),
        held(&[(0, "high"), (1, "middle")])
    );
    // The job that gave its worker is not filled in its turn, and nobody goes down.
    assert_eq!(
        lose(&rules, &mut place, &["low"], 0),
        held(&[(0, "high"), (1, "middle")])
    );
    // A job that somebody still holds has not lost its last worker.
    assert_eq!(
        lose(&rules, &mut place, &["high", "middle"], 0),
        held(&[(0, "high"), (1, "middle")])
    );
}

#[test]
fn ck873_a_lowest_job_without_an_eligible_worker_is_passed_over() {
    let (rules, mut place) = staffed(&[(0, "low"), (1, "middle")]);
    for (pop, need) in [(0, 1000), (1, 0)] {
        place.pops[pop].consumption.necessities_pm = need;
        place.pops[pop].consumption.food_part_pm = need;
    }
    let least = |pop: usize| {
        let pop = &place.pops[pop];
        crate::wages::pop_minimum_wage(&rules, &place.prices_milli, pop, &pop.kind).unwrap()
    };
    let (poor, modest) = (least(0), least(1));
    assert!(poor > modest);
    let offer = |place: &PlaceState, offer: u64| {
        let mut place = place.clone();
        place.buildings[0].wage_offers.insert("high".into(), offer);
        place
    };
    let mut under = offer(&place, poor - 1);
    assert_eq!(
        lose(&rules, &mut under, &["high"], 0),
        held(&[(0, "low"), (1, "high")])
    );
    // What a household needs is enough, whatever the lower job pays.
    let mut equal = offer(&place, poor);
    assert_eq!(
        lose(&rules, &mut equal, &["high"], 0),
        held(&[(0, "high"), (1, "middle")])
    );
}

#[test]
fn ck873_a_job_of_equal_value_gives_nobody() {
    let (mut rules, mut place) = staffed(&[(1, "middle")]);
    let mut farms = rules.buildings.iter_mut();
    let farm = farms.find(|def| def.id == "farm").unwrap();
    farm.methods[1].annual_output = farm.methods[0].annual_output.clone();
    assert_eq!(
        lose(&rules, &mut place, &["high"], 0),
        held(&[(1, "middle")])
    );
}

#[test]
fn ck873_of_two_vacated_jobs_the_better_takes_the_only_worker() {
    let (rules, mut place) = staffed(&[(0, "low")]);
    let both = ["middle", "high"];
    assert_eq!(lose(&rules, &mut place, &both, 0), held(&[(0, "high")]));
    let (rules, mut place) = staffed(&[(0, "low"), (1, "low")]);
    assert_eq!(
        lose(&rules, &mut place, &both, 0),
        held(&[(0, "high"), (1, "middle")])
    );
}

#[test]
fn ck873_whoever_took_the_lower_job_just_now_stays_in_it() {
    let (rules, mut place) = staffed(&[(0, "low")]);
    assert_eq!(lose(&rules, &mut place, &["high"], 1), held(&[(0, "low")]));
}
