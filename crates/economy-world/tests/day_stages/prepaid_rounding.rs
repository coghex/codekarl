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
