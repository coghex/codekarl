//! Tests for production staffing.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "This integration case checks seasonal carry, storehouse fee timing, day gating and rollback together."
)]
fn daily_production_keeps_fractional_seasonal_output_and_defers_storehouse_fee() {
    let mut rules = tiny_rules();
    rules.goods[0].pop_limit_milli = 1_000_000_000;
    rules.goods[0].tags.push("tools".into());
    rules.seasons.insert(
        "food".to_owned(),
        vec![500, 500, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    rules.seasons.insert(
        "herd_births".to_owned(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    install_fixture_herds(&mut rules);
    let (mut state, _) = starting_state(
        &rules,
        &tiny_start_data(),
        &[StartLocation {
            id: "fort".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts {
                land_cells: BTreeMap::from([("pasture".to_owned(), 4)]),
                fertility_pm: BTreeMap::from([("pasture".to_owned(), 4000)]),
                fertile_cells: 4,
                fertile_cells_by_terrain: BTreeMap::new(),
                sea: 0,
                ..Default::default()
            },
        }],
        10,
    )
    .unwrap();
    let farm = state.places[0]
        .buildings
        .iter()
        .position(|building| building.kind == "farm")
        .unwrap();
    let storehouse = state.places[0]
        .buildings
        .iter()
        .position(|building| building.kind == "storehouse")
        .unwrap();
    state.places[0].buildings[farm]
        .recipe_state
        .pantry_milli
        .insert(rules.goods[0].id.clone(), 1000);
    let accounts = state.places[0].buildings[storehouse]
        .storehouse_accounts
        .as_mut()
        .unwrap();
    accounts.pops[0][0] = 1_000;
    accounts.communal[0] = 1_000;
    state.places[0].buildings[storehouse].stock[0] = 2_000;
    state.places[0].buildings[farm].stock[0] = 2;
    assert_eq!(state.places[0].buildings[farm].stock[0], 2);
    run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(state.places[0].buildings[farm].stock[0], 2);
    assert_eq!(state.places[0].buildings[storehouse].stock[0], 2_000);
    assert_eq!(
        state.places[0].buildings[storehouse]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0][0],
        1_000
    );
    assert_eq!(
        state.places[0].buildings[storehouse]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .communal[0],
        1_000
    );
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let date = Date {
        year: 768,
        month: 1,
        day: 15,
        hour: 12,
    };
    let first = run_daily_economy(&rules, &mut state, date).unwrap();
    let ticks = daily_production::TICKS_PER_UNIT;
    let first_ticks = u128::from(first.produced[0]) * ticks
        + state.places[0].buildings[farm].production_carries[0][0];
    assert!(first_ticks > 0);
    let second = run_daily_economy(&rules, &mut state, Date { day: 16, ..date }).unwrap();
    let two_days = u128::from(first.produced[0] + second.produced[0]) * ticks
        + state.places[0].buildings[farm].production_carries[0][0];
    assert_eq!(two_days, first_ticks * 2);
    state.places[0].buildings[storehouse].wage_history.pop();
    let before_refusal = state.clone();
    assert!(
        run_closing_payday(
            &rules,
            &mut state,
            Date {
                year: 768,
                month: 1,
                day: 1,
                hour: 12
            },
        )
        .is_err()
    );
    assert_eq!(
        state, before_refusal,
        "a later checked refusal rolls the closing payday back"
    );
}

#[test]
fn different_jobs_staff_their_own_methods() {
    let (rules, mut state) = two_method_staffing_fixture(1200);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let oats = good_at(&rules, "oats");
    let fish = good_at(&rules, "white_fish");
    let date = Date {
        year: 768,
        month: 1,
        day: 2,
        hour: 12,
    };
    let ledger = run_daily_economy(&rules, &mut state, date).unwrap();
    let day2_oats = ledger.produced[oats];
    assert!(day2_oats > 0, "field hands make oats daily");
    assert_eq!(ledger.produced[fish], 0, "the fishermen are unstaffed");
    assert!(state.places[0].buildings[0].current_made.is_empty());
    assert_eq!(state.places[0].buildings[1].current_made[oats], day2_oats);
    let saved = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(
        saved.places[0].buildings[1].last_made,
        state.places[0].buildings[1].last_made
    );
    assert_eq!(
        saved.places[0].buildings[1].current_made,
        state.places[0].buildings[1].current_made
    );

    state.places[0].buildings[1].levels = 1;
    state.places[0].buildings[1].method_levels = vec![1, 0];
    sync_levels(&rules, &mut state.places[0].buildings[1]);
    let ledger = run_daily_economy(&rules, &mut state, Date { day: 3, ..date }).unwrap();
    let day3_oats = ledger.produced[oats];
    assert!(day3_oats > 0);
    assert_eq!(ledger.produced[fish], 0);
    assert_eq!(
        state.places[0].buildings[1].current_made[oats],
        day2_oats + day3_oats
    );
    state.places[0].buildings[1].last_made = vec![1; rules.goods.len()];
    state.places[0].buildings[1].levels = 0;
    state.places[0].buildings[1].method_levels = vec![0, 0];
    sync_levels(&rules, &mut state.places[0].buildings[1]);
    run_closing_payday(
        &rules,
        &mut state,
        Date {
            month: 2,
            day: 1,
            ..date
        },
    )
    .unwrap();
    assert_eq!(
        state.places[0].buildings[1].last_made[oats],
        day2_oats + day3_oats,
        "daily output rolls into last_made at payday"
    );
    assert!(state.places[0].buildings[1].current_made.is_empty());
    // A month with no production leaves both empty.
    run_closing_payday(
        &rules,
        &mut state,
        Date {
            month: 3,
            day: 1,
            ..date
        },
    )
    .unwrap();
    assert!(state.places[0].buildings[1].last_made.is_empty());
    assert!(state.places[0].buildings[1].current_made.is_empty());
}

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
    shear_record.shear_month.add_day(10, 8000).unwrap();
    shear_record
        .shear_month
        .add_work(&switching::Fraction::ratio(1, 4))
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
fn forestry_cannot_use_todays_hardwood_as_tools() {
    // The woodcutting of the lumber camp (CK-498): one level, ten fellers, standing where the fixture's farm did.
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut land = LandCounts {
        land_cells: BTreeMap::from([("forest".to_owned(), 4)]),
        ..LandCounts::default()
    };
    let assignment = place_camp(
        &rules,
        "fixture",
        0,
        &CampStart {
            levels: 1,
            owner_type: "peasant".to_owned(),
        },
        &mut land,
        &mut 0,
        &mut StartDemand::fixture(&rules, 0, 100_000_000),
        &FarmlandQuality::uniform(1000),
        None,
        &mut FreeGround::default(),
        (768, 1),
    )
    .unwrap();
    let mut state = shipped_production_fixture(&rules);
    let mut camp =
        camp_building(&rules, state.places[0].pops.len(), assignment, "peasant").unwrap();
    let fellers = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("fellers".to_owned(), 10)]),
        workers: 10,
        labour: BTreeMap::new(),
    };
    camp.employment[0] = fellers.clone();
    state.places[0].pops[0].employment[0] = fellers;
    let wood = good_at(&rules, "hardwood");
    camp.stock[wood] = 0;
    state.places[0].buildings[0] = camp;
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(
        ledger.produced[wood], 48,
        "missing tools halve output under CK-499"
    );
    assert_eq!(ledger.recipe_inputs_opened[wood], 0);
}

#[test]
fn a_field_without_tools_produces_at_the_upkeep_floor() {
    let (rules, mut empty) = two_method_staffing_fixture(1200);
    let iron = good_at(&rules, "iron_tools");
    let oats = good_at(&rules, "oats");
    empty.places[0].buildings[1].stock[iron] = 0;
    prepare_test_people(&mut empty.places[0]);
    rehydrate_market_prices(&rules, &mut empty).unwrap();
    let mut supplied = empty.clone();
    supplied.places[0].buildings[1].stock[iron] = 1000;
    let date = Date {
        year: 768,
        month: 1,
        day: 15,
        hour: 12,
    };
    let short = run_daily_economy(&rules, &mut empty, date).unwrap();
    let full = run_daily_economy(&rules, &mut supplied, date).unwrap();
    let ticks = daily_production::TICKS_PER_UNIT;
    let short_ticks = u128::from(short.produced[oats]) * ticks
        + empty.places[0].buildings[1].production_carries[0][oats];
    let full_ticks = u128::from(full.produced[oats]) * ticks
        + supplied.places[0].buildings[1].production_carries[0][oats];
    assert!(full_ticks > 0);
    assert!((2 * short_ticks).abs_diff(full_ticks) <= 5);
}

#[test]
fn uneven_method_levels_use_their_pooled_job_carries() {
    let (mut rules, mut state) = two_method_staffing_fixture(1000);
    // This fixture tests pooled employment carries with a fixed strength factor.
    rules.body.strength_drift_milli_year = 0;
    state.places[0].buildings[1].levels = 3;
    state.places[0].buildings[1].method_levels = vec![2, 1];
    sync_levels(&rules, &mut state.places[0].buildings[1]);
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    state.places[0].buildings[1].method_suitability[0][oats] = 2000;
    set_monastery_staffing(&mut state, 1, 4, 1, 3);
    let fish = rules
        .goods
        .iter()
        .position(|good| good.id == "white_fish")
        .unwrap();
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let mut oats_output = 0_u64;
    let ticks = daily_production::TICKS_PER_UNIT;
    let daily_oats = 60 * ticks / 31;
    for day in 15..=17 {
        let ledger = run_daily_economy(
            &rules,
            &mut state,
            Date {
                year: 768,
                month: 1,
                day,
                hour: 12,
            },
        )
        .unwrap();
        oats_output += ledger.produced[oats];
        assert_eq!(ledger.produced[fish], 0);
        assert_eq!(
            u128::from(oats_output) * ticks
                + state.places[0].buildings[1].production_carries[0][oats],
            daily_oats * u128::from(day - 14)
        );
        assert_eq!(state.places[0].buildings[1].production_carries[1][fish], 0);
    }
}

#[test]
fn full_building_staffing_preserves_each_method_output() {
    let (rules, mut state) = two_method_staffing_fixture(1000);
    state.places[0].buildings[1].levels = 3;
    state.places[0].buildings[1].method_levels = vec![2, 1];
    sync_levels(&rules, &mut state.places[0].buildings[1]);
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    state.places[0].buildings[1].method_suitability[0][oats] = 2000;
    set_monastery_staffing(&mut state, 3, 15, 2, 15);
    let fish = rules
        .goods
        .iter()
        .position(|good| good.id == "white_fish")
        .unwrap();
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();

    assert_eq!(ledger.produced[oats], 6);
    assert_eq!(ledger.produced[fish], 3);
}

#[test]
fn managers_cannot_replace_workers_in_other_jobs() {
    let (rules, mut state) = two_method_staffing_fixture(1200);
    set_monastery_staffing(&mut state, 1, 10, 0, 0);
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    let fish = rules
        .goods
        .iter()
        .position(|good| good.id == "white_fish")
        .unwrap();
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();

    assert_eq!(ledger.produced[oats], 0);
    assert_eq!(ledger.produced[fish], 0);
}

#[test]
fn daily_farm_output_scales_by_fertility_without_changing_the_reference_carry() {
    let run_day = |quality_pm: Option<u16>| {
        let mut rules = tiny_rules();
        let mut tools = rules.goods[0].clone();
        tools.id = "fixture_tools".into();
        tools.kcal = 0;
        tools.tags = vec!["tools".into()];
        tools.supplies = BTreeMap::from([("tools".into(), 1000)]);
        rules.goods.push(tools);
        // Make the annual result large enough to exercise exact doubling in whole units.
        rules.buildings[0].methods[0]
            .annual_output
            .insert("food".into(), 1000);
        rules.seasons.insert(
            "food".to_owned(),
            vec![83, 83, 83, 83, 83, 83, 83, 83, 83, 83, 83, 87],
        );
        rules.seasons.insert(
            "herd_births".to_owned(),
            vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        );
        let (mut state, _) = starting_state(
            &rules,
            &tiny_start_data(),
            &[StartLocation {
                id: "farm".to_owned(),
                kind: "ringfort".to_owned(),
                size: 1,
                latitude_e4: 530_000,
                land: LandCounts {
                    land_cells: BTreeMap::from([("pasture".to_owned(), 2)]),
                    fertility_pm: BTreeMap::from([("pasture".to_owned(), 2_000)]),
                    fertile_cells: 2,
                    fertile_cells_by_terrain: BTreeMap::new(),
                    sea: 0,
                    ..Default::default()
                },
            }],
            10,
        )
        .unwrap();
        state.places[0].buildings[0].stock[1] = 20;
        let qualities = quality_pm
            .map(|quality| BTreeMap::from([("farm".to_owned(), FarmlandQuality::uniform(quality))]))
            .unwrap_or_default();
        let ledger = run_daily_economy_with_quality(
            &rules,
            &mut state,
            Date {
                year: 768,
                month: 1,
                day: 15,
                hour: 12,
            },
            &qualities,
        )
        .unwrap();
        u128::from(ledger.produced[0]) * daily_production::TICKS_PER_UNIT
            + state.places[0].buildings[0].production_carries[0][0]
    };
    let reference = run_day(None);
    assert!(reference > 0);
    assert_eq!(run_day(Some(550)), reference);
    assert!((run_day(Some(1100))).abs_diff(reference * 2) <= 1);
    assert_eq!(run_day(Some(0)), 0);
}

#[test]
fn zero_fertility_suppresses_farm_output_but_keeps_fishing_unchanged() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut rules = Rules::load(assets.join("game/economy.toml")).unwrap();
    flatten_pasture(&mut rules);
    let mut reference = shipped_production_fixture(&rules);
    reference.places[0].buildings[1].method_levels = vec![1, 1];
    reference.places[0].buildings[1].employment[2] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("field_hands".into(), 5), ("fishers".into(), 5)]),
        workers: 10,
        labour: BTreeMap::new(),
    };
    reference.places[0].pops[2].employment[1] =
        reference.places[0].buildings[1].employment[2].clone();
    reference.places[0].buildings[1].employment[1] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("prior".into(), 1)]),
        workers: 1,
        labour: BTreeMap::new(),
    };
    reference.places[0].pops[1].employment[1] =
        reference.places[0].buildings[1].employment[1].clone();
    sync_levels(&rules, &mut reference.places[0].buildings[1]);
    reference.places[0].pops[2].workers = 10;
    for record in &mut reference.places[0].buildings[1].level_records {
        for account in record.unpaid_work.values_mut() {
            *account = bigint::Big::new(12 * 144_000);
        }
    }
    prepare_test_people(&mut reference.places[0]);
    rehydrate_market_prices(&rules, &mut reference).unwrap();
    let mut barren = reference.clone();
    let date = Date {
        year: 768,
        month: 9,
        day: 15,
        hour: 12,
    };
    let baseline = run_daily_economy(&rules, &mut reference, date).unwrap();
    let barren_ledger = run_daily_economy_with_quality(
        &rules,
        &mut barren,
        date,
        &BTreeMap::from([("fixture".to_owned(), FarmlandQuality::uniform(0))]),
    )
    .unwrap();
    let good_index = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
    let apples = good_index("apples");
    assert_eq!(barren_ledger.produced[apples], 0);
    assert_eq!(
        barren.places[0].buildings[1].production_carries[0][apples],
        0
    );
    assert!(
        baseline.produced[apples] > 0
            || reference.places[0].buildings[1].production_carries[0][apples] > 0
    );
    assert_eq!(
        barren_ledger.produced[good_index("white_fish")],
        baseline.produced[good_index("white_fish")]
    );
    let fish = good_index("white_fish");
    let fish_carry = reference.places[0].buildings[1].production_carries[1][fish];
    assert_eq!(
        barren.places[0].buildings[1].production_carries[1][fish],
        fish_carry
    );
    assert!(baseline.produced[fish] > 0 || fish_carry > 0);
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
#[expect(
    clippy::too_many_lines,
    reason = "The split's staffing and its opening are witnessed on one nunnery."
)]
fn nunnery_split_keeps_linen_on_nuns_and_offers_no_water_method() {
    let rules = shipped_rules();
    let nunnery = rules.buildings.iter().find(|b| b.id == "nunnery").unwrap();
    let farm = nunnery
        .methods
        .iter()
        .find(|m| m.id == "nunnery_farming")
        .unwrap();
    for good in ["honey", "beeswax", "ale", "mead", "vegetables", "herbs"] {
        assert!(!farm.annual_output.contains_key(good), "{good}");
    }
    assert_eq!(farm.annual_output["linen"], 300);
    assert_eq!(farm.made_by["linen"], "nuns");
    assert_eq!(
        (
            farm.annual_output["oats"],
            farm.annual_output["barley"],
            farm.annual_output["peas_beans"],
            farm.annual_output["apples"]
        ),
        (777, 129, 15, 78)
    );
    for id in ["monastic_garden", "beekeeping", "brewing", "mead_making"] {
        let method = nunnery.methods.iter().find(|m| m.id == id).unwrap();
        let job = method.jobs.iter().find(|j| j.id == "nuns").unwrap();
        assert_eq!(job.places, 1);
        let max = job.sex_max.as_ref().unwrap();
        assert_eq!((max.women, max.men), (1000, 0), "{id}");
    }
    let mut counts = vec![0; nunnery.methods.len()];
    counts[0] = 1;
    let pools = level_job_pools(nunnery, &counts).unwrap();
    for (nuns, expected) in [(0, (0, 2)), (2, (2, 2))] {
        let entry = Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("field_hands".into(), 5), ("nuns".into(), nuns)]),
            workers: 5 + nuns,
            labour: BTreeMap::new(),
        };
        let staffed = pool_staffing(&pools, &[entry], &[0], 1).unwrap();
        assert_eq!(
            good_staffing(farm, "linen", &pools, &staffed, 1, 1000).unwrap(),
            expected
        );
    }
    let land = LandCounts {
        sea: 5,
        lake: 5,
        shore: 5,
        cliff: 5,
        river: true,
        marine_island: true,
        land_cells: BTreeMap::from([("pasture".into(), 20)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 20_000)]),
        ..LandCounts::default()
    };
    let choices = level_candidates(
        &rules,
        nunnery,
        &land,
        5,
        &FarmlandQuality::uniform(550),
        &vec![0; nunnery.methods.len()],
        None,
        5,
        &[],
        None,
        (768, 10),
        None,
    )
    .unwrap();
    assert!(
        choices
            .iter()
            .all(|c| water::spread(&nunnery.methods[c.index].id).is_none())
    );
    let mut opening_land = land.clone();
    let mut budget = land_claims::LandBudget::new(&opening_land);
    let mut demand = StartDemand::fixture(&rules, 1_000_000, 0);
    let site = Site {
        rules: &rules,
        building: nunnery,
        quality_pm: &FarmlandQuality::uniform(550),
        culture: None,
        calendar: (768, 10),
    };
    let mut ground = Ground {
        land: &mut opening_land,
        sea: 5,
        budget: Some(&mut budget),
        free: None,
    };
    let mut placing = Placing::new(&site, 3, &mut ground, None).unwrap();
    placing
        .fill(&site, 3, &mut ground, &mut demand, None)
        .unwrap();
    let assignment = placing.finish(&site).unwrap();
    assert!(!assignment.level_records.is_empty());
    assert!(
        assignment
            .level_records
            .iter()
            .all(|record| water::spread(&nunnery.methods[record.method as usize].id).is_none())
    );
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
