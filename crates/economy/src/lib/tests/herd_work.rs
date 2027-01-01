//! Tests for herd work.

use super::*;

#[test]
fn herder_soft_cap_can_be_below_the_land_limit() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[0];
    building.kind = "demesne".into();
    building.levels = 4;
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "demesne")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|item| item.herding.as_deref() == Some("cattle"))
        .unwrap();
    building.method_levels = vec![0; definition.methods.len()];
    building.method_levels[method] = 4;
    building.level_records = (0..4)
        .map(|number| {
            level(
                number,
                u32::try_from(method).unwrap(),
                Some("pasture"),
                MATURE_PAYDAYS,
            )
        })
        .collect();
    building.employment[0].jobs.insert("herder".into(), 1);
    assert_eq!(herd_maximums(&rules, building).unwrap()[0], Some(40));
}

#[test]
fn butchering_forecast_includes_the_coming_months_births() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    rules.seasons.insert("herd_births".into(), vec![1000; 12]);
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].births_pm_year = 1000;
    let mut state = shipped_production_fixture(&rules);
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let herding = farm
        .methods
        .iter()
        .position(|m| m.herding.as_deref() == Some("cattle"))
        .unwrap();
    let butcher = farm
        .methods
        .iter()
        .position(|m| m.id == "butchering")
        .unwrap();
    let building = &mut state.places[0].buildings[0];
    building.level_records = vec![
        level(
            0,
            u32::try_from(herding).unwrap(),
            Some("pasture"),
            MATURE_PAYDAYS,
        ),
        level(1, u32::try_from(butcher).unwrap(), None, MATURE_PAYDAYS),
    ]
    .into();
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[herding] = 1;
    building.method_levels[butcher] = 1;
    building.employment[0].jobs.insert("herder".into(), 1);
    let (suitability, grazing) = derive_level_sums(&rules, farm, &building.level_records).unwrap();
    building.method_suitability = suitability;
    building.herd_grazing_sums = grazing;
    building.herds.fill(0);
    let pools = level_job_pools(farm, &building.method_levels).unwrap();
    let staffed = pools
        .iter()
        .map(|p| ck_sim::exact_ratio::ExactRatio::from(p.places))
        .collect::<Vec<_>>();
    let limit = herding_soft_maximums_exact(&rules, farm, building, &pools, &staffed).unwrap()
        [cattle]
        .unwrap();
    assert!(limit > 0);
    building.herds[cattle] = herd_standard_level(&rules, limit);
    building.recipe_state.culture = Some("connachta".into());
    let mut prices = vec![0; rules.goods.len()];
    prices[good_at(&rules, "beef")] = 100;
    let without = {
        let mut no_births = rules.clone();
        no_births.herd_species[cattle].births_pm_year = 0;
        recipe::monthly_recipe_values(&no_births, farm, building, 1, 31, &prices).unwrap()
    };
    let with = recipe::monthly_recipe_values(&rules, farm, building, 1, 31, &prices).unwrap();
    assert_eq!(without[1], ck_sim::exact_ratio::ExactRatio::ZERO);
    assert!(with[1] > without[1]);
    let growing = recipe::yearly_recipe_value(&rules, farm, building, 768, 1, &prices).unwrap();
    let mut no_growth = rules.clone();
    no_growth.herd_species[cattle].births_pm_year = 0;
    no_growth.herd_species[cattle].deaths_pm_year = 0;
    let stable = recipe::yearly_recipe_value(&no_growth, farm, building, 768, 1, &prices).unwrap();
    assert!(growing > stable);
}

#[test]
fn butchering_ranks_species_by_value_and_shares_work() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = def
        .methods
        .iter()
        .position(|item| item.id == "butchering")
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    let pigs = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "pigs")
        .unwrap();
    let pork = good_at(&rules, "pork");
    let building = &mut state.places[0].buildings[0];
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    building.herds.fill(0);
    building.herds[cattle] = 2;
    building.herds[pigs] = 2;
    building.recipe_state.culture = Some("connachta".into());
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    let staff = vec![ck_sim::exact_ratio::ExactRatio::ONE];
    let mut prices = vec![0; rules.goods.len()];
    prices[pork] = 100_000;
    let mut output = vec![0; rules.goods.len()];
    let mut opened = output.clone();
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut head_months = vec![ck_sim::exact_ratio::ExactRatio::ZERO; rules.herd_species.len()];
    let soft = vec![Some(0); rules.herd_species.len()];
    recipe::settle_all_exact(
        &rules,
        def,
        building,
        &pools,
        &staff,
        1,
        1,
        1000,
        1,
        &prices,
        &mut output,
        &mut opened,
        &mut slaughter,
        &mut head_months,
        &soft,
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(slaughter[cattle], 0);
    assert_eq!(slaughter[pigs], 2);
    // CK-518 r27 §4.6 raises the fresh-pork yield to conserve kcal.
    assert_eq!(output[pork], 146);
    assert_eq!(building.herds[cattle], 2);
}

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
fn an_unstaffed_butcher_does_not_stop_a_hungry_owner_slaughtering() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
        pop.stock.fill(0);
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    }
    place.pops[0].kind = "noble".into();
    place.pops[0].consumption.necessities_pm = 200;
    let farm = &mut place.buildings[0];
    farm.kind = "demesne".into();
    farm.levels = 1;
    farm.method_levels = vec![1];
    farm.production_carries = vec![vec![0; rules.goods.len()]];
    farm.herds = vec![0, 2, 0, 0];
    farm.employment = vec![Employment::default(); place.pops.len()];
    farm.employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("steward".into(), 1)]),
        workers: 1,
        labour: BTreeMap::new(),
    };
    place.pops[0].employment[0] = farm.employment[0].clone();
    sync_levels(&rules, farm);
    let month = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(month.herd_births[1], 0);
    assert_eq!(month.herd_slaughter[1], 0);
    assert_eq!(state.places[0].buildings[0].herds[1], 2);
    let mut daily = DailyConsumptionLedger {
        butchered: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; rules.herd_species.len()],
        ..DailyConsumptionLedger::default()
    };
    butcher_emergency(&rules, &mut state.places[0], 0, u128::MAX, &mut daily).unwrap();
    assert_eq!(daily.herd_slaughter[1], 2);
    // CK-518 r27 §4.6 yields 117 units of fresh pork per pig.
    assert_eq!(daily.butchered[good_at(&rules, "pork")], 234);
    assert_eq!(state.places[0].buildings[0].herds[1], 0);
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
            hunger_centi: 0,
            necessities_centi: 0,
            niceties_centi: 0,
            luxuries_centi: 0,
            base_price: 100,
            pop_limit_milli: 1_000_000,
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
