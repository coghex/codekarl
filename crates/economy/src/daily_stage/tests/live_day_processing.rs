//! Live-day processing and the order of raw output, wages, and recipes.

use super::*;

#[test]
fn ck519_live_day_produces_and_processes_own_raw_output() {
    let (rules, mut state) = live_day_fixture();
    let ledger = crate::run_daily_economy(
        &rules,
        &mut state,
        ck_sim::Date {
            year: 768,
            month: 3,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let oats = crate::fixtures::good(&rules, "oats");
    let mead = crate::fixtures::good(&rules, "mead");
    assert!(ledger.produced[oats] > 0);
    assert!(ledger.recipe_inputs_opened[oats] > 0);
    assert!(ledger.produced[mead] > 0);
    assert_eq!(
        ledger.supper_consumption.as_ref().unwrap().stock_after,
        crate::total_state_stored_goods(&rules, &state).unwrap()
    );
    for good in 0..rules.goods.len() {
        assert_eq!(
            i128::from(ledger.stock_after[good]),
            i128::from(ledger.stock_before[good]) + i128::from(ledger.produced[good])
                - i128::from(ledger.recipe_inputs_opened[good])
                - i128::from(ledger.lost[good])
                + ledger.intervening_stock_change[good]
                + ledger.settlement_stock_change[good]
        );
    }
    assert!(
        ledger.places[0]
            .daily
            .as_ref()
            .expect("daily ledger is recorded")
            .reconciles(false)
    );
}

#[test]
fn ck519_first_day_wages_take_make_before_the_recipe() {
    let (mut rules, mut state) = live_day_fixture();
    let barley = crate::fixtures::good(&rules, "barley");
    let kind = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = kind
        .methods
        .iter_mut()
        .find(|method| method.id == "test_oat_processor")
        .unwrap();
    method.recipes[0].input = crate::RecipeInput::Good("barley".into());
    method.recipes[0].work_milli = 500;
    let place = &mut state.places[0];
    place.prices_milli[barley] = 1;
    let farm = &mut place.buildings[0];
    // Its owners leave the barley of the recipe's next thirty days and take what is past it (CK-795).
    let mut held = vec![0; rules.goods.len()];
    held[barley] = 1_000;
    let month =
        crate::supply::reserve::month_at_payday(&rules, farm, 768, &place.prices_milli, &held)
            .unwrap()[barley];
    assert!((1..1_000).contains(&month), "{month}");
    farm.stock[barley] = month + 10;
    farm.monthly_make
        .insert(u32::try_from(barley).unwrap(), month + 10);
    farm.wage_offers.insert("peasant_labour".into(), 10);
    place
        .trade
        .worked_days_millionths
        .insert((0, 0, "peasant_labour".into()), 31_000_000);
    let ledger = crate::run_daily_economy(
        &rules,
        &mut state,
        ck_sim::Date {
            year: 768,
            month: 4,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let day = ledger.places[0].daily.as_ref().unwrap();
    let payday = day
        .segments
        .iter()
        .find(|segment| segment.phase == crate::daily_ledger::Phase::Payday)
        .unwrap();
    let processing = day
        .segments
        .iter()
        .find(|segment| segment.phase == crate::daily_ledger::Phase::Processing)
        .unwrap();
    assert_eq!(payday.left["wages allocated"][barley], 10);
    assert_eq!(processing.left["inputs opened"][barley], 20, "{month}");
    assert!(day.reconciles(true));
}

/// What the owners leave at payday is ordinary stock after it: the day goes on as if nothing had been due to them (CK-795).
#[test]
fn the_month_that_owners_leave_at_payday_is_held_no_longer() {
    let (mut rules, state) = live_day_fixture();
    let barley = crate::fixtures::good(&rules, "barley");
    let kind = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    let mut methods = kind.unwrap().methods.iter_mut();
    let method = methods.find(|method| method.id == "test_oat_processor");
    method.unwrap().recipes[0].input = crate::RecipeInput::Good("barley".into());
    let after_a_day = |offer: u64, days: u64| {
        let mut state = state.clone();
        let place = &mut state.places[0];
        place.prices_milli[barley] = 1;
        place.pops[0].stock.fill(0);
        let farm = &mut place.buildings[0];
        farm.stock.fill(0);
        farm.stock[barley] = 20;
        farm.monthly_make = BTreeMap::from([(u32::try_from(barley).unwrap(), 20)]);
        farm.wage_offers.insert("peasant_labour".into(), offer);
        let worked = (0, 0, "peasant_labour".into());
        let all = &mut place.trade.worked_days_millionths;
        all.insert(worked, days * 1_000_000);
        let date = ck_sim::Date {
            year: 768,
            month: 4,
            day: 1,
            hour: 12,
        };
        let ledger = crate::run_daily_economy(&rules, &mut state, date).unwrap();
        let day = ledger.places[0].daily.as_ref().unwrap();
        let mut segments = day.segments.iter();
        let payday = segments.find(|segment| segment.phase == crate::daily_ledger::Phase::Payday);
        assert_eq!(payday.unwrap().left["wages allocated"][barley], 0);
        let place = &state.places[0];
        let home = &place.pops[0];
        (
            place.buildings[0].stock.clone(),
            home.stock.clone(),
            home.consumption.pantry_kcal.clone(),
            home.consumption.last_food_eaten,
        )
    };
    assert_eq!(after_a_day(10, 31), after_a_day(10, 0));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
fn ck519_same_step_raw_output_can_feed_a_recipe_without_double_credit() {
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    rules.seasons.insert("grain".into(), vec![1000; 12]);
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "mixed_farming")
        .unwrap();
    rules.buildings[kind].methods[method].producer = Some("peasant_labour".into());
    rules.buildings[kind].methods[method].annual_output = BTreeMap::from([("oats".into(), 310)]);
    rules.buildings[kind].methods[method].byproducts.clear();
    rules.buildings[kind].methods[method]
        .weight_byproducts
        .clear();
    rules.buildings[kind].methods[method].recipes = vec![crate::Recipe {
        input: crate::RecipeInput::Good("oats".into()),
        input_units: 1,
        input_denominator: 1,
        extra_inputs: vec![],
        physical_byproducts: vec![],
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("mead".into(), 1000)]),
        season: None,
    }];
    let definition = &rules.buildings[kind];
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    crate::tests::sync_levels(&rules, building);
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
    let mut morning = plan_place_morning(&rules, &place, &book, &prices, 3, &today).unwrap();
    let reserved_stock = morning
        .iter()
        .map(|building| building.recipes.reservation.stock.clone())
        .collect::<Vec<_>>();
    let reserved_pantry = morning
        .iter()
        .map(|building| building.recipes.reservation.pantry_milli.clone())
        .collect::<Vec<_>>();
    let waters = crate::PlaceWaters::default();
    let raw = RawPlaceDay {
        rules: &rules,
        contracts: &book,
        waters: &waters,
        seed: 42,
        date: ck_sim::Date {
            year: 768,
            month: 3,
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
    let raw_result = raw.settle(&mut place).unwrap();
    let oats = crate::fixtures::good(&rules, "oats");
    let mead = crate::fixtures::good(&rules, "mead");
    assert_eq!(raw_result.ledger.produced[oats], 8);
    let rates = crate::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let made = morning[farm]
        .process_reserved(
            &rules,
            &mut place,
            farm,
            &prices,
            3,
            &raw_result.level_factors_pm[farm],
            &rates,
        )
        .unwrap();
    assert_eq!(made.recipe_inputs_opened[oats], 8);
    // The short-tools factor also applies to the recipe's nominal output.
    assert_eq!(made.produced[mead], 6);
    let rate = rates[mead].as_ref().unwrap();
    let gain = rate
        .numerator
        .mul(&crate::bigint::Big::new(6))
        .divmod(&rate.denominator)
        .0
        .to_u128()
        .unwrap();
    assert_eq!(
        place.pops[0].consumption.food_history.expected_kcal() - before,
        u128::from(rules.goods[oats].kcal) * 8 + gain
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture traces the complete morning reservation path."
)]
fn ck519_place_morning_builds_reservations_from_effective_job_days() {
    let mut rules = crate::fixtures::shipped();
    let farm_kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[farm_kind]
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    rules.buildings[farm_kind].methods[method].recipes = vec![crate::Recipe {
        input: crate::RecipeInput::Good("hardwood".into()),
        input_units: 1,
        input_denominator: 1,
        extra_inputs: vec![],
        physical_byproducts: vec![],
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("oats".into(), 1000)]),
        season: None,
    }];
    rules.buildings[farm_kind].methods[method]
        .annual_output
        .insert("oats".into(), 310);
    let definition = &rules.buildings[farm_kind];
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    crate::tests::sync_levels(&rules, building);
    let wood = crate::fixtures::good(&rules, "hardwood");
    building.stock[wood] = 2;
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
    let mut plans = plan_place_morning(
        &rules,
        &place,
        &crate::contracts::ContractBook::default(),
        &prices,
        3,
        &today,
    )
    .unwrap();
    let exact_days = pools
        .iter()
        .map(|pool| ck_sim::exact_ratio::ExactRatio::from_signed(i128::from(pool.places * 27), 50))
        .collect::<Vec<_>>();
    let exact = plan_place_morning_with_exact(
        &rules,
        &place,
        &crate::contracts::ContractBook::default(),
        &prices,
        ck_sim::Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 12,
        },
        &today,
        &daily_production::PresentCrews::new(),
        Some(&[Some(exact_days)]),
    )
    .unwrap();
    assert_eq!(
        exact[farm].level_work[method][0].1,
        plans[farm].level_work[method][0]
            .1
            .mul(&crate::switching::Fraction::ratio(27, 50))
    );
    assert_eq!(
        exact[farm].recipes.recipes[0].plan.batches,
        plans[farm].recipes.recipes[0]
            .plan
            .batches
            .mul(&crate::switching::Fraction::ratio(27, 50))
    );
    assert_eq!(plans[farm].recipes.reservation.stock[wood], 1);
    assert_eq!(
        plans[farm].reservation_splits[wood],
        daily_production::HoldSplit { old: 1, made: 0 }
    );
    assert_eq!(place.buildings[farm].stock[wood], 2);
    let oats = crate::fixtures::good(&rules, "oats");
    let rates = crate::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let mut later = place.clone();
    later.buildings[farm].stock[wood] = 0;
    let mut late_plans = plan_place_morning(
        &rules,
        &later,
        &crate::contracts::ContractBook::default(),
        &prices,
        3,
        &today,
    )
    .unwrap();
    assert_eq!(late_plans[farm].recipes.reservation.stock[wood], 0);
    later.buildings[farm].stock[wood] = 1; // Bought at noon.
    let late = late_plans[farm]
        .process_reserved(&rules, &mut later, farm, &prices, 3, &[1000], &rates)
        .unwrap();
    assert_eq!(late.produced[oats], 1);
    assert_eq!(late.recipe_inputs_opened[wood], 1);
    let before = place.pops[0].consumption.food_history.expected_kcal();
    let ledger = plans[farm]
        .process_reserved(&rules, &mut place, farm, &prices, 3, &[1000], &rates)
        .unwrap();
    assert_eq!(ledger.produced[oats], 1);
    assert_eq!(ledger.recipe_inputs_opened[wood], 1);
    assert_eq!(place.buildings[farm].stock[wood], 1);
    assert_eq!(
        place.pops[0].consumption.food_history.expected_kcal() - before,
        u128::from(rules.goods[oats].kcal)
    );
}

/// CK-757: a surplus fuel that a recipe made covers the homes' need from the day it was made.
#[test]
fn a_recipes_surplus_fuel_is_shared_by_the_need_of_its_day() {
    let mut rules = crate::fixtures::shipped();
    for kind in &mut rules.pop_types {
        kind.fuel_need_milli_day = 0;
        kind.fuel_heat_micro_per_degree_day = 9400;
    }
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    rules.buildings[kind].methods[method].recipes = vec![crate::Recipe {
        input: crate::RecipeInput::Good("oats".into()),
        input_units: 1,
        input_denominator: 1,
        extra_inputs: vec![],
        physical_byproducts: vec![],
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("hardwood".into(), 4000)]),
        season: None,
    }];
    let definition = &rules.buildings[kind];
    let (oats, wood) = (
        crate::fixtures::good(&rules, "oats"),
        crate::fixtures::good(&rules, "hardwood"),
    );
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    // Only October has degree-hours: 26 in 31 days. From the 1st the year ahead has all of them in one run, a thousandth of a load a
    // person. From the 31st it has 1 day and 30 days, which come to nothing, and the wood is the owners', nine parts to one.
    for (day, expected) in [(1, [1, 1, 1, 1]), (31, [4, 0, 0, 0])] {
        let (mut place, farm) =
            crate::fuel::surplus::tests::four_homes(&rules, "farm", "butter_making");
        for pop in &mut place.pops {
            pop.stock.fill(0);
        }
        place.dh_months.fill(0);
        place.dh_months[0] = 26;
        place.dh_month_days = vec![31, 30, 31, 31, 28, 31, 30, 31, 30, 31, 31, 30];
        place.buildings[farm].stock[oats] = 1;
        let pools =
            crate::level_job_pools(definition, &place.buildings[farm].method_levels).unwrap();
        let today = pools
            .iter()
            .map(|pool| {
                (
                    (u32::try_from(farm).unwrap(), 0, pool.job.id.clone()),
                    pool.places * 1_000_000,
                )
            })
            .collect();
        let mut morning = plan_place_morning_at(
            &rules,
            &place,
            &crate::contracts::ContractBook::default(),
            &prices,
            crate::fixtures::noon(769, 10, day),
            &today,
            &daily_production::PresentCrews::new(),
        )
        .unwrap();
        let rates = crate::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
        let made = morning[farm]
            .process_reserved(&rules, &mut place, farm, &prices, 10, &[1000], &rates)
            .unwrap();
        assert_eq!(made.produced[wood], 4);
        let held = place.pops.iter().map(|pop| pop.stock[wood]);
        assert_eq!(held.collect::<Vec<_>>(), expected, "{day} October");
    }
}
