//! Live-day processing and the order of raw output, wages, and recipes.

use crate::daily_stage::morning_planning::{
    plan_place_morning, plan_place_morning_at, plan_place_morning_with_exact,
};
use crate::daily_stage::raw_place::RawPlaceDay;
use std::collections::BTreeMap;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
fn ck519_same_step_raw_output_can_feed_a_recipe_without_double_credit() {
    let mut rules = ck_economy::fixtures::shipped();
    ck_economy::fixtures::flatten_pasture(&mut rules);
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
    rules.buildings[kind].methods[method].recipes = vec![ck_economy::Recipe {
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
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
    ck_economy::fixtures::own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    ck_economy::fixtures::sync_levels(&rules, building);
    let pools = ck_economy::level_job_pools(definition, &building.method_levels).unwrap();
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
    let book = ck_economy::contracts::ContractBook::default();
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
        crews: &ck_economy::internal::consumption::daily_production::PresentCrews::new(),
        reserved_stock: &reserved_stock,
        reserved_pantry_milli: &reserved_pantry,
    };
    let before = place.pops[0].consumption.food_history.expected_kcal();
    let raw_result = raw.settle(&mut place).unwrap();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let mead = ck_economy::fixtures::good(&rules, "mead");
    assert_eq!(raw_result.ledger.produced[oats], 8);
    let rates =
        ck_economy_production::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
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
        .mul(&ck_economy::bigint::Big::new(6))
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
    let mut rules = ck_economy::fixtures::shipped();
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
    rules.buildings[farm_kind].methods[method].recipes = vec![ck_economy::Recipe {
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
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
    ck_economy::fixtures::own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    ck_economy::fixtures::sync_levels(&rules, building);
    let wood = ck_economy::fixtures::good(&rules, "hardwood");
    building.stock[wood] = 2;
    let pools = ck_economy::level_job_pools(definition, &building.method_levels).unwrap();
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
        &ck_economy::contracts::ContractBook::default(),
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
        &ck_economy::contracts::ContractBook::default(),
        &prices,
        ck_sim::Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 12,
        },
        &today,
        &ck_economy::internal::consumption::daily_production::PresentCrews::new(),
        Some(&[Some(exact_days)]),
    )
    .unwrap();
    assert_eq!(
        exact[farm].level_work[method][0].1,
        plans[farm].level_work[method][0]
            .1
            .mul(&ck_economy::fractions::Fraction::ratio(27, 50))
    );
    assert_eq!(
        exact[farm].recipes.recipes[0].plan.batches,
        plans[farm].recipes.recipes[0]
            .plan
            .batches
            .mul(&ck_economy::fractions::Fraction::ratio(27, 50))
    );
    assert_eq!(plans[farm].recipes.reservation.stock[wood], 1);
    assert_eq!(
        plans[farm].reservation_splits[wood],
        ck_economy_production::daily_production::HoldSplit { old: 1, made: 0 }
    );
    assert_eq!(place.buildings[farm].stock[wood], 2);
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let rates =
        ck_economy_production::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let mut later = place.clone();
    later.buildings[farm].stock[wood] = 0;
    let mut late_plans = plan_place_morning(
        &rules,
        &later,
        &ck_economy::contracts::ContractBook::default(),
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
    let mut rules = ck_economy::fixtures::shipped();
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
    rules.buildings[kind].methods[method].recipes = vec![ck_economy::Recipe {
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
        ck_economy::fixtures::good(&rules, "oats"),
        ck_economy::fixtures::good(&rules, "hardwood"),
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
            ck_economy_production::fixtures::home_fuel::four_homes(&rules, "farm", "butter_making");
        for pop in &mut place.pops {
            pop.stock.fill(0);
        }
        place.dh_months.fill(0);
        place.dh_months[0] = 26;
        place.dh_month_days = vec![31, 30, 31, 31, 28, 31, 30, 31, 30, 31, 31, 30];
        place.buildings[farm].stock[oats] = 1;
        let pools =
            ck_economy::level_job_pools(definition, &place.buildings[farm].method_levels).unwrap();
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
            &ck_economy::contracts::ContractBook::default(),
            &prices,
            ck_economy::fixtures::noon(769, 10, day),
            &today,
            &ck_economy::internal::consumption::daily_production::PresentCrews::new(),
        )
        .unwrap();
        let rates =
            ck_economy_production::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
        let made = morning[farm]
            .process_reserved(&rules, &mut place, farm, &prices, 10, &[1000], &rates)
            .unwrap();
        assert_eq!(made.produced[wood], 4);
        let held = place.pops.iter().map(|pop| pop.stock[wood]);
        assert_eq!(held.collect::<Vec<_>>(), expected, "{day} October");
    }
}
