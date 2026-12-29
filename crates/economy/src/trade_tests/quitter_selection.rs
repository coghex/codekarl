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
        offer: 100,
        leave: &leave,
        eligible: &eligible,
        pass: 1,
        pop_types: &[],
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
        offer: 100,
        leave: &leave,
        eligible: &eligible,
        pass: 2,
        pop_types: &[],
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
    swap_tests::hire_kinds(&mut rules, "farm", &["peasant"]);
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
        offer: 100,
        pass: 2,
        carry: &carry,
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
