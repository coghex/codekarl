//! Pause transitions.

use super::*;

#[test]
fn paused_source_contributes_only_the_live_herd_to_its_own_output() {
    let (rules, mut place) = fixture(100, "oats");
    place.buildings[0].level_records[0].paused = true;
    let building = &place.buildings[0];
    let def = rules
        .buildings
        .iter()
        .find(|def| def.id == building.kind)
        .unwrap();
    let actual = own_output(
        &rules,
        &place,
        building,
        def,
        &building.level_records[0],
        1,
        &crate::FarmlandQuality::uniform(1000),
    )
    .unwrap();
    let herd = herd_output(&rules, &place, building, def, &building.herds, None).unwrap();
    assert_eq!(actual, herd);
}

#[test]
fn fully_paused_level_prices_its_occupied_ground_without_spare_land() {
    let (rules, mut place) = fixture(100, "oats");
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.prices_milli.fill(1000);
    let building = &mut place.buildings[0];
    building.herds.fill(0);
    building.level_records[0].paused = true;
    building.employment.fill(crate::Employment::default());
    commit_wage_offers(
        &rules,
        &mut place,
        Some(&LandCounts::default()),
        1,
        &crate::FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert!(place.buildings[0].wage_offers["peasant_labour"] > 0);
}

#[test]
fn material_level_closes_outside_its_season_even_at_zero_profit() {
    let (mut rules, mut place) = fixture(100, "oats");
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.pops[0].workers = 10;
    place.pops[1].workers = 1;
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    def.methods[0].resource = "clay".into();
    def.methods[0].cells_per_level = Some(2);
    def.methods[0].grows = false;
    let offers = def.methods[0]
        .jobs
        .iter()
        .map(|job| (job.id.clone(), 0))
        .collect();
    rules.seasons.insert(
        "clay".into(),
        vec![0, 0, 0, 0, 200, 200, 200, 200, 200, 0, 0, 0],
    );
    let building = &mut place.buildings[0];
    building.abandoned = false;
    building.level_records[0].ground = None;
    building.heir = None;
    building.level_records[0].unpaid_work.clear();
    building.wage_offers = offers;
    assert_eq!(building.kind, "farm");
    assert_eq!(building.level_records[0].method, 0);
    assert!(!building.level_records[0].paused);
    place.prices_milli.fill(0);
    let owners = crate::resolve_owner_shares(&mut place, 0).unwrap();
    assert_eq!(owners[0], 1000);
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let profit = monthly_level_profit(
        &rules,
        &place.pops,
        &place.prices_milli,
        &place.buildings[0],
        def,
        &place.buildings[0].level_records[0],
        &owners,
        10,
        &crate::FarmlandQuality::uniform(1000),
        &place.waters,
    )
    .unwrap();
    assert_eq!(profit.magnitude.numerator, Big::default());
    monthly_pause(
        &rules,
        &mut place,
        10,
        &crate::FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert!(place.buildings[0].level_records[0].paused);
    assert_eq!(place.buildings[0].employment[0].workers, 0);
    assert_eq!(place.buildings[0].paused_owners.get(&0), Some(&1000));
    let usage = Usage::new(&rules, &place).unwrap();
    assert_eq!(usage.materials["clay"], 2000);
    let oats = crate::tests::good_at(&rules, "oats");
    place.prices_milli[oats] = 1000;
    monthly_pause(
        &rules,
        &mut place,
        5,
        &crate::FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert!(!place.buildings[0].level_records[0].paused);
    assert_eq!(place.buildings[0].paused_owners.get(&0), Some(&1000));
    assert_eq!(Usage::new(&rules, &place).unwrap().materials["clay"], 2000);
}

#[test]
fn zero_monthly_profit_keeps_the_previous_pause_state() {
    let (mut rules, mut place) = fixture(100, "oats");
    crate::tests::stock_fixture_upkeep(&rules, &mut place.buildings[0]);
    crate::fixtures::without_byproducts(&mut rules);
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.pops[0].workers = 1;
    place.pops[1].workers = 1;
    place.prices_milli.fill(1000);
    // Keep the constructed output and wages exactly equal despite tool upkeep.
    let wood = crate::tests::good_at(&rules, "hardwood");
    place.prices_milli[wood] = 0;
    // CK-499 requires iron, or a complete makeshift pair, for full output.
    // Keep this fixture's original exact-zero profit with iron at no cost.
    let iron = crate::tests::good_at(&rules, "iron_tools");
    place.prices_milli[iron] = 0;
    place.buildings[0]
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 1000);
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    def.methods[0].jobs[0].places = 1;
    def.methods[0].annual_output = BTreeMap::from([("oats".into(), 12)]);
    let job = def.methods[0].jobs[0].id.clone();
    let building = &mut place.buildings[0];
    building.abandoned = false;
    building.heir = Some(1);
    building.wage_offers = BTreeMap::from([(job.clone(), 1000)]);
    building.employment.fill(crate::Employment::default());
    building.employment[0].jobs.insert(job, 1);
    building.employment[0].workers = 1;
    place.pops[0].employment[0] = building.employment[0].clone();
    monthly_pause(
        &rules,
        &mut place,
        1,
        &crate::FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert!(!place.buildings[0].level_records[0].paused);
    place.buildings[0].level_records[0].paused = true;
    place.buildings[0]
        .employment
        .fill(crate::Employment::default());
    place.pops[0].employment[0] = crate::Employment::default();
    place.buildings[0].paused_owners = BTreeMap::from([(1, 1000)]);
    monthly_pause(
        &rules,
        &mut place,
        1,
        &crate::FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert!(place.buildings[0].level_records[0].paused);
}

#[test]
fn one_sea_cell_allows_several_sea_levels_but_no_pond_level() {
    let (rules, place) = fixture(100, "oats");
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let sea = farm.methods.iter().find(|m| m.id == "sea_fishing").unwrap();
    let pond = farm
        .methods
        .iter()
        .find(|m| m.id == "pond_fishing")
        .unwrap();
    let land = LandCounts {
        sea: 1,
        ..LandCounts::default()
    };
    let usage = Usage::new(&rules, &place).unwrap();
    assert_eq!(
        capacity_grounds(
            &rules,
            farm,
            &land,
            &crate::FarmlandQuality::of(&land).unwrap(),
            &usage,
            &[],
            sea,
            2
        ),
        vec![None, None]
    );
    assert!(
        capacity_grounds(
            &rules,
            farm,
            &land,
            &crate::FarmlandQuality::of(&land).unwrap(),
            &usage,
            &[],
            pond,
            1
        )
        .is_empty()
    );
}

#[test]
fn fishing_offer_uses_unconditional_local_catch_expectations() {
    let (rules, place) = fixture(100, "oats");
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let sea = farm.methods.iter().find(|m| m.id == "sea_fishing").unwrap();
    let prices = vec![1; rules.goods.len()];
    let mut waters = place.waters.clone();
    waters.rough_pm[6] = 100;
    let forecast = monthly_level_value(
        &rules,
        farm,
        &prices,
        sea,
        None,
        7,
        &crate::FarmlandQuality::uniform(1000),
        &waters,
        None,
    )
    .unwrap();
    assert_eq!(forecast, Fraction::ratio(180_777, 25));
    waters.abundance_pm = 1500;
    let abundant = monthly_level_value(
        &rules,
        farm,
        &prices,
        sea,
        None,
        7,
        &crate::FarmlandQuality::uniform(1000),
        &waters,
        None,
    )
    .unwrap();
    assert_eq!(abundant, Fraction::ratio(392_499, 50));
}

#[test]
fn a_paused_sea_level_cannot_reopen_after_losing_access() {
    let (rules, mut place) = fixture(100, "oats");
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.prices_milli.fill(1000);
    place.pops[1].workers = 1;
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let sea = farm
        .methods
        .iter()
        .position(|m| m.id == "sea_fishing")
        .unwrap();
    let building = &mut place.buildings[0];
    building.level_records[0].method = u32::try_from(sea).unwrap();
    building.level_records[0].ground = None;
    building.level_records[0].paused = true;
    building.level_records[0].unpaid_work.clear();
    building.method_levels.fill(0);
    building.method_levels[sea] = 1;
    building
        .employment
        .iter_mut()
        .for_each(|entry| *entry = crate::Employment::default());
    for pop in &mut place.pops {
        pop.employment[0] = crate::Employment::default();
    }
    building.wage_offers.insert("peasant_labour".into(), 0);
    building.heir = Some(1);
    building.paused_owners = BTreeMap::from([(1, 1000)]);
    let no_sea = LandCounts::default();
    monthly_pause_seeded(
        &rules,
        &mut place,
        Date {
            year: 768,
            month: 7,
            day: 1,
            hour: 12,
        },
        &crate::FarmlandQuality::uniform(1000),
        0,
        None,
        Some(&no_sea),
    )
    .unwrap();
    assert!(place.buildings[0].level_records[0].paused);
    let sea_land = LandCounts {
        sea: 1,
        ..LandCounts::default()
    };
    monthly_pause_seeded(
        &rules,
        &mut place,
        Date {
            year: 768,
            month: 7,
            day: 1,
            hour: 12,
        },
        &crate::FarmlandQuality::uniform(1000),
        0,
        None,
        Some(&sea_land),
    )
    .unwrap();
    assert!(!place.buildings[0].level_records[0].paused);
}

#[test]
fn pause_and_reopening_keep_fixed_tick_carry_of_the_working_level() {
    let (mut rules, mut place) = fixture(100, "oats");
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.pops[0].workers = 2;
    place.pops[1].workers = 1;
    place.prices_milli.fill(1000);
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    let mut low = def.methods[0].clone();
    low.jobs[0].places = 1;
    low.annual_output = BTreeMap::from([("oats".into(), 12)]);
    let mut high = low.clone();
    high.annual_output.insert("oats".into(), 240_000_000);
    def.methods = vec![low, high];
    let def = def.clone();
    let building = &mut place.buildings[0];
    building.abandoned = false;
    building.heir = Some(1);
    let mut second = building.level_records[0].clone();
    second.number = 1;
    second.method = 1;
    building.level_records.push(second);
    building.method_levels = vec![1, 1];
    building.levels = 2;
    building.production_carries = vec![vec![0; rules.goods.len()]; 2];
    let oats = crate::tests::good_at(&rules, "oats");
    building.production_carries[1][oats] = 10_000;
    let job = def.methods[0].jobs[0].id.clone();
    building.wage_offers = BTreeMap::from([(job.clone(), 1_000_000)]);
    building.employment.fill(crate::Employment::default());
    building.employment[0].jobs.insert(job, 2);
    building.employment[0].workers = 2;
    place.pops[0].employment[0] = building.employment[0].clone();
    monthly_pause(
        &rules,
        &mut place,
        1,
        &crate::FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert!(place.buildings[0].level_records[0].paused);
    assert!(!place.buildings[0].level_records[1].paused);
    assert_eq!(place.buildings[0].production_carries[1][oats], 10_000);
    place.buildings[0]
        .wage_offers
        .values_mut()
        .for_each(|offer| *offer = 0);
    monthly_pause(
        &rules,
        &mut place,
        1,
        &crate::FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert!(!place.buildings[0].level_records[0].paused);
    assert_eq!(place.buildings[0].production_carries[1][oats], 10_000);
}

#[test]
fn monthly_pause_and_reopening_keep_farm_owner_until_new_hire() {
    let (rules, mut place) = fixture(100, "oats");
    place.prices_milli.fill(1000);
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.pops[0].workers = 10;
    place.pops[1].workers = 1;
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let job = def.methods[0].jobs[0].id.clone();
    let building = &mut place.buildings[0];
    building.abandoned = false;
    building.heir = Some(1);
    building.wage_offers = level_job_pools(def, &vec![1; def.methods.len()])
        .unwrap()
        .into_iter()
        .map(|pool| (pool.job.id, u64::MAX / 100))
        .collect();
    building.employment.fill(crate::Employment::default());
    building.employment[0].jobs.insert(job, 1);
    building.employment[0].workers = 1;
    *building.level_records[0]
        .unpaid_work
        .values_mut()
        .next()
        .unwrap() = Big::new(42);
    place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
    monthly_pause(
        &rules,
        &mut place,
        1,
        &crate::FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert!(place.buildings[0].level_records[0].paused);
    assert_eq!(
        place.buildings[0].paused_owners,
        BTreeMap::from([(1, 1000)])
    );
    assert_eq!(place.buildings[0].employment[0].workers, 0);
    assert!(
        place.buildings[0].level_records[0]
            .unpaid_work
            .values()
            .all(|v| *v == Big::default())
    );
    place.buildings[0]
        .wage_offers
        .values_mut()
        .for_each(|offer| *offer = 0);
    monthly_pause(
        &rules,
        &mut place,
        1,
        &crate::FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert!(!place.buildings[0].level_records[0].paused);
    assert_eq!(place.buildings[0].level_records[0].paydays, 13);
    assert_eq!(
        place.buildings[0].paused_owners,
        BTreeMap::from([(1, 1000)])
    );
}

#[test]
fn growing_field_restores_saved_maturity_only_for_a_pause_shorter_than_a_year() {
    for (saved, reopen_year, reopen_month, expected) in [
        (13, 768, 8, 13),
        (5, 768, 8, 5),
        (13, 769, 4, 13),
        (13, 769, 5, 0),
        (5, 769, 6, 0),
    ] {
        let (rules, mut place) = fixture(100, "oats");
        place.prices_milli.fill(1000);
        place.buildings.truncate(1);
        for pop in &mut place.pops {
            pop.employment.truncate(1);
        }
        place.pops[0].workers = 10;
        place.pops[1].workers = 1;
        let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
        let job = def.methods[0].jobs[0].id.clone();
        let building = &mut place.buildings[0];
        building.abandoned = false;
        building.heir = Some(1);
        building.level_records[0].paydays = saved;
        building.wage_offers = level_job_pools(def, &vec![1; def.methods.len()])
            .unwrap()
            .into_iter()
            .map(|p| (p.job.id, u64::MAX / 100))
            .collect();
        building.employment.fill(crate::Employment::default());
        building.employment[0].jobs.insert(job, 1);
        building.employment[0].workers = 1;
        place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
        let pause_date = Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 12,
        };
        monthly_pause_seeded(
            &rules,
            &mut place,
            pause_date,
            &crate::FarmlandQuality::uniform(1000),
            0,
            None,
            None,
        )
        .unwrap();
        let record = &place.buildings[0].level_records[0];
        assert!(record.paused);
        assert_eq!(record.paydays_at_pause, Some(saved));
        assert_eq!(record.paused_month, Some((768, 5)));
        assert!(record.unpaid_work.values().all(|v| *v == Big::default()));
        let mut state = crate::tests::shipped_production_fixture(&rules);
        state.places = vec![place];
        assert!(crate::validate_switch_years(&state, 768, 4).is_err());
        assert!(crate::validate_switch_years(&state, 768, 5).is_ok());
        let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
        let mut corrupt = state.places[0].buildings[0].clone();
        corrupt.level_records[0].paused_month = None;
        assert!(crate::check_level_records(&rules, def, &corrupt, "farm").is_err());
        let mut restored = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
        crate::rehydrate_market_prices(&rules, &mut restored).unwrap();
        let mut place = restored.places.into_iter().next().unwrap();
        assert_eq!(
            place.buildings[0].level_records[0].paused_month,
            Some((768, 5))
        );
        assert_eq!(
            place.buildings[0].level_records[0].paydays_at_pause,
            Some(saved)
        );
        place.buildings[0]
            .wage_offers
            .values_mut()
            .for_each(|offer| *offer = 0);
        let date = Date {
            year: reopen_year,
            month: reopen_month,
            day: 1,
            hour: 12,
        };
        monthly_pause_seeded(
            &rules,
            &mut place,
            date,
            &crate::FarmlandQuality::uniform(1000),
            0,
            None,
            None,
        )
        .unwrap();
        let record = &place.buildings[0].level_records[0];
        assert!(!record.paused);
        assert_eq!(record.paydays, expected);
        assert_eq!(record.paydays_at_pause, None);
        assert_eq!(record.paused_month, None);
    }
}

#[test]
fn marginal_crop_reopens_before_harvest_at_its_previous_maturity() {
    let (mut rules, mut place) = fixture(100, "oats");
    crate::tests::stock_fixture_upkeep(&rules, &mut place.buildings[0]);
    crate::fixtures::without_byproducts(&mut rules);
    rules
        .buildings
        .retain(|definition| definition.id != "other");
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.pops[0].workers = 1;
    place.pops[1].workers = 1;
    place.prices_milli.fill(1000);
    let def = rules.buildings.iter_mut().find(|d| d.id == "farm").unwrap();
    def.methods[0].jobs[0].places = 1;
    def.methods[0].annual_output = BTreeMap::from([("oats".into(), 1200)]);
    def.methods[0].made_by.clear();
    let job = def.methods[0].jobs[0].id.clone();
    rules
        .seasons
        .insert("grain".into(), vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0]);
    let building = &mut place.buildings[0];
    building.abandoned = false;
    building.heir = Some(1);
    building.wage_offers = BTreeMap::from([(job.clone(), 100_001)]);
    building.employment.fill(crate::Employment::default());
    building.employment[0].jobs.insert(job.clone(), 1);
    building.employment[0].workers = 1;
    *building.level_records[0]
        .unpaid_work
        .get_mut("oats")
        .unwrap() = Big::new(42);
    place.pops[0].employment[0] = building.employment[0].clone();
    let may = Date {
        year: 768,
        month: 5,
        day: 1,
        hour: 12,
    };
    monthly_pause_seeded(
        &rules,
        &mut place,
        may,
        &crate::FarmlandQuality::uniform(1000),
        0,
        None,
        None,
    )
    .unwrap();
    assert!(place.buildings[0].level_records[0].paused);
    assert_eq!(
        place.buildings[0].level_records[0].unpaid_work["oats"],
        Big::default()
    );
    place.buildings[0].wage_offers.insert(job.clone(), 0);
    let august = Date {
        year: 768,
        month: 8,
        day: 1,
        hour: 12,
    };
    monthly_pause_seeded(
        &rules,
        &mut place,
        august,
        &crate::FarmlandQuality::uniform(1000),
        0,
        None,
        None,
    )
    .unwrap();
    assert!(!place.buildings[0].level_records[0].paused);
    assert_eq!(place.buildings[0].level_records[0].paydays, 13);
    place.buildings[0].employment[0].jobs.insert(job, 1);
    place.buildings[0].employment[0].workers = 1;
    place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
    let mut state = crate::tests::shipped_production_fixture(&rules);
    state.places = vec![place];
    crate::tests::prepare_test_people(&mut state.places[0]);
    crate::rehydrate_market_prices(&rules, &mut state).unwrap();
    let mut reset = state.clone();
    reset.places[0].buildings[0].level_records[0].paydays = 0;
    let september = Date {
        year: 768,
        month: 9,
        day: 15,
        hour: 12,
    };
    let oats = crate::tests::good_at(&rules, "oats");
    let mature = crate::run_daily_economy(&rules, &mut state, september).unwrap();
    let immature = crate::run_daily_economy(&rules, &mut reset, september).unwrap();
    assert_eq!(mature.produced[oats], 40, "one day of the mature harvest");
    assert_eq!(immature.produced[oats], 0, "old reset loses the harvest");
}
