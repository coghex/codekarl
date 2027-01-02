//! Harvest hiring, attendance, allocation and intake.

use super::*;
use crate::fixtures::clientship_world::{
    add_base_clientship, add_building, date, good_index, init_disease_and_conditions,
    make_building, set_pop_people,
};

fn harvest_labour_world(
    rules: &Rules,
    client_men: u64,
    client_women: u64,
    demesne_crop_levels: u32,
) -> EconomyState {
    let mut place = fixtures::place(rules, 2);
    place.id = "seat".to_owned();
    place.buildings.clear();
    for pop in &mut place.pops {
        pop.employment.clear();
    }
    place.pops[0].id = ck_sim::pop_id(1);
    place.pops[0].kind = "noble".to_owned();
    place.pops[0].culture = "mumu".to_owned();
    set_pop_people(&mut place.pops[0], 5, 5);
    init_disease_and_conditions(rules, &mut place.pops[0]);

    place.pops[1].id = ck_sim::pop_id(2);
    place.pops[1].kind = "peasant".to_owned();
    place.pops[1].culture = "mumu".to_owned();
    set_pop_people(&mut place.pops[1], client_men, client_women);
    init_disease_and_conditions(rules, &mut place.pops[1]);

    if demesne_crop_levels > 0 {
        let def = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
        let crop_method = def
            .methods
            .iter()
            .position(|m| m.id == "demesne_farming")
            .unwrap();
        let mut ml = vec![0; def.methods.len()];
        ml[crop_method] = demesne_crop_levels;
        let mut demesne =
            make_building(rules, "demesne", &ml, 2, vec![0; rules.herd_species.len()]);
        assert!(demesne.employment[0].add_sex_job("steward", Sex::Man, 2));
        demesne.wage_offers.insert("field_hands".into(), 5_000);
        demesne.wage_offers.insert("steward".into(), 7_500);
        add_building(&mut place, demesne);
    }

    let mut contracts = ContractBook::default();
    contracts
        .credit
        .insert(ck_sim::pop_id(1), Credit::new(500).unwrap());
    contracts
        .credit
        .insert(ck_sim::pop_id(2), Credit::new(500).unwrap());
    add_base_clientship(
        &mut contracts,
        ck_sim::pop_id(1),
        ck_sim::pop_id(2),
        date(768, 3, 1),
    );

    EconomyState {
        places: vec![place],
        next_pop_serial: 3,
        contracts,
        ..EconomyState::default()
    }
}

#[test]
fn labour_hiring_counts_days_sex_max_full_or_missing_buildings_and_credit() {
    let rules = fixtures::shipped();

    // 1. Client of 200 owes 20 days -> 2 workers × 10 days.
    let mut state200 = harvest_labour_world(&rules, 100, 100, 2);
    let named = vec![vec![Population::default(); 2]];
    crate::harvest_labour::hire_harvest_labour(&rules, &mut state200, &named).unwrap();
    let emp = &state200.places[0].buildings[0].employment[1];
    assert_eq!(emp.jobs.get("field_hands"), Some(&2));
    assert_eq!(emp.labour_total("field_hands"), 2);
    assert_eq!(emp.labour["field_hands"].len(), 1);
    assert_eq!(emp.labour["field_hands"][0].remaining_days, 10);
    assert_eq!(emp.labour["field_hands"][0].count, 2);
    assert_eq!(state200.contracts.credit[&ck_sim::pop_id(2)].value(), 500);

    // 2. Client of 150 owes 15 days -> 1 worker × 10 days + 1 worker × 5 days.
    let mut state150 = harvest_labour_world(&rules, 75, 75, 2);
    crate::harvest_labour::hire_harvest_labour(&rules, &mut state150, &named).unwrap();
    let emp150 = &state150.places[0].buildings[0].employment[1];
    assert_eq!(emp150.jobs.get("field_hands"), Some(&2));
    let mut days: Vec<u8> = emp150.labour["field_hands"]
        .iter()
        .flat_map(|s| std::iter::repeat_n(s.remaining_days, usize::try_from(s.count).unwrap()))
        .collect();
    days.sort_unstable();
    assert_eq!(days, vec![5, 10]);

    // 3. field_hands sex_max women = 100‰: with 2 levels (8 places -> max 1 woman) and women's place full,
    // and client having ONLY free women (200 women, 0 men), 0 hired and client loses credit on all 20 days!
    let mut women_only = harvest_labour_world(&rules, 0, 200, 2);
    // Fill the 1 allowed woman slot with pop 0 (or another worker) so room.women == 0 while room.men > 0.
    assert!(women_only.places[0].buildings[0].employment[0].add_sex_job(
        "field_hands",
        Sex::Woman,
        1
    ));
    women_only.places[0].pops[0].employment[0] =
        women_only.places[0].buildings[0].employment[0].clone();
    crate::harvest_labour::hire_harvest_labour(&rules, &mut women_only, &named).unwrap();
    assert_eq!(
        women_only.places[0].buildings[0].employment[1].labour_total("field_hands"),
        0
    );
    assert_eq!(
        women_only.contracts.credit[&ck_sim::pop_id(2)].value(),
        450,
        "client loses full 50 pm credit on all 20 unmet days"
    );

    // 4. Lord with no crop building -> owed nothing, 0 credit loss.
    let mut no_crop = harvest_labour_world(&rules, 100, 100, 0);
    crate::harvest_labour::hire_harvest_labour(&rules, &mut no_crop, &named).unwrap();
    assert_eq!(no_crop.contracts.credit[&ck_sim::pop_id(2)].value(), 500);

    // 5. Lord whose crop places are full -> takes no labour, client loses no credit.
    let mut full = harvest_labour_world(&rules, 100, 100, 1);
    // 1 level of demesne_farming has 4 field_hands places; fill all 4.
    assert!(full.places[0].buildings[0].employment[0].add_sex_job("field_hands", Sex::Man, 4));
    full.places[0].pops[0].employment[0] = full.places[0].buildings[0].employment[0].clone();
    crate::harvest_labour::hire_harvest_labour(&rules, &mut full, &named).unwrap();
    assert_eq!(
        full.places[0].buildings[0].employment[1].labour_total("field_hands"),
        0
    );
    assert_eq!(full.contracts.credit[&ck_sim::pop_id(2)].value(), 500);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Exercises daily attendance, output, zero wages, save/reload, death, switch settlement and exclusions."
)]
fn labour_attendance_output_zero_wages_save_reload_death_switch_and_exclusions() {
    let rules = fixtures::shipped();
    let named = vec![vec![Population::default(); 2]];
    let mut state = harvest_labour_world(&rules, 100, 100, 2);
    crate::harvest_labour::hire_harvest_labour(&rules, &mut state, &named).unwrap();

    // Run 5 morning attendance + daily raw production days (2..=6 September -> grain harvest month,
    // 5 days * 2 workers = 10 labour days).
    let mut baseline = harvest_labour_world(&rules, 100, 100, 2);
    let mut labour_oats = 0_u64;
    let mut baseline_oats = 0_u64;
    let oats = good_index(&rules, "oats");
    let prices = state.places[0].prices_milli.clone();
    for day in 2..=6_u8 {
        let d = date(768, 9, day);
        let today_l = ck_economy_production::internal::testing::sample_attendance(
            &mut state.places[0],
            false,
        )
        .unwrap();
        let today_b = ck_economy_production::internal::testing::sample_attendance(
            &mut baseline.places[0],
            false,
        )
        .unwrap();
        let raw_l = ck_economy_consumption::daily_stage::RawPlaceDay {
            rules: &rules,
            contracts: &state.contracts,
            waters: &state.places[0].waters.clone(),
            seed: 0,
            date: d,
            quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            prices: &prices,
            today: &today_l,
            crews: &BTreeMap::new(),
            reserved_stock: &[vec![0; rules.goods.len()]],
            reserved_pantry_milli: &[vec![0; rules.goods.len()]],
        }
        .settle(&mut state.places[0])
        .unwrap();
        let raw_b = ck_economy_consumption::daily_stage::RawPlaceDay {
            rules: &rules,
            contracts: &baseline.contracts,
            waters: &baseline.places[0].waters.clone(),
            seed: 0,
            date: d,
            quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            prices: &prices,
            today: &today_b,
            crews: &BTreeMap::new(),
            reserved_stock: &[vec![0; rules.goods.len()]],
            reserved_pantry_milli: &[vec![0; rules.goods.len()]],
        }
        .settle(&mut baseline.places[0])
        .unwrap();
        labour_oats += raw_l.ledger.produced[oats];
        baseline_oats += raw_b.ledger.produced[oats];
    }
    assert!(
        labour_oats > baseline_oats,
        "crop output rises with harvest labour workers"
    );
    assert_eq!(state.places[0].buildings[0].labour_days["field_hands"], 10);
    assert!(
        !state.places[0]
            .trade
            .worked_days_millionths
            .keys()
            .any(|&(_, pop, _)| pop == 1),
        "labour workers accrue zero paid wage days"
    );
    // CK-439 headcount attendance excludes labour workers.
    let def = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    let pools = crate::level_job_pools(def, &state.places[0].buildings[0].method_levels).unwrap();
    let headcount =
        crate::staffed_job_days(&pools, &state.places[0].buildings[0].employment[1], 31, 0)
            .unwrap();
    assert!(headcount.iter().all(|&days| days == 0));

    // Save on day 5 (both serving) and reload preserves flags and the 10 labour days!
    let mut encoded = Vec::new();
    state.encode(&mut encoded).unwrap();
    let mut reader = Reader::new(&encoded);
    let reloaded = EconomyState::decode(&mut reader).unwrap();
    assert_eq!(
        reloaded.places[0].buildings[0].labour_days["field_hands"],
        10
    );
    assert_eq!(
        reloaded.places[0].buildings[0].employment[1].labour["field_hands"][0].remaining_days,
        5
    );

    // Noon death on day 5: credited for day 5 already, worker dies, removed and NOT replaced.
    let mut death_state = reloaded.clone();
    crate::place_deaths::remove_from_job_with_estates(
        &rules,
        &mut death_state.places[0],
        1,
        &Population::default(),
        Sex::Man,
        &crate::population::EmploymentChoice::Job {
            building: 0,
            job: "field_hands".into(),
        },
        &mut death_state.contracts,
    )
    .unwrap();
    assert_eq!(
        death_state.places[0].buildings[0].employment[1].labour_total("field_hands"),
        1
    );
    assert_eq!(
        death_state.places[0].buildings[0].labour_days["field_hands"],
        10
    );

    // Method switch / settlement on day 7 settles demesne_farming away -> labour workers go straight
    // to the free pool and are NEVER transferred to another vacant job in the building; save & reload
    // preserves the release.
    let mut switch_state = reloaded.clone();
    let bee_method = def
        .methods
        .iter()
        .position(|m| m.id == "beekeeping")
        .unwrap();
    let crop_method = def
        .methods
        .iter()
        .position(|m| m.id == "demesne_farming")
        .unwrap();
    // Pause all demesne_farming levels so field_hands has 0 places while beekeeping has an open vacancy.
    for rec in &mut switch_state.places[0].buildings[0].level_records {
        if rec.method as usize == crop_method {
            rec.paused = true;
        }
    }
    switch_state.places[0].buildings[0].method_levels[bee_method] = 1;
    switch_state.places[0].buildings[0]
        .wage_offers
        .insert("beekeeper".into(), 10_000);
    switch_state.places[0].buildings[0]
        .level_records
        .push(crate::LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            weight_pm: 1000,
            boat: None,
            boat_wear: ck_economy_consumption::boat_wear::BoatWear::default(),
            number: 99,
            method: u32::try_from(bee_method).unwrap(),
            ground: Some("pasture".to_owned()),
            paused: false,
            paydays: crate::MATURE_PAYDAYS,
            paydays_at_pause: None,
            paused_month: None,
            upkeep_year: BTreeMap::new(),
            shear_month: crate::upkeep::ShearMonth::default(),
            unpaid_work: BTreeMap::new(),
            unpaid_month: BTreeMap::new(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
        });
    switch_state.places[0].buildings[0].levels += 1;
    switch_state.places[0].buildings[0].units += def.methods[bee_method].size_units;
    let (suit, graz) = crate::derive_level_sums(
        &rules,
        def,
        &switch_state.places[0].buildings[0].level_records,
    )
    .unwrap();
    switch_state.places[0].buildings[0].method_suitability = suit;
    switch_state.places[0].buildings[0].herd_grazing_sums = graz;
    let waters_snap = switch_state.places[0].waters.clone();
    let place_id_snap = switch_state.places[0].id.clone();
    let when_day7 = GameTime::from_date(date(768, 9, 7)).unwrap();
    let place = &mut switch_state.places[0];
    crate::worker_settlement::settle_sex_jobs(
        &rules,
        &prices,
        &mut place.pops,
        &mut place.buildings,
        &mut place.trade,
        def,
        0,
        &place_id_snap,
        when_day7,
        7,
        9,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        None,
        &waters_snap,
    )
    .unwrap();
    let mut enc2 = Vec::new();
    switch_state.encode(&mut enc2).unwrap();
    let reloaded2 = EconomyState::decode(&mut Reader::new(&enc2)).unwrap();
    assert_eq!(
        reloaded2.places[0].buildings[0].employment[1].labour_total("field_hands"),
        0,
        "settling paused crop levels releases labour workers"
    );
    assert_eq!(
        reloaded2.places[0].buildings[0].employment[1]
            .jobs
            .get("beekeeper")
            .copied()
            .unwrap_or(0),
        0,
        "released labour workers never transfer into another job in the building"
    );
    assert_eq!(
        reloaded2.places[0].buildings[0].employment[1].workers, 0,
        "released labour workers return straight to client's free pool"
    );

    // Run remaining 5 days on `state` -> labour_days reaches 20, release_finished_labour returns both to free pool!
    for _ in 0..5 {
        ck_economy_production::internal::testing::sample_attendance(&mut state.places[0], false)
            .unwrap();
    }
    assert_eq!(state.places[0].buildings[0].labour_days["field_hands"], 20);
    crate::harvest_labour::release_finished_labour(&mut state).unwrap();
    assert_eq!(
        state.places[0].buildings[0].employment[1]
            .jobs
            .get("field_hands"),
        None,
        "workers return straight to free pool after their 10th morning"
    );
    // Save on 20 August (both gone) and reload keeps the 20-day ledger.
    let mut enc3 = Vec::new();
    state.encode(&mut enc3).unwrap();
    let reloaded3 = EconomyState::decode(&mut Reader::new(&enc3)).unwrap();
    assert_eq!(
        reloaded3.places[0].buildings[0].labour_days["field_hands"],
        20
    );

    // Exclusion check: client whose ONLY adult is a labour worker has 0 free hands for trade/builds/expeditions!
    let mut only_one = harvest_labour_world(&rules, 1, 0, 1);
    crate::harvest_labour::hire_harvest_labour(&rules, &mut only_one, &named).unwrap();
    assert_eq!(
        only_one.places[0].buildings[0].employment[1].labour_total("field_hands"),
        1
    );
    assert_eq!(
        ck_economy::internal::hiring_tests::free_hand_count(&only_one.places[0], 1).unwrap(),
        0,
        "trade jobs and expedition dispatch see 0 available hands when only adult is a labour worker"
    );
    assert!(
        ck_economy::internal::hiring_tests::plan_reserve_hands(&rules, &only_one.places[0], 1, 1)
            .is_err(),
        "select_hands refuses to draft a labour worker when no non-labour adult is available"
    );
    // With 1 labour worker + 1 free adult, only the 1 free adult can be reserved (never the labour worker).
    let mut one_plus_one = harvest_labour_world(&rules, 2, 0, 1);
    crate::harvest_labour::hire_harvest_labour(&rules, &mut one_plus_one, &named).unwrap();
    assert_eq!(
        one_plus_one.places[0].buildings[0].employment[1].labour_total("field_hands"),
        1
    );
    assert_eq!(
        ck_economy::internal::hiring_tests::free_hand_count(&one_plus_one.places[0], 1).unwrap(),
        1
    );
    let (by_building, rows) = ck_economy::internal::hiring_tests::plan_reserve_hands(
        &rules,
        &one_plus_one.places[0],
        1,
        1,
    )
    .unwrap();
    assert!(
        by_building.is_empty(),
        "only the free adult is taken, not the labour worker"
    );
    assert_eq!(rows.iter().map(|r| r.count).sum::<u64>(), 1);
    assert!(
        ck_economy::internal::hiring_tests::plan_reserve_hands(
            &rules,
            &one_plus_one.places[0],
            1,
            2
        )
        .is_err()
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Tests control vs harvest-labour intake budget and live capacity bound in one fixture."
)]
fn harvest_labour_preserves_ordinary_monthly_intake_budget_while_counting_against_capacity() {
    let rules = fixtures::shipped();

    // Build an August place with:
    // - pop 0: noble lord owning a demesne with 5 levels of demesne_farming (20 field_hands places)
    // - pop 1: base client peasant with 200 people (owes 20 days -> 2 unpaid harvest labour workers)
    // - pop 2: labourer pop with 50 free men eligible for paid field_hands hiring
    let build_world = |with_contract: bool| {
        let mut place = fixtures::place(&rules, 3);
        place.id = "seat".to_owned();
        place.buildings.clear();
        for pop in &mut place.pops {
            pop.employment.clear();
        }
        place.pops[0].id = ck_sim::pop_id(1);
        place.pops[0].kind = "noble".to_owned();
        place.pops[0].culture = "mumu".to_owned();
        set_pop_people(&mut place.pops[0], 10, 10);
        init_disease_and_conditions(&rules, &mut place.pops[0]);

        place.pops[1].id = ck_sim::pop_id(2);
        place.pops[1].kind = "peasant".to_owned();
        place.pops[1].culture = "mumu".to_owned();
        set_pop_people(&mut place.pops[1], 100, 100);
        init_disease_and_conditions(&rules, &mut place.pops[1]);

        place.pops[2].id = ck_sim::pop_id(3);
        place.pops[2].kind = "labourer".to_owned();
        place.pops[2].culture = "mumu".to_owned();
        set_pop_people(&mut place.pops[2], 50, 50);
        init_disease_and_conditions(&rules, &mut place.pops[2]);

        let def = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
        let crop = def
            .methods
            .iter()
            .position(|m| m.id == "demesne_farming")
            .unwrap();
        let mut ml = vec![0; def.methods.len()];
        ml[crop] = 5; // 5 * 4 = 20 field_hands places -> hire_pm=100 gives 2 paid hires!
        let mut demesne =
            make_building(&rules, "demesne", &ml, 3, vec![0; rules.herd_species.len()]);
        assert!(demesne.employment[0].add_sex_job("steward", Sex::Man, 5));
        demesne.wage_offers.insert("field_hands".into(), 50_000);
        demesne.wage_offers.insert("steward".into(), 1_000_000);
        add_building(&mut place, demesne);

        let mut contracts = ContractBook::default();
        for pop in &place.pops {
            contracts.credit.insert(pop.id, Credit::new(500).unwrap());
        }
        if with_contract {
            add_base_clientship(
                &mut contracts,
                ck_sim::pop_id(1),
                ck_sim::pop_id(2),
                date(768, 3, 1),
            );
        }
        EconomyState {
            places: vec![place],
            next_pop_serial: 4,
            contracts,
            ..EconomyState::default()
        }
    };

    let run_august_fill = |state: &mut EconomyState| {
        let prices = vec![state.places[0].prices_milli.clone()];
        let named = BTreeMap::from([("seat".to_owned(), vec![Population::default(); 3])]);
        let nearby = BTreeMap::new();
        let quality = BTreeMap::from([(
            "seat".to_owned(),
            crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        )]);
        let degree_hours = BTreeMap::new();
        let input = crate::place_hiring::FillInputs {
            named: &named,
            nearby: &nearby,
            placement: Some(crate::place_hiring::FillPlacement {
                year: 768,
                month: 8,
                month_days: 31,
                prices: &prices,
                quality: &quality,
            }),
            degree_hours: &degree_hours,
        };
        crate::place_hiring::fill_places(&rules, state, &input).unwrap();
    };

    let mut control = build_world(false);
    run_august_fill(&mut control);
    let control_paid = control.places[0].buildings[0].employment[2]
        .jobs
        .get("field_hands")
        .copied()
        .unwrap_or(0);
    assert_eq!(
        control_paid, 2,
        "control hires 2 paid field hands out of 20 places"
    );

    let mut with_labour = build_world(true);
    run_august_fill(&mut with_labour);
    let labour_hired = with_labour.places[0].buildings[0].employment[1].labour_total("field_hands");
    let paid_hired = with_labour.places[0].buildings[0].employment[2]
        .jobs
        .get("field_hands")
        .copied()
        .unwrap_or(0);
    assert_eq!(labour_hired, 2, "2 unpaid harvest labour workers hired");
    assert_eq!(
        paid_hired, 2,
        "harvest labour must not shrink the separate ordinary monthly intake budget"
    );

    // Capacity bound: 18 ordinary workers + 2 harvest labour workers = all 20 places full -> 0 paid hires!
    let mut full = build_world(true);
    assert!(full.places[0].buildings[0].employment[2].add_sex_job("field_hands", Sex::Man, 18));
    full.places[0].pops[2].employment[0] = full.places[0].buildings[0].employment[2].clone();
    run_august_fill(&mut full);
    assert_eq!(
        full.places[0].buildings[0].employment[1].labour_total("field_hands"),
        2
    );
    assert_eq!(
        full.places[0].buildings[0].employment[2]
            .jobs
            .get("field_hands")
            .copied()
            .unwrap_or(0),
        18,
        "paid hiring still respects live capacity including harvest labour workers"
    );
}

#[test]
fn harvest_labour_skips_beekeeping_only_demesne() {
    let rules = fixtures::shipped();
    let mut state = harvest_labour_world(&rules, 100, 100, 0);
    let def = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    let bee = def
        .methods
        .iter()
        .position(|m| m.id == "beekeeping")
        .unwrap();
    let mut ml = vec![0; def.methods.len()];
    ml[bee] = 2;
    let mut demesne = make_building(&rules, "demesne", &ml, 2, vec![0; rules.herd_species.len()]);
    demesne.wage_offers.insert("beekeeper".into(), 5_000);
    add_building(&mut state.places[0], demesne);

    let named = vec![vec![Population::default(); 2]];
    crate::harvest_labour::hire_harvest_labour(&rules, &mut state, &named).unwrap();
    assert_eq!(
        state.places[0].buildings[0].employment[1].labour_total("beekeeper"),
        0,
        "beekeeping-only demesne has no crop job and takes no harvest labour"
    );
    assert_eq!(state.places[0].buildings[0].employment[1].workers, 0);
    assert_eq!(
        state.contracts.credit[&ck_sim::pop_id(2)].value(),
        500,
        "lord with no crop job takes no labour and client loses no credit"
    );
}

#[test]
fn harvest_labour_runs_pass_one_across_all_buildings_before_pass_two_fallback() {
    let mut rules = fixtures::shipped();
    // Give farm's mixed_farming peasant_labour a women-called sex_target so Pass 1 calls for women there,
    // while demesne_farming's field_hands calls for men (sex_target women=0, sex_max women=100).
    let farm_def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    for method in &mut farm_def.methods {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_target = Some(crate::SexShares {
                    women: 1000,
                    men: 0,
                });
            }
        }
    }

    // Base client owes 1 worker (10 people -> 1 day -> 1 worker) and has ONLY women free.
    let mut state = harvest_labour_world(&rules, 0, 10, 3);
    // Building 0: larger demesne (3 levels, 12 field_hands places -> room for 1 woman on Pass 2 fallback).
    // Building 1: smaller lord-owned crop farm (1 level, 10 peasant_labour places -> calls for women on Pass 1).
    let farm_def_ro = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let mixed_idx = farm_def_ro
        .methods
        .iter()
        .position(|m| m.id == "mixed_farming")
        .unwrap();
    let mut farm_ml = vec![0; farm_def_ro.methods.len()];
    farm_ml[mixed_idx] = 1;
    let mut farm = make_building(
        &rules,
        "farm",
        &farm_ml,
        2,
        vec![0; rules.herd_species.len()],
    );
    farm.heir = Some(0); // Lord (pop 0) owns the smaller crop farm.
    add_building(&mut state.places[0], farm);

    let named = vec![vec![Population::default(); 2]];
    crate::harvest_labour::hire_harvest_labour(&rules, &mut state, &named).unwrap();

    assert_eq!(
        state.places[0].buildings[0].employment[1].labour_total("field_hands"),
        0,
        "larger demesne must not take woman on Pass 2 before smaller farm runs Pass 1"
    );
    assert_eq!(
        state.places[0].buildings[1].employment[1].labour_total("peasant_labour"),
        1,
        "smaller farm hires the woman on Pass 1 (called sex)"
    );
}

#[test]
fn harvest_labour_runs_pass_one_across_competing_clients_before_pass_two_fallback() {
    let rules = fixtures::shipped();
    // 4 pops at one place:
    // - pop 0: noble lord owning a 3-level demesne_farming demesne (12 field_hands places, calls for men, max 1 woman)
    // - pop 1: labourer pop occupying 11 of the 12 field_hands places with men (leaving 1 vacancy!)
    // - pop 2: earlier base client (contract 1) with ONLY women free (10 women, 0 men -> owes 1 worker)
    // - pop 3: later base client (contract 2) with men free (10 men, 0 women -> owes 1 worker)
    let mut place = fixtures::place(&rules, 2);
    while place.pops.len() < 4 {
        let extra = place.pops[1].clone();
        place.pops.push(extra);
    }
    place.id = "seat".to_owned();
    place.buildings.clear();
    for pop in &mut place.pops {
        pop.employment.clear();
    }
    place.pops[0].id = ck_sim::pop_id(1);
    place.pops[0].kind = "noble".to_owned();
    place.pops[0].culture = "mumu".to_owned();
    set_pop_people(&mut place.pops[0], 5, 5);
    init_disease_and_conditions(&rules, &mut place.pops[0]);

    place.pops[1].id = ck_sim::pop_id(2);
    place.pops[1].kind = "labourer".to_owned();
    place.pops[1].culture = "mumu".to_owned();
    set_pop_people(&mut place.pops[1], 20, 0);
    init_disease_and_conditions(&rules, &mut place.pops[1]);

    place.pops[2].id = ck_sim::pop_id(3);
    place.pops[2].kind = "peasant".to_owned();
    place.pops[2].culture = "mumu".to_owned();
    set_pop_people(&mut place.pops[2], 0, 10);
    init_disease_and_conditions(&rules, &mut place.pops[2]);

    place.pops[3].id = ck_sim::pop_id(4);
    place.pops[3].kind = "peasant".to_owned();
    place.pops[3].culture = "mumu".to_owned();
    set_pop_people(&mut place.pops[3], 10, 0);
    init_disease_and_conditions(&rules, &mut place.pops[3]);

    let def = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    let crop = def
        .methods
        .iter()
        .position(|m| m.id == "demesne_farming")
        .unwrap();
    let mut ml = vec![0; def.methods.len()];
    ml[crop] = 3; // 12 field_hands places -> 11 paid men leaves 1 vacancy!
    let mut demesne = make_building(&rules, "demesne", &ml, 4, vec![0; rules.herd_species.len()]);
    assert!(demesne.employment[1].add_sex_job("field_hands", Sex::Man, 11));
    add_building(&mut place, demesne);

    let mut contracts = ContractBook::default();
    for pop in &place.pops {
        contracts.credit.insert(pop.id, Credit::new(500).unwrap());
    }
    // Earlier contract is the women-only client; later contract is the men-available client.
    add_base_clientship(
        &mut contracts,
        ck_sim::pop_id(1),
        ck_sim::pop_id(3),
        date(768, 3, 1),
    );
    add_base_clientship(
        &mut contracts,
        ck_sim::pop_id(1),
        ck_sim::pop_id(4),
        date(768, 4, 1),
    );

    let mut state = EconomyState {
        places: vec![place],
        next_pop_serial: 5,
        contracts,
        ..EconomyState::default()
    };
    let named = vec![vec![Population::default(); 4]];
    crate::harvest_labour::hire_harvest_labour(&rules, &mut state, &named).unwrap();

    assert_eq!(
        state.places[0].buildings[0].employment[2].labour_total("field_hands"),
        0,
        "earlier women-only client must not take the last vacancy on fallback Pass 2 before later client's Pass 1"
    );
    assert_eq!(
        state.places[0].buildings[0].employment[3].labour_total("field_hands"),
        1,
        "later client's called-sex man takes the last vacancy in Pass 1"
    );
    assert_eq!(
        state.contracts.credit[&ck_sim::pop_id(3)].value(),
        500,
        "earlier client loses no credit when the lord's building is full after Pass 1"
    );
    assert_eq!(state.contracts.credit[&ck_sim::pop_id(4)].value(), 500);
}
