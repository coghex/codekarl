//! Monthly target shares, hiring order, and job intake budgets.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The shared fixture exercises target, caps and untargeted turns."
)]
fn monthly_target_hiring_keeps_blocked_carry_and_excludes_named_people() {
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 3;
    place.pops[0].cells.women.adults = 4;
    place.pops[0].workers = 7;
    place.pops[0].dependents = 0;
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let mut job = building_job_pools(definition, &[1, 0, 0, 0])
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "peasant_labour")
        .unwrap()
        .job;
    job.sex_target = Some(SexShares {
        women: 600,
        men: 400,
    });
    let mut named = population::Population::default();
    named.men.adults = 1;
    let mut capped = place.clone();
    let mut restricted = job.clone();
    restricted.sex_max = Some(SexShares {
        women: 200,
        men: 1000,
    });
    let count = place_hiring::unemployed_turn(
        &rules,
        &mut capped,
        std::slice::from_ref(&named),
        building,
        &restricted,
        10,
        10,
        1,
        &[true],
    )
    .unwrap();
    assert_eq!(count, 4);
    let count = place_hiring::unemployed_turn(
        &rules,
        &mut capped,
        std::slice::from_ref(&named),
        building,
        &restricted,
        10,
        6,
        2,
        &[true],
    )
    .unwrap();
    assert_eq!(count, 0);
    let mut only_men = place.clone();
    let mut capped_untargeted = job.clone();
    capped_untargeted.sex_target = None;
    capped_untargeted.sex_max = Some(SexShares {
        women: 0,
        men: 1000,
    });
    assert_eq!(
        place_hiring::unemployed_turn(
            &rules,
            &mut only_men,
            std::slice::from_ref(&named),
            building,
            &capped_untargeted,
            10,
            2,
            2,
            &[true]
        )
        .unwrap(),
        2
    );
    assert_eq!(
        only_men.buildings[building].hire_carries["peasant_labour"],
        population::HireCarry::default()
    );
    let mut proportional = place.clone();
    let mut untargeted = job.clone();
    untargeted.sex_target = None;
    let count = place_hiring::unemployed_turn(
        &rules,
        &mut proportional,
        std::slice::from_ref(&named),
        building,
        &untargeted,
        10,
        3,
        2,
        &[true],
    )
    .unwrap();
    assert_eq!(count, 3);
    let split = &proportional.buildings[building].employment[0].sex_jobs["peasant_labour"];
    assert_eq!((split.men, split.women), (1, 2));
    let count = place_hiring::unemployed_turn(
        &rules,
        &mut place,
        std::slice::from_ref(&named),
        building,
        &job,
        10,
        10,
        1,
        &[true],
    )
    .unwrap();
    assert_eq!(count, 5);
    let staff = &place.buildings[building].employment[0].sex_jobs["peasant_labour"];
    assert_eq!((staff.men, staff.women), (2, 3));
    let carry = place.buildings[building].hire_carries["peasant_labour"].clone();
    let count = place_hiring::unemployed_turn(
        &rules,
        &mut place,
        std::slice::from_ref(&named),
        building,
        &job,
        10,
        5,
        2,
        &[true],
    )
    .unwrap();
    assert_eq!(count, 1);
    let staff = &place.buildings[building].employment[0].sex_jobs["peasant_labour"];
    assert_eq!((staff.men, staff.women), (2, 4));
    assert_eq!(
        place.buildings[building].hire_carries["peasant_labour"],
        carry
    );
    let before = place.clone();
    assert!(
        place_hiring::unemployed_turn(&rules, &mut place, &[], building, &job, 10, 1, 2, &[true])
            .is_err()
    );
    assert_eq!(place, before);
}

#[test]
fn unemployed_hiring_respects_job_pop_type_order() {
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 2);
    for pop in &mut place.pops {
        pop.cells = population::Population::default();
        pop.cells.men.adults = 1;
        pop.workers = 1;
        pop.dependents = 0;
    }
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let mut job = building_job_pools(definition, &[1, 0, 0, 0])
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "peasant_labour")
        .unwrap()
        .job;
    job.pop_types = vec![place.pops[1].kind.clone(), place.pops[0].kind.clone()];
    job.sex_target = Some(SexShares {
        women: 0,
        men: 1000,
    });
    let named = [
        population::Population::default(),
        population::Population::default(),
    ];
    assert_eq!(
        place_hiring::unemployed_turn(
            &rules,
            &mut place,
            &named,
            building,
            &job,
            10,
            1,
            1,
            &[true, true]
        )
        .unwrap(),
        1
    );
    assert_eq!(place.buildings[building].employment[0].workers, 0);
    assert_eq!(place.buildings[building].employment[1].workers, 1);
}

#[test]
fn monthly_hiring_calls_a_sex_across_all_sources_then_uses_source_order() {
    let mut carry = population::HireCarry::default();
    let mut sources = [
        SexCounts { men: 1, women: 0 },
        SexCounts { men: 0, women: 1 },
        SexCounts { men: 0, women: 3 },
    ];
    let room = SexCounts { men: 10, women: 10 };
    let first = place_hiring::choose(&carry, None, 2, &sources, &room).unwrap();
    assert_eq!(
        (first.sex, first.source, first.women_share),
        (population::Sex::Man, 0, 800)
    );
    assert!(carry.hired(first.women_share, first.sex));
    sources[0].men -= 1;
    let second = place_hiring::choose(&carry, None, 2, &sources, &room).unwrap();
    assert_eq!(
        (second.sex, second.source, second.women_share),
        (population::Sex::Woman, 1, 1000)
    );
    assert!(carry.hired(second.women_share, second.sex));
}

#[test]
fn a_remaining_sex_capacity_slot_allows_the_entire_eligible_pool_into_the_share() {
    let carry = population::HireCarry::default();
    let sources = [
        SexCounts { men: 1, women: 100 },
        SexCounts::default(),
        SexCounts::default(),
    ];
    let room = SexCounts { men: 1, women: 1 };
    let choice = place_hiring::choose(&carry, None, 2, &sources, &room).unwrap();
    assert_eq!(choice.women_share, 990);
    let no_women_room = SexCounts { men: 1, women: 0 };
    let choice = place_hiring::choose(&carry, None, 2, &sources, &no_women_room).unwrap();
    assert_eq!((choice.sex, choice.women_share), (population::Sex::Man, 0));
}

#[test]
fn pass_two_protects_each_target_share_and_allows_fallback_surplus() {
    let target = SexShares {
        women: 600,
        men: 400,
    };
    assert_eq!(
        place_hiring::quitter_surplus(Some(&target), population::Sex::Woman, 10, 6, 2),
        Some(0)
    );
    assert_eq!(
        place_hiring::quitter_surplus(Some(&target), population::Sex::Woman, 10, 8, 2),
        Some(2)
    );
    assert_eq!(
        place_hiring::quitter_surplus(Some(&target), population::Sex::Man, 10, 5, 2),
        Some(1)
    );
    assert_eq!(
        place_hiring::quitter_surplus(Some(&target), population::Sex::Man, 10, 5, 1),
        Some(5)
    );
    let fishermen = SexShares {
        women: 100,
        men: 900,
    };
    assert_eq!(
        place_hiring::quitter_surplus(Some(&fishermen), population::Sex::Woman, 5, 1, 2),
        Some(0)
    );
    assert_eq!(
        place_hiring::quitter_surplus(Some(&fishermen), population::Sex::Man, 5, 5, 2),
        Some(0)
    );
    let dairy = SexShares {
        women: 1000,
        men: 0,
    };
    assert_eq!(
        place_hiring::quitter_surplus(Some(&dairy), population::Sex::Man, 5, 1, 2),
        Some(1)
    );
}

#[test]
fn hiring_turn_spends_one_budget_and_keeps_blocked_target_carry() {
    use population::Population;
    let mut rules = demography_fixture_rules();
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    for method in &mut farm.methods {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_target = Some(SexShares {
                    women: 600,
                    men: 400,
                });
                job.sex_max = None;
            }
        }
    }
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let pool = building_job_pools(definition, &[1, 0, 0, 0])
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "peasant_labour")
        .unwrap();
    let mut economy = state_of(place);
    let mut ledger = place_movement::StagedLedger::snapshot_world(&rules, &economy).unwrap();
    let mut named = vec![vec![Population::default()]];
    let mut leave = vec![vec![1]];
    let nearby = BTreeMap::new();
    let input = place_hiring::TurnInputs {
        destination_place: 0,
        destination_building: building,
        job: &pool.job,
        places: pool.places,
        offer: 100_000,
        pass: 1,
        budget: 1,
        nearby: &nearby,
        degree_hours: 0,
    };
    let first = place_hiring::run_turn(
        &rules,
        &mut economy,
        &mut ledger,
        &mut named,
        &mut leave,
        &input,
    )
    .unwrap();
    assert_eq!(first.hired, 0);
    let second_input = place_hiring::TurnInputs {
        pass: 2,
        budget: input.budget - first.hired,
        ..input
    };
    let second = place_hiring::run_turn(
        &rules,
        &mut economy,
        &mut ledger,
        &mut named,
        &mut leave,
        &second_input,
    )
    .unwrap();
    assert_eq!(second.hired, 1);
    assert_eq!(
        economy.places[0].buildings[building].employment[0].sex_jobs["peasant_labour"].women,
        1
    );
    assert_eq!(
        economy.places[0].buildings[building].hire_carries["peasant_labour"],
        population::HireCarry::default()
    );
}

#[test]
fn keeper_turn_hires_only_unemployed_owners_without_quitting() {
    use population::{Population, Sex};
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 2);
    for pop in &mut place.pops {
        pop.cells = Population::default();
        pop.cells.men.adults = 1;
        pop.workers = 1;
        pop.dependents = 0;
    }
    place.pops[0].cells.men.adults = 2;
    place.pops[0].workers = 2;
    let farm = add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels = vec![1, 0, 0, 0];
    let entry = &mut place.buildings[farm].employment[0];
    assert!(entry.add_sex_job("peasant_labour", Sex::Man, 1));
    let entry = entry.clone();
    place.pops[0].employment[farm] = entry;
    let storehouse = add_building(&rules, &mut place, "storehouse", 1);
    let definition = rules
        .buildings
        .iter()
        .find(|b| b.id == "storehouse")
        .unwrap();
    let pool = building_job_pools(definition, &[1])
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "keepers")
        .unwrap();
    let mut economy = state_of(place);
    let mut ledger = place_movement::StagedLedger::snapshot_world(&rules, &economy).unwrap();
    let mut named = vec![vec![Population::default(); 2]];
    let mut leave = vec![vec![2, 1]];
    let nearby = BTreeMap::new();
    let input = place_hiring::TurnInputs {
        destination_place: 0,
        destination_building: storehouse,
        job: &pool.job,
        places: pool.places,
        offer: 0,
        pass: 2,
        budget: 2,
        nearby: &nearby,
        degree_hours: 0,
    };
    let result = place_hiring::run_turn(
        &rules,
        &mut economy,
        &mut ledger,
        &mut named,
        &mut leave,
        &input,
    )
    .unwrap();
    assert_eq!(result.hired, 1);
    assert_eq!(
        economy.places[0].buildings[storehouse].employment[0].workers,
        1
    );
    assert_eq!(
        economy.places[0].buildings[storehouse].employment[1].workers,
        0
    );
    assert_eq!(economy.places[0].buildings[farm].employment[0].workers, 1);
    assert_eq!(leave[0], vec![2, 1]);
}

#[test]
fn monthly_fill_runs_targeted_pass_before_better_paid_untargeted_job() {
    use population::Population;
    let mut rules = demography_fixture_rules();
    let mut targeted = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .clone();
    targeted.id = "targeted_farm".into();
    for method in &mut targeted.methods {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_target = Some(SexShares {
                    women: 1000,
                    men: 0,
                });
                job.sex_max = None;
            }
        }
    }
    for method in &mut rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
    {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_target = None;
                job.sex_max = None;
            }
        }
    }
    rules.buildings.push(targeted);
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    let high = add_building(&rules, &mut place, "farm", 1);
    let low = add_building(&rules, &mut place, "targeted_farm", 1);
    for i in [high, low] {
        place.buildings[i].method_levels = vec![1, 0, 0, 0];
    }
    place.buildings[high]
        .wage_offers
        .insert("peasant_labour".into(), 100_000_000);
    place.buildings[low]
        .wage_offers
        .insert("peasant_labour".into(), 10_000_000);
    let mut economy = state_of(place);
    let named = BTreeMap::from([("fixture".into(), vec![Population::default()])]);
    let nearby = BTreeMap::new();
    let degree_hours = BTreeMap::new();
    let input = place_hiring::FillInputs {
        named: &named,
        nearby: &nearby,
        degree_hours: &degree_hours,
        placement: None,
    };
    place_hiring::fill_places(&rules, &mut economy, &input).unwrap();
    assert_eq!(economy.places[0].buildings[high].employment[0].workers, 0);
    assert_eq!(
        economy.places[0].buildings[low].employment[0].sex_jobs["peasant_labour"].women,
        1
    );
}

#[test]
fn monthly_fill_shares_a_jobs_intake_budget_across_both_passes() {
    use population::Population;
    let mut rules = demography_fixture_rules();
    rules.hire_pm = 100;
    for method in &mut rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
    {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_target = Some(SexShares {
                    women: 600,
                    men: 400,
                });
                job.sex_max = None;
            }
        }
    }
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    place.buildings[building]
        .wage_offers
        .insert("peasant_labour".into(), 100_000);
    let mut economy = state_of(place);
    let named = BTreeMap::from([("fixture".into(), vec![Population::default()])]);
    let nearby = BTreeMap::new();
    let degree_hours = BTreeMap::new();
    let input = place_hiring::FillInputs {
        named: &named,
        nearby: &nearby,
        degree_hours: &degree_hours,
        placement: None,
    };
    place_hiring::fill_places(&rules, &mut economy, &input).unwrap();
    let entry = &economy.places[0].buildings[building].employment[0];
    assert_eq!(entry.workers, 1);
    assert_eq!(
        entry.sex_jobs["peasant_labour"],
        SexCounts { men: 1, women: 0 }
    );
    assert_eq!(
        economy.places[0].buildings[building].hire_carries["peasant_labour"],
        population::HireCarry::from_permille(600).unwrap()
    );
}

#[test]
fn monthly_nonvital_phase_keeps_cells_and_fills_jobs_without_legacy_births_or_deaths() {
    use population::Population;
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    place.buildings[building]
        .wage_offers
        .insert("peasant_labour".into(), 100_000);
    let before = place.pops[0].cells.clone();
    let prices = vec![place.prices_milli.clone()];
    let mut economy = state_of(place);
    let mut production = ProductionLedger::new(rules.goods.len(), rules.herd_species.len());
    production.places.push(PlaceProductionLedger::new(
        "fixture",
        rules.goods.len(),
        rules.herd_species.len(),
    ));
    production.intake_pm = vec![vec![1000]];
    let named = BTreeMap::from([("fixture".into(), vec![Population::default()])]);
    let shelter = BTreeMap::new();
    let nearby = BTreeMap::new();
    let quality = BTreeMap::new();
    let degree_hours = BTreeMap::new();
    let input = place_hiring::MonthlyInputs {
        date: at(1, 12),
        named: &named,
        shelter: &shelter,
        nearby: &nearby,
        prices: &prices,
        quality: &quality,
        degree_hours: &degree_hours,
    };
    place_hiring::monthly_phase(&rules, &mut economy, &mut production, &input).unwrap();
    assert_eq!(economy.places[0].pops[0].cells, before);
    assert_eq!(economy.places[0].pops[0].workers, 2);
    assert_eq!(economy.places[0].pops[0].dependents, 0);
    assert_eq!(
        economy.places[0].buildings[building].employment[0].workers,
        1
    );
    assert_eq!(economy.places[0].pops[0].counters.current.births, 0);
    assert_eq!(economy.places[0].pops[0].counters.current.deaths, 0);
}
