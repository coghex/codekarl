//! Dairy inputs, spoilage, butter production and milk accounting tests.

use super::*;

#[test]
fn ck518_live_dairy_keeps_old_milk_through_spoilage_and_processes_today() {
    let mut rules = fixtures::shipped();
    flatten_pasture(&mut rules);
    rules.seasons.insert(
        "cow_milk".into(),
        vec![0, 0, 100, 900, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    // The homes eat oats and lack nothing by it, so the dairy comes before their helpings of its milk (CK-793).
    for profile in rules.diet_profiles.values_mut() {
        *profile = BTreeMap::from([("oats".into(), 1000)]);
    }
    fixtures::enrich(&mut rules, "oats");
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let milking = definition
        .methods
        .iter()
        .position(|m| m.id == "milking")
        .unwrap();
    let butter = definition
        .methods
        .iter()
        .position(|m| m.id == "butter_making")
        .unwrap();
    let milk = fixtures::good(&rules, "cow_milk");
    let salt = fixtures::good(&rules, "sea_salt");
    let mut state = shipped_production_fixture(&rules);
    let farm = &mut state.places[0].buildings[0];
    farm.levels = 2;
    farm.method_levels.fill(0);
    farm.method_levels[milking] = 1;
    farm.method_levels[butter] = 1;
    farm.stock[milk] = 1;
    farm.stock[salt] = 100;
    stock_fixture_upkeep(&rules, farm);
    for pop in &mut state.places[0].pops {
        pop.stock[fixtures::good(&rules, "oats")] = 100;
    }
    let farm = &mut state.places[0].buildings[0];
    sync_levels(&rules, farm);
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let mut before_day = state.places[0].clone();
    let mut before_book = state.contracts.clone();
    spoilage::spoil_place(&rules, &mut before_day, &mut before_book).unwrap();
    assert_eq!(before_day.buildings[0].stock[milk], 1);
    assert_eq!(
        before_day.buildings[0]
            .recipe_state
            .stock_spoilage
            .get(u32::try_from(milk).unwrap()),
        500_000
    );
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 3,
            day: 6,
            hour: 12,
        },
    )
    .unwrap();
    let daily = ledger.places[0].daily.as_ref().unwrap();
    let spoil = &daily.segments[0];
    assert_eq!(spoil.phase, daily_ledger::Phase::Spoilage);
    assert_eq!(spoil.left["spoiled"][milk], 0);
    assert!(daily.reconciles(false));
    let raw = daily
        .segments
        .iter()
        .find(|s| s.phase == daily_ledger::Phase::Raw)
        .unwrap();
    // The dairy works in the evening (CK-792).
    let keeping = &ledger.supper_segments[2];
    assert_eq!(keeping.phase, daily_ledger::Phase::Keeping);
    assert_eq!(raw.closing[milk] - raw.opening[milk], 3, "milk A");
    assert_eq!(keeping.opening[milk] - keeping.closing[milk], 4, "milk B");
}

#[test]
fn ck518_day_starts_with_separate_measured_and_pantry_spoilage() {
    let mut rules = fixtures::rules();
    let oats = fixtures::good(&rules, "oats");
    rules.goods[oats].spoil_ppm = 500_000;
    rules.goods[oats].kcal = 3000;
    let mut place = fixtures::home_place(&rules, "home", 40, 40);
    place.pops[0].stock[oats] = 2;
    place.pops[0].consumption.pantry_kcal = vec![0; rules.goods.len()];
    place.pops[0].consumption.pantry_kcal[oats] = 2000;
    let mut state = EconomyState {
        places: vec![place],
        ..EconomyState::default()
    };
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 2,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let place = &ledger.places[0];
    let day = place.daily.as_ref().unwrap();
    assert_eq!(day.segments[0].phase, daily_ledger::Phase::Spoilage);
    assert_eq!(day.segments[0].left["spoiled"][oats], place.spoiled[oats]);
    assert!(day.spoilage.iter().any(|entry| entry.holding
        == daily_ledger::SpoilageHolding::Store(spoilage::StoreHolding::Pop(0))
        && entry.good == u32::try_from(oats).unwrap()
        && entry.amount == 1));
    assert!(day.spoilage.iter().any(|entry| entry.holding
        == daily_ledger::SpoilageHolding::PopPantry(0)
        && entry.good == u32::try_from(oats).unwrap()
        && entry.amount == 1000));
    assert!(day.reconciles(false));
}

#[test]
fn dairy_and_salt_goods_carry_their_authored_nutrients_and_classes() {
    let rules = shipped_rules();
    for (id, kcal, protein, nutrients, price, limit, class) in [
        (
            "butter",
            3250,
            4,
            [0, 3100, 0, 10, 7, 110],
            250,
            10_000,
            "dairy",
        ),
        (
            "buttermilk",
            1850,
            150,
            [47, 700, 1, 230, 0, 5400],
            20,
            10_000,
            "dairy",
        ),
        (
            "cow_cheese",
            1800,
            113,
            [0, 1180, 3, 135, 3, 3180],
            90,
            20_000,
            "dairy",
        ),
        (
            "sheep_cheese",
            1750,
            118,
            [0, 900, 3, 135, 2, 4800],
            130,
            20_000,
            "dairy",
        ),
        ("sea_salt", 0, 0, [0, 0, 0, 450, 0, 0], 15, 20_000, "salt"),
    ] {
        let good = rules.goods.iter().find(|good| good.id == id).unwrap();
        assert_eq!((good.kcal, good.protein_g), (kcal, protein));
        assert_eq!(
            [
                good.vitamin_c_mg,
                good.vitamin_a_ug,
                good.iron_mg,
                good.iodine_ug,
                good.vitamin_d_ug,
                good.calcium_mg
            ],
            nutrients
        );
        assert_eq!((good.base_price, good.pop_limit_milli), (price, limit));
        assert_eq!(good.category_supplied(class, 1), 1000);
        assert_eq!(good.category, class);
        assert_eq!(good.learn_pm, 50);
        assert!(
            rules.culture_goods["isles"]
                .known
                .iter()
                .any(|known| known == id)
        );
    }
}

#[test]
fn butter_uses_pooled_production_path_for_milk_salt_and_byproduct() {
    use ck_sim::exact_ratio::ExactRatio;
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let cow = good_at(&rules, "cow_milk");
    let salt = good_at(&rules, "sea_salt");
    let butter = good_at(&rules, "butter");
    let buttermilk = good_at(&rules, "buttermilk");
    let building = &mut state.places[0].buildings[0];
    building.level_records.truncate(1);
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[method] = 1;
    building.stock.fill(0);
    building.stock[cow] = 300;
    building.stock[salt] = 8;
    building.employment[0]
        .jobs
        .insert("peasant_labour".into(), 1);
    let pools = level_job_pools(farm, &building.method_levels).unwrap();
    let staffed = vec![ExactRatio::ONE];
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let mut output = vec![0; rules.goods.len()];
    let mut opened = output.clone();
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut heads = vec![ExactRatio::ZERO; rules.herd_species.len()];
    let mut nominal = vec![BTreeMap::new(); building.level_records.len()];
    recipe::settle_all_exact_with_nominal(
        &rules,
        farm,
        building,
        &pools,
        &staffed,
        1,
        30,
        1000,
        6,
        &prices,
        &mut output,
        &mut opened,
        &mut slaughter,
        &mut heads,
        &vec![Some(0); rules.herd_species.len()],
        None,
        None,
        None,
        Some(&mut nominal),
        None,
        None,
    )
    .unwrap();
    assert_eq!((output[butter], output[buttermilk]), (0, 0));
    assert_eq!(nominal[0]["butter"], ExactRatio::from(120));
    assert_eq!(nominal[0]["buttermilk"], ExactRatio::from(240));
    let reduced = upkeep::reduce_outputs(&nominal, &[ExactRatio::ONE]).unwrap();
    for (id, milli) in reduced {
        recipe::credit_output(&rules, building, &mut output, &id, milli).unwrap();
    }
    assert_eq!((output[butter], output[buttermilk]), (120, 240));
    assert_eq!((opened[cow], opened[salt]), (300, 8));
    assert_eq!(building.recipe_state.pantry_milli["sea_salt"], 500);
}

#[test]
fn constrained_butter_pool_fills_levels_in_record_order() {
    use ck_sim::exact_ratio::ExactRatio;
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let cow = good_at(&rules, "cow_milk");
    let salt = good_at(&rules, "sea_salt");
    let building = &mut state.places[0].buildings[0];
    building.level_records.truncate(1);
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    let mut second = building.level_records[0].clone();
    second.number = 1;
    building.level_records.push(second);
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[method] = 2;
    building.stock.fill(0);
    building.stock[cow] = 50;
    building.stock[salt] = 2;
    let pools = level_job_pools(farm, &building.method_levels).unwrap();
    let staffed = vec![ExactRatio::from(2)];
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let mut output = vec![0; rules.goods.len()];
    let mut opened = output.clone();
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut heads = vec![ExactRatio::ZERO; rules.herd_species.len()];
    let mut nominal = vec![BTreeMap::new(); 2];
    recipe::settle_all_exact_with_nominal(
        &rules,
        farm,
        building,
        &pools,
        &staffed,
        1,
        1,
        1000,
        6,
        &prices,
        &mut output,
        &mut opened,
        &mut slaughter,
        &mut heads,
        &vec![Some(0); rules.herd_species.len()],
        None,
        None,
        None,
        Some(&mut nominal),
        None,
        None,
    )
    .unwrap();
    assert_eq!(nominal[0]["butter"], ExactRatio::from_signed(25, 2));
    assert_eq!(nominal[1]["butter"], ExactRatio::from_signed(15, 2));
    assert_eq!(nominal[0]["buttermilk"], ExactRatio::from(25));
    assert_eq!(nominal[1]["buttermilk"], ExactRatio::from(15));
}

#[test]
fn daily_butter_output_uses_upkeep_after_the_recipe() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let cow = good_at(&rules, "cow_milk");
    let salt = good_at(&rules, "sea_salt");
    let butter = good_at(&rules, "butter");
    let buttermilk = good_at(&rules, "buttermilk");
    let building = &mut state.places[0].buildings[0];
    building.levels = 1;
    building.level_records.truncate(1);
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[method] = 1;
    building.stock.fill(0);
    building.stock[cow] = 300;
    building.stock[salt] = 8;
    building
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 1000);
    building.employment[0].workers = 1;
    building.employment[0].jobs = BTreeMap::from([("peasant_labour".into(), 1)]);
    state.places[0].pops[0].employment[0] = building.employment[0].clone();
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let ledger = run_daily_economy(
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
    assert_eq!(
        (ledger.produced[butter], ledger.produced[buttermilk]),
        (0, 0)
    );
    // The dairy works in the evening (CK-792).
    let keeping = &ledger.supper_segments[2];
    let (made, opened) = (
        &keeping.entered["production"],
        &keeping.left["inputs opened"],
    );
    assert_eq!((made[butter], made[buttermilk]), (10, 20));
    assert_eq!((opened[cow], opened[salt]), (32, 1));
}
