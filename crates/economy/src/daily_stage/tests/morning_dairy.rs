//! Morning milk, butter, and containers in the daily ledger.

use super::*;

use ck_sim::Canonical;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
#[expect(
    clippy::similar_names,
    reason = "The stage and resulting state are distinct fixture values."
)]
fn ck519_same_day_milk_supplies_butter_without_double_counting_food() {
    let mut rules = crate::fixtures::shipped();
    rules.seasons.insert("cow_milk".into(), vec![1000; 12]);
    // This CK-519 witness isolates same-day processing and food credit.
    // CK-518's one-day input cap is exercised by its separate fresh-milk witness.
    let milk = crate::fixtures::good(&rules, "cow_milk");
    rules.goods[milk].spoil_ppm = 0;
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let milking = definition
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    let butter_method = definition
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let milk = crate::fixtures::good(&rules, "cow_milk");
    let butter = crate::fixtures::good(&rules, "butter");
    let salt = crate::fixtures::good(&rules, "sea_salt");
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].culture = "connachta".into();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
    crate::swap_tests::own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    building.method_levels[milking] = 1;
    building.method_levels[butter_method] = 1;
    crate::tests::sync_levels(&rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[cattle] = 100;
    building.stock[salt] = 1;
    let pools = crate::level_job_pools(definition, &building.method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| {
            (
                (u32::try_from(farm).unwrap(), 0, pool.job.id.clone()),
                pool.places * 1_000_000,
            )
        })
        .collect();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let book = crate::contracts::ContractBook::default();
    let mut morning = plan_place_morning(&rules, &place, &book, &prices, 4, &today).unwrap();
    assert_eq!(morning[farm].recipes.reservation.stock[milk], 0);
    let reserved_stock = morning
        .iter()
        .map(|building| building.recipes.reservation.stock.clone())
        .collect::<Vec<_>>();
    let reserved_pantry = morning
        .iter()
        .map(|building| building.recipes.reservation.pantry_milli.clone())
        .collect::<Vec<_>>();
    let waters = crate::PlaceWaters::default();
    let stage = RawPlaceDay {
        rules: &rules,
        contracts: &book,
        waters: &waters,
        seed: 42,
        date: ck_sim::Date {
            year: 768,
            month: 4,
            day: 1,
            hour: 0,
        },
        quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &prices,
        today: &today,
        crews: &daily_production::PresentCrews::new(),
        reserved_stock: &reserved_stock,
        reserved_pantry_milli: &reserved_pantry,
    };
    let before = place.pops[0].consumption.food_history.expected_kcal();
    let noon_locks = stage.noon_locks(&place).unwrap();
    let raw = stage.settle(&mut place).unwrap();
    assert_eq!(
        place.buildings[farm].recipe_state.culture.as_deref(),
        Some("connachta")
    );
    let rates = crate::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let herd = morning[farm]
        .process_morning_herd_with_exact_tools(
            &rules,
            &mut place,
            farm,
            &prices,
            4,
            &raw.level_factors_pm[farm],
            &vec![crate::fractions::Fraction::integer(1); raw.level_factors_pm[farm].len()],
            &rates,
        )
        .unwrap()
        .unwrap();
    assert_eq!(herd.produced[milk], 80);
    assert_eq!(place.buildings[farm].current_made[milk], 80);
    assert!(
        crate::daily_ledger::production_segment(crate::daily_ledger::Phase::Raw, &raw.ledger)
            .is_some()
    );
    let mut state = crate::EconomyState {
        places: vec![place],
        ..Default::default()
    };
    let place = &mut state.places[0];
    let mut store =
        crate::food_lots::FoodStore::plain(&rules, place, &noon_locks, &prices).unwrap();
    crate::trade::stock::take_waiting_with_locks(&rules, place, &prices, &noon_locks, &mut store)
        .unwrap();
    let now = ck_sim::GameTime::from_date(ck_sim::Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 12,
    })
    .unwrap()
    .hours();
    crate::swap::run_noon_exchange_with_locks(
        &rules,
        &mut state,
        std::slice::from_ref(&prices),
        &BTreeMap::new(),
        now,
        Some(&[noon_locks]),
    )
    .unwrap();
    let mut place = state.places.remove(0);
    let processed = morning[farm]
        .process_reserved(
            &rules,
            &mut place,
            farm,
            &prices,
            4,
            &raw.level_factors_pm[farm],
            &rates,
        )
        .unwrap();
    assert_eq!(processed.produced[butter], 10);
    assert_eq!(place.buildings[farm].current_made[butter], 10);
    assert_eq!(place.buildings[farm].current_made[milk], 80);
    assert!(
        crate::daily_ledger::production_segment(crate::daily_ledger::Phase::Processing, &processed)
            .is_some()
    );
    assert_eq!(processed.recipe_inputs_opened[milk], 32);
    let rate = rates[butter].as_ref().unwrap();
    let gain = rate
        .numerator
        .mul(&crate::bigint::Big::new(10))
        .divmod(&rate.denominator)
        .0
        .to_u128()
        .unwrap();
    assert_eq!(
        place.pops[0].consumption.food_history.expected_kcal() - before,
        u128::from(rules.goods[milk].kcal) * 80 + gain
    );
    // A second day of milk and butter adds to `current_made`, survives a save, and moves into `last_made` at payday.
    rules.seasons.insert(
        "cow_milk".into(),
        crate::fixtures::shipped().seasons["cow_milk"].clone(),
    );
    let mut state = crate::EconomyState {
        places: vec![place],
        ..Default::default()
    };
    let species_len = rules.herd_species.len();
    let dairy_farm = &mut state.places[0].buildings[farm];
    dairy_farm.herd_birth_carries.resize(species_len, 0);
    dairy_farm.herd_death_carries.resize(species_len, 0);
    dairy_farm.herd_grazing_sums.resize(species_len, 0);
    state.places[0]
        .counters
        .current
        .used_by_pops
        .resize(rules.goods.len(), 0);
    state.places[0]
        .counters
        .current
        .lost
        .resize(rules.goods.len(), 0);
    let day2 = crate::run_daily_economy(
        &rules,
        &mut state,
        ck_sim::Date {
            year: 768,
            month: 4,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let expected_milk = 80 + day2.produced[milk];
    let expected_butter = 10 + day2.produced[butter];
    assert!(day2.produced[milk] > 0, "day 2 produces more milk");
    assert!(day2.produced[butter] > 0, "day 2 produces more butter");
    assert_eq!(
        state.places[0].buildings[farm].current_made[milk],
        expected_milk
    );
    assert_eq!(
        state.places[0].buildings[farm].current_made[butter],
        expected_butter
    );
    let mut loaded = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    crate::rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(
        loaded.places[0].buildings[farm].current_made[milk],
        expected_milk
    );
    assert_eq!(
        loaded.places[0].buildings[farm].current_made[butter],
        expected_butter
    );
    crate::run_closing_payday(
        &rules,
        &mut loaded,
        ck_sim::Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(
        loaded.places[0].buildings[farm].last_made[milk],
        expected_milk
    );
    assert_eq!(
        loaded.places[0].buildings[farm].last_made[butter],
        expected_butter
    );
    assert!(loaded.places[0].buildings[farm].current_made.is_empty());
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
fn ck519_raw_stage_milks_daily_using_the_fixed_tools_factor() {
    let mut rules = crate::fixtures::shipped();
    rules.seasons.insert("cow_milk".into(), vec![1000; 12]);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let milk = crate::fixtures::good(&rules, "cow_milk");
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].culture = "connachta".into();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    crate::tests::sync_levels(&rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[cattle] = 100;
    building.recipe_state.culture = Some("connachta".into());
    let pools = crate::level_job_pools(definition, &building.method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| {
            (
                (u32::try_from(farm).unwrap(), 0, pool.job.id.clone()),
                pool.places * 1_000_000,
            )
        })
        .collect();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let zero = vec![0; rules.goods.len()];
    let locks = vec![daily_production::HoldSplit::default(); rules.goods.len()];
    let waters = crate::PlaceWaters::default();
    let stage = RawBuildingDay {
        rules: &rules,
        definition,
        waters: &waters,
        seed: 42,
        place: "test",
        building_index: farm,
        date: ck_sim::Date {
            year: 768,
            month: 4,
            day: 1,
            hour: 0,
        },
        quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &prices,
        today: &today,
        scales: &[],
        reserved_stock: &zero,
        reserved_pantry_milli: &zero,
        locks: &locks,
    };
    let mut morning = plan_place_morning(
        &rules,
        &place,
        &crate::contracts::ContractBook::default(),
        &prices,
        4,
        &today,
    )
    .unwrap();
    assert_eq!(
        morning[farm]
            .herd_preview
            .as_ref()
            .unwrap()
            .recipe_state
            .culture
            .as_deref(),
        Some("connachta")
    );
    assert!(!morning[farm].milk_nominal[method].is_empty());
    let result = stage.settle(&mut place.buildings[farm]).unwrap();
    assert_eq!(result.level_factors_pm, vec![800]);
    let rates = crate::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let herd = morning[farm]
        .process_morning_herd_with_exact_tools(
            &rules,
            &mut place,
            farm,
            &prices,
            4,
            &result.level_factors_pm,
            &vec![crate::fractions::Fraction::integer(1); result.level_factors_pm.len()],
            &rates,
        )
        .unwrap()
        .unwrap();
    assert_eq!(herd.produced[milk], 80);
    assert_eq!(place.buildings[farm].herds[cattle], 100);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
fn ck519_morning_milk_pays_containers_before_routing() {
    let mut rules = crate::fixtures::shipped();
    rules.seasons.insert("cow_milk".into(), vec![1000; 12]);
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    let processor = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    rules.buildings[kind].methods[processor].recipes = vec![crate::Recipe {
        input: crate::RecipeInput::Good("oats".into()),
        input_units: 1,
        input_denominator: 1,
        extra_inputs: vec![],
        physical_byproducts: vec![],
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("mead".into(), 100_000)]),
        season: None,
    }];
    rules.buildings[kind].methods[processor]
        .containers_per_output
        .insert(
            "mead".into(),
            crate::ProductionRatio {
                numerator: 1,
                denominator: 1000,
            },
        );
    rules.buildings[kind].methods[method]
        .containers_per_output
        .insert(
            "cow_milk".into(),
            crate::ProductionRatio {
                numerator: 1,
                denominator: 1000,
            },
        );
    let definition = &rules.buildings[kind];
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let milk = crate::fixtures::good(&rules, "cow_milk");
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].culture = "connachta".into();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    building.method_levels[processor] = 1;
    crate::tests::sync_levels(&rules, building);
    building.stock[oats] = 1;
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[cattle] = 25;
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 50);
    let pools = crate::level_job_pools(definition, &building.method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| {
            (
                (u32::try_from(farm).unwrap(), 0, pool.job.id.clone()),
                pool.places * 1_000_000,
            )
        })
        .collect();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let mut morning = plan_place_morning(
        &rules,
        &place,
        &crate::contracts::ContractBook::default(),
        &prices,
        4,
        &today,
    )
    .unwrap();
    let rates = crate::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let ledger = morning[farm]
        .process_morning_herd_with_exact_tools(
            &rules,
            &mut place,
            farm,
            &prices,
            4,
            &[1000, 1000],
            &[
                crate::fractions::Fraction::integer(1),
                crate::fractions::Fraction::integer(1),
            ],
            &rates,
        )
        .unwrap()
        .unwrap();
    assert_eq!(ledger.produced[milk], 80);
    assert_eq!(
        place.buildings[farm]
            .recipe_state
            .pantry_milli
            .get("hardwood"),
        None
    );
    assert!(
        crate::daily_ledger::production_segment(crate::daily_ledger::Phase::Raw, &ledger).is_some()
    );
    let processing = morning[farm]
        .process_reserved(&rules, &mut place, farm, &prices, 4, &[1000, 1000], &rates)
        .unwrap();
    assert_eq!(processing.recipe_inputs_opened[oats], 1);
    assert_eq!(
        place.buildings[farm]
            .recipe_state
            .pantry_milli
            .get("hardwood"),
        None
    );
    assert_eq!(ledger.produced[milk], 80);
    assert_eq!(place.buildings[farm].current_made[milk], 80);
}
