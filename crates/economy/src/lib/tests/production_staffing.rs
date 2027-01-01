//! Tests for production staffing.

use super::*;

#[test]
fn payday_combines_daily_current_made_with_july_shearing_and_rolls_abandoned_buildings() {
    let (rules, mut state) = two_method_staffing_fixture(1200);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let oats = good_at(&rules, "oats");
    let wool = good_at(&rules, "wool");
    let sheep = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "sheep")
        .unwrap();
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == state.places[0].buildings[0].kind)
        .unwrap();
    let shearing = definition
        .methods
        .iter()
        .position(|method| method.id == "shearing")
        .unwrap();
    let farm = &mut state.places[0].buildings[0];
    farm.method_levels[shearing] = 1;
    farm.levels = farm.method_levels.iter().sum();
    sync_levels(&rules, farm);
    farm.herds = vec![0; rules.herd_species.len()];
    farm.herds[sheep] = 10;
    farm.recipe_state.fleece.insert("sheep".to_owned(), 120_000);
    let shear_method = u32::try_from(shearing).unwrap();
    let shear_record = farm
        .level_records
        .iter_mut()
        .find(|record| record.method == shear_method)
        .unwrap();
    shear_record
        .shear_month
        .add_work(&fractions::Fraction::ratio(1, 4))
        .unwrap();
    farm.current_made = vec![0; rules.goods.len()];
    farm.current_made[oats] = 42;
    // Building 1 produced earlier in the month, then became abandoned before payday.
    state.places[0].buildings[1].current_made = vec![0; rules.goods.len()];
    state.places[0].buildings[1].current_made[oats] = 9;
    state.places[0].buildings[1].abandoned = true;
    let july_payday = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 7,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert!(
        july_payday.produced[wool] > 0,
        "July payday actually produced sheared wool"
    );
    assert_eq!(
        state.places[0].buildings[0].last_made[oats], 42,
        "daily oats survive July payday alongside shearing"
    );
    assert_eq!(
        state.places[0].buildings[0].last_made[wool], july_payday.produced[wool],
        "July shearing output adds onto last_made"
    );
    assert!(state.places[0].buildings[0].current_made.is_empty());
    assert_eq!(
        state.places[0].buildings[1].last_made[oats], 9,
        "abandoned building still rolls prior mid-month output"
    );
    assert!(state.places[0].buildings[1].current_made.is_empty());
    // Clean fixture passes validation before corrupting `current_made`; mismatched length fails with the specific error.
    let mut shipped = shipped_rules();
    flatten_pasture(&mut shipped);
    let mut clean = shipped_production_fixture(&shipped);
    validate_level_records(&shipped, &clean)
        .expect("clean state must pass level validation before corruption");
    clean.places[0].buildings[0].current_made = vec![1];
    let err = validate_level_records(&shipped, &clean).unwrap_err();
    assert!(
        err.contains("current month output does not match goods"),
        "unexpected error: {err}"
    );
}

#[test]
fn ordinary_output_estimates_use_crop_suitability_without_herd_credit() {
    let mut rules = tiny_rules();
    install_fixture_herds(&mut rules);
    let method = &rules.buildings[0].methods[0];
    assert_eq!(
        starting_method_output(
            &rules,
            &rules.buildings[0],
            method,
            "beef",
            1100,
            Some("pasture"),
            &FarmlandQuality::uniform(550)
        ),
        Ok(1100)
    );
    assert_eq!(
        starting_method_output(
            &rules,
            &rules.buildings[0],
            method,
            "food",
            300,
            Some("pasture"),
            &FarmlandQuality::uniform(550)
        ),
        Ok(300)
    );
    assert_eq!(
        starting_method_output(
            &rules,
            &rules.buildings[0],
            method,
            "food",
            300,
            Some("pasture"),
            &FarmlandQuality::uniform(275)
        ),
        Ok(150)
    );
    assert!(
        starting_method_output(
            &rules,
            &rules.buildings[0],
            method,
            "food",
            300,
            Some("pasture"),
            &FarmlandQuality::uniform(275)
        )
        .unwrap()
            < starting_method_output(
                &rules,
                &rules.buildings[0],
                method,
                "food",
                300,
                Some("pasture"),
                &FarmlandQuality::uniform(550)
            )
            .unwrap()
    );
}

#[test]
fn weighted_wages_use_staffed_job_days() {
    let (mut rules, mut state) = daily_accounting_fixture();
    rules.goods[0].pop_limit_milli = 2_000_000;
    let definition = &mut rules.buildings[0];
    definition.methods[0].jobs = vec![
        ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "steward".into(),
            places: 1,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1500,
            manager: true,
        },
        ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "field_hands".into(),
            places: 1,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1000,
            manager: false,
        },
    ];
    let definition = definition.clone();
    let place = &mut state.places[0];
    place.pops[0].stock.fill(0);
    place.pops[1].stock.fill(0);
    let building = &mut place.buildings[1];

    building.fee_pending = vec![0; rules.goods.len()];
    building.employment[0].jobs.insert("steward".into(), 1);
    building.employment[1].jobs.insert("field_hands".into(), 1);
    building.wage_offers = BTreeMap::from([("steward".into(), 900), ("field_hands".into(), 600)]);
    let mut output = vec![0; rules.goods.len()];
    output[0] = 1300;
    let overflow = pay_committed_wages(
        &rules,
        &vec![1; rules.goods.len()],
        &mut place.pops,
        building,
        &definition,
        1,
        &output,
        &[0, 10],
        30,
        &[0, 0],
    )
    .unwrap();
    assert!(overflow.is_empty());
    assert_eq!((place.pops[0].stock[0], place.pops[1].stock[0]), (900, 400));
}

#[test]
fn split_methods_retain_their_pooled_work_risks() {
    use ck_sim::exact_ratio::ExactRatio;
    use population::Sex;
    let rules = shipped_rules();
    let nunnery = rules.buildings.iter().find(|b| b.id == "nunnery").unwrap();
    let mut levels = vec![0; nunnery.methods.len()];
    for id in ["nunnery_farming", "beekeeping"] {
        levels[nunnery.methods.iter().position(|m| m.id == id).unwrap()] = 1;
    }
    for sex in [Sex::Man, Sex::Woman] {
        assert_eq!(
            rules
                .causes
                .work_rate(nunnery, &levels, "nuns", sex)
                .unwrap(),
            (
                ExactRatio::from_signed(700, 3),
                ExactRatio::from_signed(1400, 3)
            )
        );
    }
    let monastery = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    let mut river = vec![0; monastery.methods.len()];
    river[monastery
        .methods
        .iter()
        .position(|m| m.id == "river_fishing")
        .unwrap()] = 1;
    for (sex, death, injury) in [(Sex::Man, 5000, 10000), (Sex::Woman, 500, 1000)] {
        assert_eq!(
            rules
                .causes
                .work_rate(monastery, &river, "fishers", sex)
                .unwrap(),
            (ExactRatio::from(death), ExactRatio::from(injury))
        );
    }
}

#[test]
fn mixed_monastery_outputs_use_each_pooled_job_share() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let monastery = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "monastery")
        .unwrap();
    let mut levels = vec![0; monastery.methods.len()];
    levels[0] = 1;
    levels[1] = 1;
    let pools = level_job_pools(monastery, &levels).unwrap();
    let employment = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([
            ("prior".into(), 1),
            ("field_hands".into(), 5),
            ("fishers".into(), 3),
        ]),
        workers: 9,
        labour: BTreeMap::new(),
    };
    let staffed = pool_staffing(&pools, std::slice::from_ref(&employment), &[0], 1).unwrap();
    let mut state = shipped_production_fixture(&rules);
    state.places[0].buildings[1].employment[0] = employment.clone();
    state.places[0].pops[0].employment[1] = employment;
    let restored = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(
        pool_staffing(
            &pools,
            &restored.places[0].buildings[1].employment[..1],
            &[0],
            1
        )
        .unwrap(),
        staffed
    );
    assert_eq!(
        good_staffing(&monastery.methods[0], "oats", &pools, &staffed, 1, 1000).unwrap(),
        (5, 5)
    );
    assert_eq!(
        good_staffing(
            &monastery.methods[1],
            "white_fish",
            &pools,
            &staffed,
            1,
            1000
        )
        .unwrap(),
        (3, 6)
    );
}
