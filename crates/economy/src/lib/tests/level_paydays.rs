//! Tests for level paydays.

use super::*;

#[test]
fn paused_level_is_excluded_from_payday_but_keeps_grazing() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let state = shipped_production_fixture(&rules);
    let mut building = state.places[0].buildings[1].clone();
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == building.kind)
        .unwrap();
    let mut first = building.level_records[0].clone();
    first.method = 0;
    first.paused = false;
    let mut second = first.clone();
    second.number = 1;
    let both = vec![first.clone(), second.clone()];
    let (full_suitability, full_grazing) = derive_level_sums(&rules, definition, &both).unwrap();
    second.paused = true;
    building.level_records = vec![first, second].into();
    building.levels = 2;
    building.method_levels = vec![0; definition.methods.len()];
    building.method_levels[0] = 2;
    let groups = payday_groups("fixture", &building, definition).unwrap();
    assert_eq!(groups[0].values().sum::<u64>(), 1);
    let (working_suitability, grazing) =
        derive_level_sums(&rules, definition, &building.level_records).unwrap();
    assert_eq!(grazing, full_grazing);
    assert_eq!(
        working_suitability[0]
            .iter()
            .map(|v| v * 2)
            .collect::<Vec<_>>(),
        full_suitability[0]
    );
}

#[test]
fn paused_growing_level_freezes_through_payday_then_reopens_at_first_payday() {
    let rules = level_rules();
    let mut state = shipped_production_fixture(&rules);
    let mut paused = level(1, 0, Some("pasture"), 4);
    paused.paused = true;
    paused.paydays_at_pause = Some(4);
    paused.paused_month = Some((767, 12));
    farm_with(
        &rules,
        &mut state,
        vec![level(0, 0, Some("pasture"), 13), paused],
    );
    state.places[0].prices_milli.fill(0);
    state.places[0].pops[0].workers = state.places[0].buildings[0].employment[0].workers;
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let january = Date {
        month: 1,
        day: 15,
        ..SEPTEMBER_DAY
    };
    let offers: Vec<_> = state.places[0]
        .buildings
        .iter()
        .map(|b| b.wage_offers.clone())
        .collect();
    run_daily_economy(&rules, &mut state, january).unwrap();
    let record = &state.places[0].buildings[0].level_records[1];
    assert!(record.paused);
    assert_eq!(record.paydays, 4);
    assert!(
        record
            .unpaid_work
            .values()
            .all(|account| *account == bigint::Big::default())
    );
    assert!(
        state.places[0].buildings[0].level_records[0]
            .unpaid_work
            .values()
            .any(|account| *account != bigint::Big::default())
    );
    state.places[0].prices_milli.fill(1000);
    for (building, offers) in state.places[0].buildings.iter_mut().zip(offers) {
        building.wage_offers = offers;
        let definition = rules
            .buildings
            .iter()
            .find(|def| def.id == building.kind)
            .unwrap();
        for job in definition.methods.iter().flat_map(|method| &method.jobs) {
            building.wage_offers.entry(job.id.clone()).or_insert(0);
        }
    }
    state.places[0].buildings[0]
        .wage_offers
        .values_mut()
        .for_each(|offer| *offer = 0);
    switching::monthly_pause_seeded(
        &rules,
        &mut state.places[0],
        january,
        &FarmlandQuality::uniform(1000),
        0,
        None,
        None,
    )
    .unwrap();
    assert!(!state.places[0].buildings[0].level_records[1].paused);
    assert_eq!(state.places[0].buildings[0].level_records[1].paydays, 4);
    run_closing_payday(
        &rules,
        &mut state,
        Date {
            month: 2,
            day: 1,
            ..january
        },
    )
    .unwrap();
    assert_eq!(state.places[0].buildings[0].level_records[1].paydays, 5);
}

#[test]
fn manager_coverage_uses_working_levels() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[1];
    let mut working = building.level_records[0].clone();
    working.method = 0;
    working.paused = false;
    let mut paused = working.clone();
    paused.number = 1;
    paused.paused = true;
    building.level_records = vec![working, paused].into();
    building.levels = 2;
    building.method_levels.fill(0);
    building.method_levels[0] = 2;
    building.employment[0].jobs.insert("steward".into(), 1);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "demesne")
        .unwrap();
    assert_eq!(
        manager_factor(definition, building, &[0, 0, 0], 1).unwrap(),
        1000
    );
    building.level_records[0].paused = true;
    assert_eq!(
        manager_factor(definition, building, &[0, 0, 0], 1).unwrap(),
        u64::from(definition.penalty_pm)
    );
}

const SEPTEMBER_DAY: Date = Date {
    year: 768,
    month: 9,
    day: 1,
    hour: 12,
};

/// Whole and fractional oats made on a first-of-month daily step at reference quality.
fn oats_numerator(rules: &Rules, records: Vec<LevelRecord>, date: Date) -> (u128, EconomyState) {
    let mut state = shipped_production_fixture(rules);
    farm_with(rules, &mut state, records);
    stock_fixture_upkeep(rules, &mut state.places[0].buildings[0]);
    let oats = good_at(rules, "oats");
    state.places[0].pops[0].workers = state.places[0].buildings[0].employment[0].workers;
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(rules, &mut state).unwrap();
    let ledger = run_daily_economy(rules, &mut state, date).unwrap();
    let numerator = u128::from(ledger.produced[oats]) * daily_production::TICKS_PER_UNIT
        + state.places[0].buildings[0].production_carries[0][oats];
    (numerator, state)
}

#[test]
fn a_building_derives_its_sums_from_levels_on_mixed_ground() {
    let rules = level_rules();
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let index =
        |id: &str| u32::try_from(farm.methods.iter().position(|m| m.id == id).unwrap()).unwrap();
    let (field, sea, wood, turf) = (
        index("mixed_farming"),
        index("sea_fishing"),
        index("woodcutting"),
        index("turf_cutting"),
    );
    // Crop, fuel and sea levels give no herd room; only each species' herding record adds grazing.
    let records = vec![
        level(0, field, Some("pasture"), 13),
        level(1, field, Some("forest"), 13),
        level(2, field, Some("bog"), 13),
        level(3, wood, Some("forest"), 13),
        level(4, turf, Some("bog"), 13),
        level(5, sea, None, 13),
        level(6, index("cattle_herding"), Some("pasture"), 13),
        level(7, index("pig_keeping"), Some("forest"), 13),
    ];
    let (suitability, grazing) = derive_level_sums(&rules, farm, &records).unwrap();
    let crops = |terrain: &str| u64::from(rules.suitability[terrain]["crops"]);
    let oats = good_at(&rules, "oats");
    // The field's oats are the crops of each level's own ground, added up.
    assert_eq!(
        suitability[field as usize][oats],
        1000 + crops("forest") + crops("bog")
    );
    assert_eq!(
        suitability[wood as usize][good_at(&rules, "hardwood")],
        u64::from(rules.suitability["forest"]["hardwood"])
    );
    assert_eq!(
        suitability[turf as usize][good_at(&rules, "peat")],
        u64::from(rules.suitability["bog"]["peat"])
    );
    assert_eq!(
        suitability[sea as usize][good_at(&rules, "white_fish")],
        1000
    );
    // Each herding record contributes only to its named species.
    let species = |animal: &str| {
        rules
            .herd_species
            .iter()
            .position(|s| s.animal == animal)
            .unwrap()
    };
    for (animal, expected) in [("cattle", 1000), ("pigs", 1000)] {
        assert_eq!(grazing[species(animal)], expected, "{animal}");
    }
    let without_sea = records
        .iter()
        .filter(|record| record.method != sea)
        .cloned()
        .collect::<Vec<_>>();
    let without_sea = derive_level_sums(&rules, farm, &without_sea).unwrap().1;
    assert_eq!(grazing, without_sea, "a sea level adds no grazing");
}

#[test]
fn a_started_building_keeps_a_record_for_each_level_in_order_and_all_are_mature() {
    let rules = shipped_rules();
    let land = LandCounts {
        land_cells: BTreeMap::from([
            ("pasture".to_owned(), 400),
            ("forest".to_owned(), 400),
            ("bog".to_owned(), 400),
        ]),
        fertility_pm: BTreeMap::from([
            ("pasture".to_owned(), 400_000),
            ("forest".to_owned(), 400_000),
            ("bog".to_owned(), 400_000),
        ]),
        fertile_cells: 1200,
        fertile_cells_by_terrain: BTreeMap::new(),
        sea: 400,
        ..Default::default()
    };
    let data = ScenarioEconomy {
        building_forms: BTreeMap::new(),
        stone_built: Vec::new(),
        horses_always: Vec::new(),
        defaults: BTreeMap::from([(
            "ringfort".to_owned(),
            BTreeMap::from([(
                "1".to_owned(),
                StartDefaults {
                    peasants: 100,
                    clergy: 0,
                    labourers: 0,
                    farm_levels: 12,
                    monastery_levels: 0,
                    storehouse_levels: 0,
                    wright_levels: 0,
                },
            )]),
        )]),
        places: BTreeMap::from([(
            "fort".to_owned(),
            StartOverride {
                culture: Some("ulaid".to_owned()),
                religion: Some("christianity".to_owned()),
                clergy_religion: Some("christianity".to_owned()),
                ..StartOverride::default()
            },
        )]),
        nobles: BTreeMap::new(),
        opening_contracts: Vec::new(),
    };
    let (state, _) = starting_state(
        &rules,
        &data,
        &[StartLocation {
            id: "fort".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land,
        }],
        9,
    )
    .unwrap();
    let farm = state.places[0]
        .buildings
        .iter()
        .find(|b| b.kind == "farm")
        .unwrap();
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    assert_eq!(farm.level_records.len(), farm.levels as usize);
    assert!(farm.levels > 0);
    for (number, record) in farm.level_records.iter().enumerate() {
        assert_eq!(record.number as usize, number);
        assert_eq!(record.paydays, MATURE_PAYDAYS);
        let method = &definition.methods[record.method as usize];
        let fits = match method.resource.as_str() {
            "usable_land" => record
                .ground
                .as_deref()
                .is_some_and(|g| rules.terrain_order.iter().any(|t| t == g)),
            "sea" | "none" => record.ground.is_none(),
            other => record.ground.as_deref() == Some(other),
        };
        assert!(fits, "{record:?}");
    }
    // The counts are the records' counts, and the sums are the records' own.
    let mut counts = vec![0; definition.methods.len()];
    for record in &farm.level_records {
        counts[record.method as usize] += 1;
    }
    assert_eq!(counts, farm.method_levels);
    let (suitability, grazing) =
        derive_level_sums(&rules, definition, &farm.level_records).unwrap();
    assert_eq!(suitability, farm.method_suitability);
    assert_eq!(grazing, farm.herd_grazing_sums);
    validate_level_records(&rules, &state).unwrap();
}

#[test]
fn a_level_with_two_paydays_makes_fourteen_twenty_fourths_of_two_mature_levels() {
    let rules = level_rules();
    let mature = |n, p| level(n, 0, Some("pasture"), p);
    let (both, _) = oats_numerator(&rules, vec![mature(0, 13), mature(1, 13)], SEPTEMBER_DAY);
    let (young, state) = oats_numerator(&rules, vec![mature(0, 13), mature(1, 2)], SEPTEMBER_DAY);
    assert!(both > 0);
    assert!(
        (young * 24).abs_diff(both * 14) <= 24,
        "to daily tick rounding"
    );
    let building = &state.places[0].buildings[0];
    assert_eq!(
        building
            .level_records
            .iter()
            .map(|r| r.paydays)
            .collect::<Vec<_>>(),
        [13, 3]
    );
}

#[test]
fn each_levels_suitability_is_weighted_by_its_own_share_not_averaged() {
    let rules = level_rules();
    let (base, _) = oats_numerator(
        &rules,
        vec![
            level(0, 0, Some("pasture"), 13),
            level(1, 0, Some("pasture"), 13),
        ],
        SEPTEMBER_DAY,
    );
    // Oats are 1,000 on pasture (the fixture's flat ground) and 200 on marsh: the weighted sums are literals.
    assert_eq!(rules.suitability["marsh"]["crops"], 200);
    let (good_then_poor, _) = oats_numerator(
        &rules,
        vec![
            level(0, 0, Some("pasture"), 13),
            level(1, 0, Some("marsh"), 2),
        ],
        SEPTEMBER_DAY,
    );
    let (poor_then_good, _) = oats_numerator(
        &rules,
        vec![
            level(0, 0, Some("marsh"), 13),
            level(1, 0, Some("pasture"), 2),
        ],
        SEPTEMBER_DAY,
    );
    // Two mature levels on pasture weigh 2 × 12 × 1,000 = 24,000.
    assert!((good_then_poor * 24_000).abs_diff(base * 12_400) <= 24_000);
    assert!((poor_then_good * 24_000).abs_diff(base * 4_400) <= 24_000);
    // The product of the two averages (600 per level, 7 twelfths per level, two levels) would be 8,400 for both.
    assert_ne!(good_then_poor, poor_then_good);
}

fn two_year_end_rules() -> Rules {
    let mut rules = level_rules();
    rules.seasons.insert(
        "grain".to_owned(),
        vec![500, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 500],
    );
    rules
}

#[test]
fn two_paydays_in_a_row_pay_by_the_count_and_the_stored_number_follows() {
    let rules = two_year_end_rules();
    let oats = good_at(&rules, "oats");
    let run = |paydays: u8| {
        let mut state = shipped_production_fixture(&rules);
        farm_with(
            &rules,
            &mut state,
            vec![level(0, 0, Some("pasture"), paydays)],
        );
        stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
        prepare_test_people(&mut state.places[0]);
        rehydrate_market_prices(&rules, &mut state).unwrap();
        let mut paid = Vec::new();
        for (year, month) in [(768, 12), (769, 1)] {
            let before = state.clone();
            let ledger = run_daily_economy(
                &rules,
                &mut state,
                Date {
                    year,
                    month,
                    day: 1,
                    hour: 12,
                },
            )
            .unwrap();
            let building = &state.places[0].buildings[0];
            let carry = |s: &EconomyState| s.places[0].buildings[0].production_carries[0][oats];
            let denominator = daily_production::TICKS_PER_UNIT;
            paid.push((
                u128::from(ledger.produced[oats]) * denominator + carry(&state) - carry(&before),
                building.level_records[0].paydays,
            ));
        }
        paid
    };
    // A whole payday of a mature level: twelve twelfths. Everything else is counted against it.
    let whole = run(12)[0].0;
    assert!(whole > 0);
    for (paydays, twelfths, after) in [
        (2, [2, 3], [3, 4]),
        (0, [0, 1], [1, 2]),
        (12, [12, 12], [13, 13]),
        (13, [12, 12], [13, 13]),
    ] {
        let paid = run(paydays);
        assert!(
            (paid[0].0 * 12).abs_diff(whole * twelfths[0]) <= 12,
            "paydays {paydays}, December"
        );
        assert!(
            (paid[1].0 * 12).abs_diff(whole * twelfths[1]) <= 12,
            "paydays {paydays}, January"
        );
        assert_eq!([paid[0].1, paid[1].1], after, "paydays {paydays}");
    }
}

#[test]
fn herd_products_do_not_depend_on_paydays() {
    let rules = two_year_end_rules();
    let run = |paydays: u8| {
        let mut state = shipped_production_fixture(&rules);
        farm_with(
            &rules,
            &mut state,
            vec![level(0, 0, Some("pasture"), paydays)],
        );
        let ledger = run_closing_payday(&rules, &mut state, SEPTEMBER_DAY).unwrap();
        let farm = state.places[0].buildings[0].clone();
        (
            ledger.herd_births,
            ledger.herd_deaths,
            ledger.herd_slaughter,
            farm.herds,
            farm.herd_product_carries,
        )
    };
    assert_eq!(run(0), run(13));
    assert_eq!(run(2), run(13));
}

#[test]
fn a_building_without_levels_has_no_carries_and_the_step_passes_it() {
    let rules = level_rules();
    let mut state = shipped_production_fixture(&rules);
    farm_with(&rules, &mut state, Vec::new());
    let farm = &mut state.places[0].buildings[0];
    farm.production_carries.clear();
    farm.method_suitability.clear();
    farm.herds.clear();
    farm.herd_birth_carries.clear();
    farm.herd_death_carries.clear();
    farm.herd_grazing_sums.clear();
    validate_level_records(&rules, &state).unwrap();
    run_closing_payday(&rules, &mut state, SEPTEMBER_DAY).unwrap();
    assert!(state.places[0].buildings[0].production_carries.is_empty());
    // A fixed-tick carry survives when all places leave the method (CK-519 §5.1).
    let farm = &mut state.places[0].buildings[0];
    farm.production_carries = vec![vec![0; rules.goods.len()]; 4];
    farm.production_carries[0][good_at(&rules, "oats")] = 1;
    validate_level_records(&rules, &state).unwrap();
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(
        loaded.places[0].buildings[0].production_carries[0][good_at(&rules, "oats")],
        1
    );
}
