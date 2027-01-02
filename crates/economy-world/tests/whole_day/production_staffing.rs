//! Whole days: production staffing.

use super::*;
use ck_economy_opening::internal::{FreeGround, StartDemand, place_camp};
use ck_economy_production::internal::opening::camp_building;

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
