//! Tests for herd products.

use super::*;

#[test]
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
fn butcher_finishes_a_carcass_without_debiting_another_head() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    rules.seasons.insert(
        "butcher_fixture".into(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    let mut state = shipped_production_fixture(&rules);
    let farm_index = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    let farm = &mut rules.buildings[farm_index];
    let mut butcher = farm.methods[0].clone();
    butcher.id = "test_butchering".into();
    butcher.grows = false;
    butcher.resource = "none".into();
    butcher.annual_output.clear();
    butcher.score_share_pm.clear();
    butcher.jobs[0].places = 2;
    butcher.producer = Some("peasant_labour".into());
    butcher.recipes = vec![
        Recipe {
            input_units: 1,
            input_denominator: 1,
            extra_inputs: Vec::new(),
            physical_byproducts: Vec::new(),
            input: RecipeInput::Butcher("cattle".into()),
            work_milli: 2000,
            outputs_milli: BTreeMap::from([("beef".into(), 220_000)]),
            season: Some("butcher_fixture".into()),
        },
        Recipe {
            input_units: 1,
            input_denominator: 1,
            extra_inputs: Vec::new(),
            physical_byproducts: Vec::new(),
            input: RecipeInput::Butcher("pigs".into()),
            work_milli: 800,
            outputs_milli: BTreeMap::from([("pork".into(), 88_000)]),
            season: Some("butcher_fixture".into()),
        },
    ];
    let method_index = farm.methods.len();
    farm.methods.push(butcher);
    let farm = &rules.buildings[farm_index];
    let building = &mut state.places[0].buildings[0];
    building.level_records[0].method = u32::try_from(method_index).unwrap();
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[method_index] = 1;
    building.employment[0]
        .jobs
        .insert("peasant_labour".into(), 1);
    building.recipe_state.culture = Some("connachta".into());
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    let pigs = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "pigs")
        .unwrap();
    building.herds[cattle] = 10;
    building.herds[pigs] = 10;
    let pools = level_job_pools(farm, &building.method_levels).unwrap();
    let staffed = pool_staffing(&pools, &building.employment, &[0, 0, 0], 1).unwrap();
    let mut prices = vec![0; rules.goods.len()];
    let good = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
    prices[good("cattle")] = 100;
    prices[good("pigs")] = 300;
    prices[good("beef")] = 2;
    prices[good("pork")] = 1;
    assert_eq!(
        recipe::yearly_butcher_value(&rules, farm, building, 768, 1, &prices).unwrap(),
        ck_sim::exact_ratio::ExactRatio::from(3400)
    );
    assert_eq!(
        recipe::yearly_recipe_value(&rules, farm, building, 768, 1, &prices).unwrap(),
        ck_sim::exact_ratio::ExactRatio::from(3400)
    );
    let mut forecast_def = farm.clone();
    forecast_def.methods[method_index].jobs[0].places = 1;
    forecast_def.methods[method_index].recipes[0].outputs_milli =
        BTreeMap::from([("beef".into(), 150_000)]);
    let mut forecast_prices = prices.clone();
    forecast_prices[good("beef")] = 1;
    let mut forecast_rules = rules.clone();
    forecast_rules.buildings[farm_index] = forecast_def.clone();
    let mut forecast = building.clone();
    forecast.herds[cattle] = 1;
    forecast.herds[pigs] = 0;
    let partial =
        recipe::monthly_butcher_values(&rules, &forecast_def, &forecast, 1, 1, &forecast_prices)
            .unwrap();
    assert_eq!(partial[0], ck_sim::exact_ratio::ExactRatio::from(-25));
    assert_eq!(
        recipe::monthly_recipe_values(
            &forecast_rules,
            &forecast_def,
            &forecast,
            1,
            1,
            &forecast_prices
        )
        .unwrap(),
        partial
    );
    let mut second = forecast.level_records[0].clone();
    second.number = 1;
    forecast.level_records.push(second);
    forecast.method_levels[method_index] = 2;
    let shared =
        recipe::monthly_butcher_values(&rules, &forecast_def, &forecast, 1, 1, &forecast_prices)
            .unwrap();
    assert_eq!(
        shared,
        vec![
            ck_sim::exact_ratio::ExactRatio::from(25),
            ck_sim::exact_ratio::ExactRatio::from(25)
        ]
    );
    assert_eq!(
        recipe::monthly_recipe_values(
            &forecast_rules,
            &forecast_def,
            &forecast,
            1,
            1,
            &forecast_prices
        )
        .unwrap(),
        shared
    );
    let mut output = vec![0; rules.goods.len()];
    let mut slaughter = vec![0; rules.herd_species.len()];
    let settle = |building: &mut BuildingState,
                  month: u8,
                  output: &mut Vec<u64>,
                  slaughter: &mut Vec<u64>| {
        let staffed = staffed
            .iter()
            .map(|n| ck_sim::exact_ratio::ExactRatio::from(*n))
            .collect::<Vec<_>>();
        let mut opened = vec![0; rules.goods.len()];
        let mut heads = vec![ck_sim::exact_ratio::ExactRatio::ZERO; rules.herd_species.len()];
        recipe::settle_all_exact(
            &rules,
            farm,
            building,
            &pools,
            &staffed,
            1,
            1,
            1000,
            month,
            &prices,
            output,
            &mut opened,
            slaughter,
            &mut heads,
            &vec![Some(0); rules.herd_species.len()],
            None,
            None,
            None,
        )
        .unwrap();
    };
    settle(building, 2, &mut output, &mut slaughter);
    assert_eq!((building.herds[cattle], building.herds[pigs]), (10, 10));
    assert!(slaughter.iter().all(|count| *count == 0));
    settle(building, 1, &mut output, &mut slaughter);
    assert_eq!(
        (
            building.herds[cattle],
            building.herds[pigs],
            output[good("beef")]
        ),
        (9, 10, 110)
    );
    assert_eq!(
        building.recipe_state.work_in_hand["test_butchering"].work_milli,
        1000
    );
    settle(building, 1, &mut output, &mut slaughter);
    assert_eq!(
        (
            building.herds[cattle],
            building.herds[pigs],
            output[good("beef")]
        ),
        (9, 10, 220)
    );
    assert_eq!(slaughter[cattle], 1);
    assert!(building.recipe_state.work_in_hand.is_empty());
    building.recipe_state.work_in_hand.insert(
        "test_butchering".into(),
        WorkInHand {
            species: "cattle".into(),
            work_milli: 1000,
            outputs_milli: BTreeMap::from([("beef".into(), 110_000)]),
            ..WorkInHand::default()
        },
    );
    building.level_records[0].paused = true;
    settle(building, 1, &mut output, &mut slaughter);
    assert!(building.recipe_state.work_in_hand.is_empty());
    assert_eq!(building.recipe_state.spoiled_milli["beef"], 110_000);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The production settlement cases share one flock fixture."
)]
fn june_shearing_drains_the_flock_and_discards_unworked_fleece() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm_index = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    let farm = &mut rules.buildings[farm_index];
    let mut shearing = farm.methods[0].clone();
    shearing.id = "shearing".into();
    shearing.grows = false;
    shearing.annual_output.clear();
    shearing.score_share_pm.clear();
    shearing.jobs[0].places = 2;
    shearing.producer = Some("peasant_labour".into());
    shearing.recipes = vec![Recipe {
        input_units: 1,
        input_denominator: 1,
        extra_inputs: Vec::new(),
        physical_byproducts: Vec::new(),
        input: RecipeInput::Shear("sheep".into()),
        work_milli: 50,
        outputs_milli: BTreeMap::from([("wool".into(), 1500)]),
        season: None,
    }];
    let method_index = farm.methods.len();
    farm.methods.push(shearing);
    let farm = &rules.buildings[farm_index];
    let building = &mut state.places[0].buildings[0];
    building.level_records[0].method = u32::try_from(method_index).unwrap();
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[method_index] = 1;
    building.employment[0]
        .jobs
        .insert("peasant_labour".into(), 2);
    let sheep = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "sheep")
        .unwrap();
    let wool = rules.goods.iter().position(|g| g.id == "wool").unwrap();
    building.herds[sheep] = 105;
    building
        .recipe_state
        .fleece
        .insert("sheep".into(), 105 * 12_000);
    let pools = level_job_pools(farm, &building.method_levels).unwrap();
    let staffed = pool_staffing(&pools, &building.employment, &[0, 0, 0], 1).unwrap();
    let mut output = vec![0; rules.goods.len()];
    let prices = vec![1; rules.goods.len()];
    assert_eq!(
        recipe::monthly_shearing_values(&rules, farm, building, 6, 30, &prices).unwrap()[0],
        ck_sim::exact_ratio::ExactRatio::from_signed(315, 2)
    );
    assert_eq!(
        recipe::monthly_shearing_values(&rules, farm, building, 5, 31, &prices).unwrap()[0],
        ck_sim::exact_ratio::ExactRatio::ZERO
    );
    assert_eq!(
        recipe::yearly_shearing_value(&rules, farm, building, 768, 6, &prices).unwrap(),
        ck_sim::exact_ratio::ExactRatio::from_signed(315, 2)
    );
    assert_eq!(
        recipe::yearly_recipe_value(&rules, farm, building, 768, 6, &prices).unwrap(),
        ck_sim::exact_ratio::ExactRatio::from_signed(315, 2)
    );
    let settle =
        |building: &mut BuildingState, staffed: &[u64], days: u64, output: &mut Vec<u64>| {
            let staffed = staffed
                .iter()
                .map(|n| ck_sim::exact_ratio::ExactRatio::from(*n))
                .collect::<Vec<_>>();
            let mut opened = vec![0; rules.goods.len()];
            let mut slaughter = vec![0; rules.herd_species.len()];
            let mut head_months =
                vec![ck_sim::exact_ratio::ExactRatio::ZERO; rules.herd_species.len()];
            recipe::settle_all_exact(
                &rules,
                farm,
                building,
                &pools,
                &staffed,
                1,
                days,
                1000,
                6,
                &prices,
                output,
                &mut opened,
                &mut slaughter,
                &mut head_months,
                &vec![Some(0); rules.herd_species.len()],
                None,
                None,
                None,
            )
            .unwrap();
        };
    let mut limited = building.clone();
    let mut limited_output = vec![0; rules.goods.len()];
    settle(&mut limited, &vec![1; pools.len()], 1, &mut limited_output);
    assert_eq!(limited_output[wool], 30);
    settle(building, &staffed, 30, &mut output);
    assert_eq!(output[wool], 157);
    assert_eq!(building.recipe_state.output_milli["wool"], 500);
    assert!(!building.recipe_state.fleece.contains_key("sheep"));
    building
        .recipe_state
        .fleece
        .insert("sheep".into(), 105 * 12_000);
    let no_staff = vec![0; pools.len()];
    settle(building, &no_staff, 30, &mut output);
    assert_eq!(output[wool], 157);
    assert!(!building.recipe_state.fleece.contains_key("sheep"));
}

fn without_horses(mut rules: Rules) -> Rules {
    rules.herd_species.retain(|s| s.animal != "horses");
    // The covered wagon is built with a horse.
    rules.vehicles.retain(|vehicle| {
        vehicle
            .animals
            .iter()
            .all(|animal| animal.species != "horses")
    });
    for building in &mut rules.buildings {
        building.herds.remove("horses");
        building
            .methods
            .retain(|method| method.herding.as_deref() != Some("horses"));
    }
    for grazing in rules.grazing.values_mut() {
        grazing.remove("horses");
    }
    rules
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the fixture keeps its full state and assertions together"
)]
fn fourth_species_runs_its_lifecycle_and_ledger() {
    let mut rules = without_horses(shipped_rules());
    // The rations know only the shipped species.
    rules.animal_feed = stored_feed::AnimalFeed::default();
    let mut goat = rules
        .goods
        .iter()
        .find(|good| good.id == "cattle")
        .unwrap()
        .clone();
    goat.id = "goats".into();
    rules.goods.push(goat);
    rules.herd_species.push(HerdSpecies {
        head_per_herder: 40,
        carcass_units: 6,
        shearing_months: Vec::new(),
        animal: "goats".into(),
        manure_bundles_year: Some(1),
        births_pm_year: 1000,
        deaths_pm_year: 1200,
        emergency_order: 3,
        yields: vec![HerdYield {
            good: "hides".into(),
            units: 2,
        }],
        products: Vec::new(),
    });
    for terrain in &rules.terrain_order {
        rules
            .grazing
            .get_mut(terrain)
            .unwrap()
            .insert("goats".into(), 500);
    }
    rules.seasons.insert(
        "herd_births".into(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .herds
        .insert("goats".into(), HerdCapacity { maximum: 2 });
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = &mut state.places[0].buildings[0];
    farm.herds = vec![0, 0, 0, 10];
    farm.herd_birth_carries = vec![0; 4];
    farm.herd_death_carries = vec![0; 4];
    farm.herd_product_carries.clear();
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
    assert_eq!(ledger.herd_births, [0, 0, 0, 0]);
    assert_eq!(ledger.herd_deaths, [0, 0, 0, 1]);
    assert_eq!(ledger.herd_slaughter, [0, 0, 0, 0]);
    assert_eq!(ledger.herds_after, [0, 0, 0, 9]);
    assert_eq!(ledger.places[0].herd_slaughter[3], 0);
    assert_eq!(ledger.produced[good_at(&rules, "hides")], 0);
    assert_eq!(ledger.produced[good_at(&rules, "cow_milk")], 0);
    assert_eq!(
        state.places[0].buildings[0]
            .last_made
            .get(good_at(&rules, "hides"))
            .copied()
            .unwrap_or(0),
        0
    );
    assert_eq!(
        state.places[0].buildings[0]
            .last_made
            .get(good_at(&rules, "cow_milk"))
            .copied()
            .unwrap_or(0),
        0
    );
    let february = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 2,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(february.herd_deaths[3], 2);
    assert_eq!(state.places[0].buildings[0].herd_death_carries[3], 5800);
    let march = run_closing_payday(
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
    assert_eq!(march.herd_deaths[3], 1);
    assert_eq!(state.places[0].buildings[0].herd_death_carries[3], 9200);
}

#[test]
fn sheep_only_farm_makes_dairy_as_an_ordinary_crop() {
    let mut rules = shipped_rules();
    let farm_index = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    rules.buildings[farm_index]
        .herds
        .retain(|animal, _| animal == "sheep");
    rules.buildings[farm_index].methods.retain(|method| {
        method
            .herding
            .as_ref()
            .is_none_or(|species| species == "sheep")
    });
    for method in &mut rules.buildings[farm_index].methods {
        method.recipes.retain(|recipe| match &recipe.input {
            RecipeInput::Good(_) | RecipeInput::Class(_) => true,
            RecipeInput::Milk(species)
            | RecipeInput::Butcher(species)
            | RecipeInput::Shear(species) => species == "sheep",
        });
    }
    rules.buildings[farm_index].methods[0].annual_output =
        BTreeMap::from([("cow_milk".into(), 860)]);
    rules.buildings[farm_index].methods[0].made_by.clear();
    rules.buildings[farm_index].methods[0].score_share_pm =
        BTreeMap::from([("cow_milk".into(), 1000)]);
    let method = &rules.buildings[farm_index].methods[0];
    assert_eq!(
        starting_method_output(
            &rules,
            &rules.buildings[farm_index],
            method,
            "cow_milk",
            860,
            Some("pasture"),
            &FarmlandQuality::uniform(550)
        )
        .unwrap(),
        602
    );
    flatten_pasture(&mut rules);
    rules
        .suitability
        .get_mut(FLAT)
        .unwrap()
        .insert("cow_milk".to_owned(), 700);
    let mut state = shipped_production_fixture(&rules);
    stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
    let cow_milk = good_at(&rules, "cow_milk");
    let farm = &mut state.places[0].buildings[0];
    farm.herds = vec![0, 0, 1, 0];
    for record in &mut farm.level_records {
        for account in record.unpaid_work.values_mut() {
            *account = bigint::Big::new(12 * 144_000);
        }
    }
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let date = Date {
        year: 768,
        month: 1,
        day: 15,
        hour: 12,
    };
    let daily = run_daily_economy(&rules, &mut state, date).unwrap();
    let milk_ticks = u128::from(daily.produced[cow_milk]) * daily_production::TICKS_PER_UNIT
        + state.places[0].buildings[0].production_carries[0][cow_milk];
    assert!(milk_ticks > 0);
    assert_eq!(daily.produced[good_at(&rules, "wool")], 0);
    let cattle = HerdCapacity { maximum: 12 };
    rules.buildings[farm_index]
        .herds
        .insert("cattle".into(), cattle);
    let method = &rules.buildings[farm_index].methods[0];
    assert_eq!(
        starting_method_output(
            &rules,
            &rules.buildings[farm_index],
            method,
            "cow_milk",
            860,
            Some("pasture"),
            &FarmlandQuality::uniform(550)
        )
        .unwrap(),
        602
    );
    flatten_pasture(&mut rules);
    let mut with_cattle = shipped_production_fixture(&rules);
    stock_fixture_upkeep(&rules, &mut with_cattle.places[0].buildings[0]);
    with_cattle.places[0].buildings[0].herds = vec![1, 0, 1, 0];
    for record in &mut with_cattle.places[0].buildings[0].level_records {
        for account in record.unpaid_work.values_mut() {
            *account = bigint::Big::new(12 * 144_000);
        }
    }
    prepare_test_people(&mut with_cattle.places[0]);
    rehydrate_market_prices(&rules, &mut with_cattle).unwrap();
    let january = run_daily_economy(&rules, &mut with_cattle, date).unwrap();
    let cattle_ticks = u128::from(january.produced[cow_milk]) * daily_production::TICKS_PER_UNIT
        + with_cattle.places[0].buildings[0].production_carries[0][cow_milk];
    // `flatten_pasture` restores 1,000‰ suitability after the first run's 700‰.
    assert_eq!(cattle_ticks * 7, milk_ticks * 10);
}

#[test]
fn emergency_priority_skips_hide_only_species_before_pigs_and_cattle() {
    let mut rules = without_horses(shipped_rules());
    let mut goat = rules
        .goods
        .iter()
        .find(|g| g.id == "cattle")
        .unwrap()
        .clone();
    goat.id = "goats".into();
    rules.goods.push(goat);
    for species in &mut rules.herd_species {
        species.emergency_order += 1;
    }
    rules.herd_species.push(HerdSpecies {
        head_per_herder: 40,
        carcass_units: 6,
        shearing_months: Vec::new(),
        animal: "goats".into(),
        manure_bundles_year: None,
        births_pm_year: 0,
        deaths_pm_year: 0,
        emergency_order: 0,
        yields: vec![HerdYield {
            good: "hides".into(),
            units: 1,
        }],
        products: Vec::new(),
    });
    for terrain in &rules.terrain_order {
        rules
            .grazing
            .get_mut(terrain)
            .unwrap()
            .insert("goats".into(), 1000);
    }
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .herds
        .insert("goats".into(), HerdCapacity { maximum: 10 });
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings[0].herds = vec![1, 1, 0, 1];
    place.pops[0].consumption.necessities_pm = 200;
    place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
    let mut ledger = DailyConsumptionLedger {
        butchered: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; 4],
        ..DailyConsumptionLedger::default()
    };
    butcher_emergency(&rules, place, 0, 1, &mut ledger).unwrap();
    assert_eq!(place.buildings[0].herds, [1, 0, 0, 1]);
    assert_eq!(ledger.herd_slaughter, [0, 1, 0, 0]);
    // CK-518 r27 §4.6 yields 117 units of fresh pork per pig.
    assert_eq!(ledger.butchered[good_at(&rules, "pork")], 117);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness keeps milk and two closing clips in one state."
)]
fn milk_and_shearing_keep_separate_output_carries_across_years() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    for species in &mut rules.herd_species {
        species.births_pm_year = 0;
        species.deaths_pm_year = 0;
    }
    rules.seasons.insert(
        "cow_milk".into(),
        vec![0, 0, 0, 0, 0, 1000, 0, 0, 0, 0, 0, 0],
    );
    let milk_method = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|m| m.id == "milking")
        .unwrap();
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[milk_method]
        .recipes[0]
        .outputs_milli
        .insert("cow_milk".into(), 121_000);
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let index = |id: &str| {
        u32::try_from(
            def.methods
                .iter()
                .position(|method| method.id == id)
                .unwrap(),
        )
        .unwrap()
    };
    let records = vec![
        level(0, index("cattle_herding"), Some("pasture"), 13),
        level(1, index("sheep_herding"), Some("pasture"), 13),
        level(2, index("milking"), None, 13),
        level(3, index("shearing"), None, 13),
    ];
    let mut state = shipped_production_fixture(&rules);
    stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
    farm_with(&rules, &mut state, records);
    let farm = &mut state.places[0].buildings[0];
    farm.units = 4;
    farm.herds = vec![1, 0, 1, 0];
    farm.recipe_state.culture = Some("connachta".into());
    farm.recipe_state.fleece.insert("sheep".into(), 12_000);
    farm.employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        workers: 8,
        jobs: BTreeMap::from([("peasant_labour".into(), 8)]),
        labour: BTreeMap::new(),
    };
    let employment = farm.employment[0].clone();
    state.places[0].pops[0].employment[0] = employment;
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let milk = good_at(&rules, "cow_milk");
    let day = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 6,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    assert!(day.produced[milk] > 0);
    let milk_carry = state.places[0].buildings[0].production_carries[milk_method][milk];
    assert!(milk_carry > 0);
    let seed_shearing = |state: &mut EconomyState| {
        let month = &mut state.places[0].buildings[0].level_records[3].shear_month;
        month.add_day(1, 1000).unwrap();
        month.add_work(&switching::Fraction::integer(1)).unwrap();
    };
    seed_shearing(&mut state);
    let date = Date {
        year: 768,
        month: 7,
        day: 1,
        hour: 12,
    };
    let first = run_closing_payday(&rules, &mut state, date).unwrap();
    assert_eq!(first.produced[good_at(&rules, "wool")], 1);
    assert_eq!(
        state.places[0].buildings[0].recipe_state.output_milli["wool"],
        500
    );
    state.places[0].buildings[0]
        .recipe_state
        .fleece
        .insert("sheep".into(), 12_000);
    seed_shearing(&mut state);
    let second = run_closing_payday(&rules, &mut state, Date { year: 769, ..date }).unwrap();
    assert_eq!(second.produced[good_at(&rules, "wool")], 2);
    assert_eq!(
        state.places[0].buildings[0].production_carries[milk_method][milk],
        milk_carry
    );
}

#[test]
fn a_legacy_species_product_does_not_change_crop_or_sea_estimates() {
    let mut rules = without_horses(shipped_rules());
    let mut goat = rules
        .goods
        .iter()
        .find(|good| good.id == "cattle")
        .unwrap()
        .clone();
    goat.id = "goats".into();
    rules.goods.push(goat);
    rules.herd_species.push(HerdSpecies {
        head_per_herder: 40,
        carcass_units: 6,
        shearing_months: Vec::new(),
        animal: "goats".into(),
        manure_bundles_year: None,
        births_pm_year: 0,
        deaths_pm_year: 0,
        emergency_order: 3,
        yields: Vec::new(),
        products: vec![HerdProduct {
            good: "cow_milk".into(),
            amount_milli: Some(1000),
            season: None,
            month: Some(6),
        }],
    });
    let farm = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    farm.herds.clear();
    farm.herds
        .insert("goats".into(), HerdCapacity { maximum: 4 });
    let farm = &rules.buildings[0];
    let mut without_product = rules.clone();
    without_product
        .herd_species
        .last_mut()
        .unwrap()
        .products
        .clear();
    assert_eq!(
        starting_method_output(
            &rules,
            farm,
            &farm.methods[0],
            "cow_milk",
            860,
            Some("pasture"),
            &FarmlandQuality::uniform(550)
        )
        .unwrap(),
        starting_method_output(
            &without_product,
            &without_product.buildings[0],
            &without_product.buildings[0].methods[0],
            "cow_milk",
            860,
            Some("pasture"),
            &FarmlandQuality::uniform(550)
        )
        .unwrap()
    );
    let mut sea_method = farm.methods[0].clone();
    sea_method.resource = "sea".into();
    assert_eq!(
        starting_method_output(
            &rules,
            farm,
            &sea_method,
            "cow_milk",
            860,
            None,
            &FarmlandQuality::uniform(550)
        )
        .unwrap(),
        starting_method_output(
            &without_product,
            &without_product.buildings[0],
            &sea_method,
            "cow_milk",
            860,
            None,
            &FarmlandQuality::uniform(550)
        )
        .unwrap()
    );
}
