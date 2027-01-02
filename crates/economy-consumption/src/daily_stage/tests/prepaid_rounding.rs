//! Exact prepaid production debits across days and save reloads.

use crate::daily_stage::morning_planning::plan_place_morning_at;
use crate::daily_stage::raw_place::RawPlaceDay;
use ck_economy_production::internal::consumption::daily_production;
use std::collections::BTreeMap;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The smithy witness exercises complete daily stages and both stock limits."
)]
fn exact_three_days_of_smithing_do_not_lose_prepaid_rounding() {
    // CK-497's iron and charcoal goods have not landed yet. Oats and hardwood
    // carry the same 1.2:1 input coefficients in this otherwise identical fixture.
    let mut rules = ck_economy::fixtures::shipped();
    let bars = ck_economy::fixtures::good(&rules, "oats");
    let charcoal = ck_economy::fixtures::good(&rules, "hardwood");
    let peat = ck_economy::fixtures::good(&rules, "peat");
    let tools = ck_economy::fixtures::good(&rules, "hewn_timber_hard");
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
    recipe.extra_inputs = vec![ck_economy::RecipeIngredient {
        input: crate::RecipeInput::Good("hardwood".into()),
        quantity: ck_economy::ProductionRatio {
            numerator: 1,
            denominator: 1,
        },
    }];
    recipe.work_milli = 600;
    recipe.outputs_milli = BTreeMap::from([("hewn_timber_hard".into(), 1000)]);
    let run = |days: u8, short: bool| {
        let mut place = ck_economy::fixtures::place(&rules, 1);
        let index = ck_economy::fixtures::add_building(&rules, &mut place, "wright", 1);
        place.buildings[index].method_levels[0] = 1;
        ck_economy::fixtures::sync_levels(&rules, &mut place.buildings[index]);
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
        ck_economy::fixtures::prepare_test_people(&mut place);
        let today = BTreeMap::from([(
            (u32::try_from(index).unwrap(), 0, "wrights".into()),
            2_000_000,
        )]);
        let prices = place.prices_milli.clone();
        let book = ck_economy::contracts::ContractBook::default();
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
            let rates =
                ck_economy_production::daily_recipe::recipe_credit_rates(&rules, definition)
                    .unwrap();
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
