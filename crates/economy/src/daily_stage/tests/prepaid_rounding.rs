//! Exact prepaid production debits across days and save reloads.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The daily-driver witness compares a reload with an unbroken run."
)]
fn ck526_zero_debit_days_settle_through_the_daily_driver_after_reload() {
    use ck_sim::Canonical;
    let mut rules = crate::fixtures::shipped();
    let wood = crate::fixtures::good(&rules, "hardwood");
    let peat = crate::fixtures::good(&rules, "peat");
    let output = crate::fixtures::good(&rules, "hewn_timber_hard");
    rules.goods[peat].tags.push("tools".into());
    rules.goods[peat].supplies.insert("tools".into(), 1_000_000);
    let definition = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "wright")
        .unwrap();
    let method = &mut definition.methods[0];
    method.jobs[0].places = 1;
    let recipe = &mut method.recipes[0];
    recipe.input = crate::RecipeInput::Good("hardwood".into());
    recipe.input_units = 1;
    recipe.input_denominator = 3000;
    recipe.extra_inputs.clear();
    recipe.work_milli = 1000;
    recipe.outputs_milli = BTreeMap::from([("hewn_timber_hard".into(), 1000)]);
    let mut place = crate::fixtures::place(&rules, 1);
    let index = crate::swap_tests::add_building(&rules, &mut place, "wright", 1);
    place.buildings[index].method_levels[0] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[index]);
    let species = rules.herd_species.len();
    place.buildings[index].herds = vec![0; species];
    place.buildings[index].herd_birth_carries = vec![0; species];
    place.buildings[index].herd_death_carries = vec![0; species];
    place.buildings[index].herd_grazing_sums = vec![0; species];
    place.buildings[index].herd_product_carries =
        vec![0; rules.herd_species.iter().map(|s| s.products.len()).sum()];
    let job = crate::Employment {
        workers: 1,
        jobs: BTreeMap::from([("wrights".into(), 1)]),
        ..Default::default()
    };
    place.buildings[index].employment[0] = job.clone();
    place.pops[0].employment[index] = job;
    place.pops[0].workers = 1;
    place.buildings[index].stock[peat] = 1;
    place.prices_milli[peat] = 1;
    place.buildings[index]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 1);
    crate::tests::prepare_test_people(&mut place);
    let mut uninterrupted = crate::fixtures::world(vec![place]);
    let mut reloaded = uninterrupted.clone();
    for day in 2..=4 {
        for state in [&mut uninterrupted, &mut reloaded] {
            let result = crate::run_daily_economy(
                &rules,
                state,
                ck_sim::Date {
                    year: 769,
                    month: 4,
                    day,
                    hour: 12,
                },
            )
            .unwrap();
            assert_eq!(result.produced[output], 1, "day {day}");
            assert_eq!(state.places[0].buildings[index].stock[wood], 0);
            assert_eq!(
                state.places[0].buildings[index]
                    .recipe_state
                    .pantry_milli
                    .get("hardwood")
                    .copied()
                    .unwrap_or(0),
                0
            );
        }
        if day == 2 {
            let mut next_month = uninterrupted.clone();
            let result = crate::run_daily_economy(
                &rules,
                &mut next_month,
                ck_sim::Date {
                    year: 769,
                    month: 5,
                    day: 1,
                    hour: 12,
                },
            )
            .unwrap();
            assert_eq!(
                result.produced[output], 0,
                "April's credit cannot fund May work"
            );
            assert!(
                next_month.places[0].buildings[index]
                    .recipe_state
                    .monthly_inputs
                    .is_empty()
            );
            reloaded = crate::EconomyState::from_bytes(&reloaded.to_bytes().unwrap()).unwrap();
        }
    }
    assert_eq!(
        uninterrupted.to_bytes().unwrap(),
        reloaded.to_bytes().unwrap()
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The smithy witness exercises complete daily stages and both stock limits."
)]
fn exact_three_days_of_smithing_do_not_lose_prepaid_rounding() {
    // CK-497's iron and charcoal goods have not landed yet. Oats and hardwood
    // carry the same 1.2:1 input coefficients in this otherwise identical fixture.
    let mut rules = crate::fixtures::shipped();
    let bars = crate::fixtures::good(&rules, "oats");
    let charcoal = crate::fixtures::good(&rules, "hardwood");
    let peat = crate::fixtures::good(&rules, "peat");
    let tools = crate::fixtures::good(&rules, "hewn_timber_hard");
    rules.goods[peat].tags.push("tools".into());
    rules.goods[peat].supplies.insert("tools".into(), 1_000_000);
    let method = &mut rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "wright")
        .unwrap()
        .methods[0];
    method.jobs[0].places = 2;
    let recipe = &mut method.recipes[0];
    recipe.input = crate::RecipeInput::Good("oats".into());
    recipe.input_units = 6;
    recipe.input_denominator = 5;
    recipe.extra_inputs = vec![crate::RecipeIngredient {
        input: crate::RecipeInput::Good("hardwood".into()),
        quantity: crate::ProductionRatio {
            numerator: 1,
            denominator: 1,
        },
    }];
    recipe.work_milli = 600;
    recipe.outputs_milli = BTreeMap::from([("hewn_timber_hard".into(), 1000)]);
    let run = |days: u8, short: bool| {
        let mut place = crate::fixtures::place(&rules, 1);
        let index = crate::swap_tests::add_building(&rules, &mut place, "wright", 1);
        place.buildings[index].method_levels[0] = 1;
        crate::tests::sync_levels(&rules, &mut place.buildings[index]);
        let species = rules.herd_species.len();
        place.buildings[index].herds = vec![0; species];
        place.buildings[index].herd_birth_carries = vec![0; species];
        place.buildings[index].herd_death_carries = vec![0; species];
        place.buildings[index].herd_grazing_sums = vec![0; species];
        place.buildings[index].herd_product_carries =
            vec![0; rules.herd_species.iter().map(|s| s.products.len()).sum()];
        let job = crate::Employment {
            workers: 2,
            jobs: BTreeMap::from([("wrights".into(), 2)]),
            ..Default::default()
        };
        place.buildings[index].employment[0] = job.clone();
        place.pops[0].employment[index] = job;
        place.pops[0].workers = 2;
        place.buildings[index].stock[bars] = u64::from(days) * 4;
        let charcoal_milli = u64::from(days) * 10_000 / 3 - u64::from(short);
        place.buildings[index].stock[charcoal] = charcoal_milli / 1000;
        place.buildings[index]
            .recipe_state
            .pantry_milli
            .insert("hardwood".into(), charcoal_milli % 1000);
        place.buildings[index].stock[peat] = 1;
        place.prices_milli[peat] = 1;
        crate::tests::prepare_test_people(&mut place);
        let today = BTreeMap::from([(
            (u32::try_from(index).unwrap(), 0, "wrights".into()),
            2_000_000,
        )]);
        let prices = place.prices_milli.clone();
        let book = crate::contracts::ContractBook::default();
        let waters = crate::PlaceWaters::default();
        let mut made = 0;
        for day in 1..=days {
            let date = ck_sim::Date {
                year: 769,
                month: 4,
                day,
                hour: 12,
            };
            let mut morning = plan_place_morning_at(
                &rules,
                &place,
                &book,
                &prices,
                date,
                &today,
                &daily_production::PresentCrews::new(),
            )
            .unwrap();
            let stock = morning
                .iter()
                .map(|item| item.recipes.reservation.stock.clone())
                .collect::<Vec<_>>();
            let pantry = morning
                .iter()
                .map(|item| item.recipes.reservation.pantry_milli.clone())
                .collect::<Vec<_>>();
            let stage = RawPlaceDay {
                rules: &rules,
                contracts: &book,
                waters: &waters,
                seed: 42,
                date,
                quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
                prices: &prices,
                today: &today,
                crews: &daily_production::PresentCrews::new(),
                reserved_stock: &stock,
                reserved_pantry_milli: &pantry,
            };
            let raw = stage.settle(&mut place).unwrap();
            assert_eq!(raw.level_factors_pm[index], [1000]);
            let definition = rules
                .buildings
                .iter()
                .find(|kind| kind.id == "wright")
                .unwrap();
            let rates = crate::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
            made += morning[index]
                .process_reserved(
                    &rules,
                    &mut place,
                    index,
                    &prices,
                    4,
                    &raw.level_factors_pm[index],
                    &rates,
                )
                .unwrap()
                .produced[tools];
        }
        (
            made,
            place.buildings[index].stock[bars],
            place.buildings[index].stock[charcoal],
            place.buildings[index]
                .recipe_state
                .pantry_milli
                .get("hardwood")
                .copied()
                .unwrap_or(0),
            place.buildings[index]
                .recipe_state
                .output_milli
                .get("hewn_timber_hard")
                .copied()
                .unwrap_or(0),
        )
    };
    assert_eq!(run(3, false), (10, 0, 0, 0, 0));
    assert_eq!(run(30, false), (100, 0, 0, 0, 0));
    assert!(run(30, true).0 < 100);
}
