//! Whole days: herd work.

use super::*;

#[test]
fn fully_paused_demesne_has_no_automatic_milk_or_wages() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    rules.seasons.insert(
        "cow_milk".into(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    for species in &mut rules.herd_species {
        species.births_pm_year = 0;
        species.deaths_pm_year = 0;
    }
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
        pop.employment[0] = Employment::default();
    }
    place.pops[0].kind = "noble".into();
    let building = &mut place.buildings[0];
    building.kind = "demesne".into();
    building.levels = 4;
    building.units = 20;
    building.method_levels = vec![4];
    building.production_carries = vec![vec![0; rules.goods.len()]];
    building.herds = vec![40, 0, 0, 0];
    building.employment.fill(Employment::default());
    sync_levels(&rules, building);
    for record in &mut building.level_records {
        record.paused = true;
        for amount in record.unpaid_work.values_mut() {
            *amount = bigint::Big::default();
        }
    }
    let def = rules
        .buildings
        .iter()
        .find(|def| def.id == "demesne")
        .unwrap();
    (building.method_suitability, building.herd_grazing_sums) =
        derive_level_sums(&rules, def, &building.level_records).unwrap();
    let cow_milk = good_at(&rules, "cow_milk");
    let mut daily = state.clone();
    rehydrate_market_prices(&rules, &mut daily).unwrap();
    let day = run_daily_economy(
        &rules,
        &mut daily,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(
        day.produced[cow_milk], 0,
        "paused demesne makes no daily milk"
    );
    let mut with_arrears = state.clone();
    with_arrears.places[0].prices_milli[cow_milk] = 1000;
    let price = with_arrears.places[0].prices_milli[cow_milk];
    with_arrears.places[0].buildings[0].stock.fill(0);
    with_arrears.places[0].pops[1].stock.fill(0);
    with_arrears.places[0].buildings[0]
        .wage_arrears
        .insert(1, price * 100);
    let ledger = run_closing_payday(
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
    assert_eq!(ledger.produced[cow_milk], 0);
    let paid = run_closing_payday(
        &rules,
        &mut with_arrears,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(paid.produced[cow_milk], 0);
    assert_eq!(with_arrears.places[0].pops[1].stock[cow_milk], 0);
    assert_eq!(with_arrears.places[0].buildings[0].stock[cow_milk], 0);
    assert!(!with_arrears.places[0].buildings[0].wage_arrears.is_empty());
}

#[test]
fn fully_paused_farm_has_no_automatic_milk() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    rules.seasons.insert(
        "cow_milk".into(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    for species in &mut rules.herd_species {
        species.births_pm_year = 0;
        species.deaths_pm_year = 0;
    }
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
        pop.employment[0] = Employment::default();
    }
    let farm = &mut place.buildings[0];
    farm.employment.fill(Employment::default());
    farm.paused_owners = BTreeMap::from([(0, 1000)]);
    farm.herds = vec![12, 0, 0, 0];
    for record in &mut farm.level_records {
        record.paused = true;
        for account in record.unpaid_work.values_mut() {
            *account = bigint::Big::default();
        }
    }
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    (farm.method_suitability, farm.herd_grazing_sums) =
        derive_level_sums(&rules, def, &farm.level_records).unwrap();
    let mut daily = state.clone();
    rehydrate_market_prices(&rules, &mut daily).unwrap();
    let day = run_daily_economy(
        &rules,
        &mut daily,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(
        day.produced[good_at(&rules, "cow_milk")],
        0,
        "paused farm makes no daily milk"
    );
    let ledger = run_closing_payday(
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
    assert_eq!(ledger.produced[good_at(&rules, "cow_milk")], 0);
    assert_eq!(state.places[0].buildings[0].herds[0], 11);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The dairy fixture compares ordinary and estate-held production together."
)]
fn demesne_dairy_uses_milkers_and_manager_factor() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    rules.seasons.insert(
        "cow_milk".into(),
        vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000],
    );
    for species in &mut rules.herd_species {
        species.births_pm_year = 0;
        species.deaths_pm_year = 0;
    }
    let mut state = shipped_production_fixture(&rules);
    stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.pops[0].kind = "noble".into();
    let farm = &mut place.buildings[0];
    farm.kind = "demesne".into();
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "demesne")
        .unwrap();
    let cattle = def
        .methods
        .iter()
        .position(|item| item.herding.as_deref() == Some("cattle"))
        .unwrap();
    let milking = def
        .methods
        .iter()
        .position(|item| item.id == "milking")
        .unwrap();
    farm.levels = 7;
    farm.units = 23;
    farm.method_levels = vec![0; def.methods.len()];
    farm.method_levels[0] = 4;
    farm.method_levels[cattle] = 2;
    farm.method_levels[milking] = 1;
    farm.production_carries = vec![vec![0; rules.goods.len()]; def.methods.len()];
    farm.herds = vec![40, 0, 0, 0];
    farm.employment = vec![Employment::default(); place.pops.len()];
    farm.employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("steward".into(), 3)]),
        workers: 3,
        labour: BTreeMap::new(),
    };
    farm.employment[2] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("milkers".into(), 2), ("herder".into(), 2)]),
        workers: 4,
        labour: BTreeMap::new(),
    };
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.employment[0] = farm.employment[index].clone();
        pop.id = u64::try_from(index + 1).unwrap();
    }
    farm.heir = Some(0);
    sync_levels(&rules, farm);
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let mut locked_state = state.clone();
    locked_state
        .contracts
        .capture_estate(&locked_state.places[0], 0)
        .unwrap();
    // Keep upkeep available outside the captured estate while this checks held herd production.
    let wood = good_at(&rules, "hardwood");
    let hemp = good_at(&rules, "hemp");
    locked_state.places[0].buildings[0].stock[wood] += 20;
    locked_state.places[0].buildings[0].stock[hemp] += 50;
    locked_state.places[0].buildings[0].stock[good_at(&rules, "iron_tools")] += 20;
    let cattle_id = u32::try_from(
        rules
            .herd_species
            .iter()
            .position(|species| species.animal == "cattle")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        locked_state.contracts.estates[&1].buildings[&0][&contracts::Resource::Herd(cattle_id)],
        40
    );
    let mut mortality_state = locked_state.clone();
    let mut mortality_rules = rules.clone();
    mortality_rules.seasons.insert(
        "herd_births".into(),
        vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000],
    );
    mortality_rules.herd_species[cattle_id as usize].births_pm_year = 100;
    mortality_rules.herd_species[cattle_id as usize].deaths_pm_year = 300;
    mortality_state.places[0].buildings[0].herd_grazing_sums[cattle_id as usize] = 2000;
    let mut fully_managed = state.clone();
    let crew = &mut fully_managed.places[0].buildings[0].employment[0];
    crew.jobs.insert("steward".into(), 4);
    crew.workers = 4;
    prepare_test_people(&mut fully_managed.places[0]);
    let full = run_daily_economy(
        &rules,
        &mut fully_managed,
        Date {
            year: 768,
            month: 12,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 12,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    // Milk comes from the staffed daily method, including the partial manager factor.
    let milk = ledger.produced[good_at(&rules, "cow_milk")];
    assert_eq!(
        (milk, full.produced[good_at(&rules, "cow_milk")]),
        (87, 100)
    );
    let held_ledger = run_daily_economy(
        &rules,
        &mut locked_state,
        Date {
            year: 768,
            month: 12,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(held_ledger.produced[good_at(&rules, "cow_milk")], milk);
    assert_eq!(
        locked_state.places[0].buildings[0].herds[cattle_id as usize],
        40
    );
    let mortality = run_closing_payday(
        &mortality_rules,
        &mut mortality_state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(mortality.herd_deaths[cattle_id as usize], 1);
    assert!(mortality.herd_births[cattle_id as usize] > 0);
    assert_eq!(
        mortality_state.contracts.estates[&1].buildings[&0][&contracts::Resource::Herd(cattle_id)],
        39
    );
    assert!(mortality_state.places[0].buildings[0].herds[cattle_id as usize] > 39);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The seasonal witness compares crop, fish and herd fixtures together."
)]
fn shipped_seasons_drive_grain_apples_fish_and_herd_births() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut rules = Rules::load(assets.join("game/economy.toml")).unwrap();
    flatten_pasture(&mut rules);
    let mut spring = shipped_production_fixture(&rules);
    for building in &mut spring.places[0].buildings {
        stock_fixture_upkeep(&rules, building);
    }
    let ledger = run_closing_payday(
        &rules,
        &mut spring,
        Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(
        ledger.herd_births,
        [0, 0, 0, 0],
        "a crop level gives no herd room"
    );
    let fish = rules
        .goods
        .iter()
        .position(|good| good.id == "white_fish")
        .unwrap();
    prepare_test_people(&mut spring.places[0]);
    rehydrate_market_prices(&rules, &mut spring).unwrap();
    let spring_fish = run_daily_economy(
        &rules,
        &mut spring,
        Date {
            year: 768,
            month: 3,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    assert!(
        spring_fish.produced[fish] > 0
            || spring.places[0].buildings[1].production_carries[1][fish] > 0
    );

    flatten_pasture(&mut rules);
    let mut harvest = shipped_production_fixture(&rules);
    for building in &mut harvest.places[0].buildings {
        stock_fixture_upkeep(&rules, building);
    }
    harvest.places[0].buildings[1].method_levels = vec![1, 0];
    harvest.places[0].buildings[1].employment[1] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("prior".into(), 1)]),
        workers: 1,
        labour: BTreeMap::new(),
    };
    harvest.places[0].pops[1].employment[1] = harvest.places[0].buildings[1].employment[1].clone();
    harvest.places[0].buildings[1].employment[2].jobs = BTreeMap::from([("field_hands".into(), 5)]);
    harvest.places[0].pops[2].employment[1] = harvest.places[0].buildings[1].employment[2].clone();
    sync_levels(&rules, &mut harvest.places[0].buildings[1]);
    for building in &mut harvest.places[0].buildings {
        for record in &mut building.level_records {
            for account in record.unpaid_work.values_mut() {
                *account = bigint::Big::new(12 * 144_000);
            }
        }
    }
    prepare_test_people(&mut harvest.places[0]);
    rehydrate_market_prices(&rules, &mut harvest).unwrap();
    flatten_pasture(&mut rules);
    let mut fishing = shipped_production_fixture(&rules);
    for building in &mut fishing.places[0].buildings {
        stock_fixture_upkeep(&rules, building);
    }
    run_closing_payday(
        &rules,
        &mut fishing,
        Date {
            year: 768,
            month: 8,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    prepare_test_people(&mut fishing.places[0]);
    rehydrate_market_prices(&rules, &mut fishing).unwrap();
    assert_eq!(&rules.seasons["apples"][7..11], &[250, 250, 250, 250]);
    for month in 8..=11 {
        let ledger = run_daily_economy(
            &rules,
            &mut harvest,
            Date {
                year: 768,
                month,
                day: 15,
                hour: 12,
            },
        )
        .unwrap();
        let good_index = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
        let apples = good_index("apples");
        assert!(
            ledger.produced[apples] > 0
                || harvest.places[0].buildings[1].production_carries[0][apples] > 0
        );
        if month == 9 {
            for id in ["oats", "barley", "peas_beans"] {
                let good = good_index(id);
                assert!(
                    ledger.produced[good] > 0
                        || harvest.places[0]
                            .buildings
                            .iter()
                            .any(|b| b.production_carries.iter().any(|row| row[good] > 0)),
                    "{id}"
                );
            }
        }
        let rough = fishing.places[0].waters.rough_pm[usize::from(month - 1)];
        let fish_day = (2..=28)
            .find(|&day| {
                daily_production::catch_factor(
                    fishing.waters.seed,
                    &fishing.places[0].id,
                    1,
                    0,
                    Date {
                        year: 768,
                        month,
                        day,
                        hour: 12,
                    },
                    "white_fish",
                    800,
                    200,
                    rough,
                ) > 0
            })
            .unwrap();
        let fish_ledger = run_daily_economy(
            &rules,
            &mut fishing,
            Date {
                year: 768,
                month,
                day: fish_day,
                hour: 12,
            },
        )
        .unwrap();
        assert!(
            fish_ledger.produced[fish] > 0
                || fishing.places[0].buildings[1].production_carries[1][fish] > 0,
            "the seeded sea catch is made on an open day in month {month}"
        );
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "This literal vector pins each herd formula and the June-only wool output in one monthly fixture."
)]
fn roomless_herds_die_without_automatic_products_or_slaughter() {
    let mut rules = tiny_rules();
    for id in ["beef", "pork", "mutton", "cow_milk", "wool", "hides"] {
        rules.goods.push(Good {
            unmilled_kcal: 0,
            spoil_ppm: 0,
            category: "grain".to_owned(),
            learn_pm: 50,
            kcal: 0,
            protein_g: 0,
            vitamin_c_mg: 0,
            vitamin_a_ug: 0,
            iron_mg: 0,
            iodine_ug: 0,
            vitamin_d_ug: 0,
            calcium_mg: 0,

            id: id.to_owned(),
            tags: Vec::new(),
            supplies: BTreeMap::new(),
            unit: "unit".to_owned(),
            weight_g: 1,
            volume_ml: 1,
            stacked_outside: false,
            stack_spoil_ppm: None,
            clothing_person_days: 0,
            necessities_centi: 0,
            niceties_centi: 0,
            luxuries_centi: 0,
            base_price: 100,
            pop_limit_milli: 1_000_000,
            ..tiny_rules().goods.remove(0)
        });
    }
    rules.buildings[0].methods[0]
        .annual_output
        .insert("food".to_owned(), 0);
    rules.seasons.insert(
        "food".to_owned(),
        [1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].into(),
    );
    rules.seasons.insert(
        "herd_births".to_owned(),
        [1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].into(),
    );
    rules.seasons.insert(
        "cow_milk".to_owned(),
        [1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].into(),
    );
    rules.seasons.insert(
        "wool".to_owned(),
        [0, 0, 0, 0, 1000, 0, 0, 0, 0, 0, 0, 0].into(),
    );
    install_fixture_herds(&mut rules);
    rules.buildings[0].methods[0]
        .annual_output
        .insert("cow_milk".into(), 0);
    let (mut state, _) = starting_state(
        &rules,
        &tiny_start_data(),
        &[StartLocation {
            id: "fort".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts {
                land_cells: BTreeMap::from([("pasture".to_owned(), 2)]),
                fertility_pm: BTreeMap::from([("pasture".to_owned(), 2000)]),
                fertile_cells: 2,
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
        .iter_mut()
        .find(|building| building.kind == "farm")
        .unwrap();
    farm.herds = vec![20, 12, 1];
    farm.herd_birth_carries = vec![999_999_999_999; 3];
    farm.herd_death_carries = vec![11_999; 3];

    let january = run_closing_payday(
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
    assert_eq!(january.herd_births, [0, 0, 0]);
    assert_eq!(january.herd_deaths, [2, 2, 1]);
    assert_eq!(january.herd_slaughter, [0, 0, 0]);
    assert_eq!(january.herds_after, [18, 10, 0]);
    let output = &january.produced;
    assert_eq!(
        output[rules
            .goods
            .iter()
            .position(|good| good.id == "beef")
            .unwrap()],
        0
    );
    assert_eq!(
        output[rules
            .goods
            .iter()
            .position(|good| good.id == "pork")
            .unwrap()],
        0
    );
    assert_eq!(
        output[rules
            .goods
            .iter()
            .position(|good| good.id == "hides")
            .unwrap()],
        0
    );
    assert_eq!(
        output[rules
            .goods
            .iter()
            .position(|good| good.id == "cow_milk")
            .unwrap()],
        0
    );
    assert_eq!(
        output[rules
            .goods
            .iter()
            .position(|good| good.id == "wool")
            .unwrap()],
        0
    );

    let june = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 6,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(
        june.produced[rules
            .goods
            .iter()
            .position(|good| good.id == "wool")
            .unwrap()],
        0
    );
}
