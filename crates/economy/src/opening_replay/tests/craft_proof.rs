//! CK-613: the in-place craft trial agrees with the whole-place reference.
use super::super::{
    allocation::{Assignment, Inputs, Problem},
    craft::{CraftTrial, candidates},
};
use super::recipes::{Case, q, stock, synthetic};
use super::*;
use crate::{Recipe, RecipeInput};
use ck_sim::exact_ratio::ExactRatio as Q;

fn fixture(two_outputs: bool, room: u128) -> (Rules, Recipe, Case) {
    let mut rules = shipped();
    for id in ["butter", "cow_cheese", "clay"] {
        let g = good(&rules, id);
        rules.goods[g].volume_ml = if id == "clay" { 1 } else { 600 };
        rules.goods[g].stacked_outside = false;
        rules.goods[g].pop_limit_milli = 1_000_000;
        rules.goods[g].spoil_ppm = 0;
    }
    let wood = good(&rules, "hardwood");
    rules.goods[wood].stacked_outside = true;
    let mut recipe = synthetic(RecipeInput::Good("hardwood".into()), 1);
    if two_outputs {
        recipe.outputs_milli.insert("cow_cheese".into(), 1000);
    }
    let method = &mut rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "wright")
        .unwrap()
        .methods[0];
    method.containers_per_output.clear();
    method.recipes = vec![recipe.clone()];
    let mut workshop = building_state(&rules, "wright", 1, 1);
    workshop.method_levels[0] = 1;
    sync_levels(&rules, &mut workshop);
    let mut place = empty_fixture(&rules, workshop);
    place.buildings.push(building_state(&rules, "farm", 0, 1));
    let untouched = storehouse(&rules, &mut place);
    let filler = good(&rules, "clay");
    place.pops[0].stock[filler] = 7;
    place.buildings[untouched]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[filler] = 3;
    place.buildings[untouched].stock[filler] = 3;
    stock(&rules, &mut place, 0, &[("hardwood", 1)]);
    stock(&rules, &mut place, 1, &[("hardwood", 3)]);
    for b in 0..2 {
        place.buildings[b]
            .recipe_state
            .stock_spoilage
            .set(u32::try_from(wood).unwrap(), 800_000);
    }
    let capacity = crate::receipt_capacity_ml(&rules, &place.buildings[0]).unwrap();
    let occupied = crate::volume_used(&rules, &place.buildings[0].stock, None).unwrap();
    place.buildings[0].stock[filler] = u64::try_from(capacity - occupied - room).unwrap();
    let mut case = Case::new(&rules, place);
    case.make[0][wood] = 1;
    case.make[1][wood] = 3;
    (rules, recipe, case)
}

fn plan(case: &Case, rules: &Rules, recipe: &Recipe, max: u64) -> (Inputs, Problem, Assignment) {
    let method = &rules
        .buildings
        .iter()
        .find(|b| b.id == "wright")
        .unwrap()
        .methods[0];
    let inputs = Inputs::new(rules, method, recipe).unwrap();
    let (free, reserved) =
        case.pantries
            .availability(&case.place, &case.protection, 0, 0, rules.goods.len());
    let problem = Problem::new(rules, &inputs, &free, &reserved)
        .unwrap()
        .unwrap();
    let assignment = problem.at(&Q::from(max)).unwrap();
    assert_eq!(assignment.batches, Q::from(max));
    (inputs, problem, assignment)
}

fn reference_select(
    day: &mut RecipeDay<'_>,
    recipe: &Recipe,
    inputs: &Inputs,
    problem: &Problem,
    upper: Assignment,
) -> Result<Assignment, DataError> {
    if let Some(trial) = day.trial_craft((0, 0), recipe, inputs, &upper)? {
        trial.commit(day, (0, 0));
        return Ok(upper);
    }
    let segments = problem.segments(&upper.batches)?;
    let fallback = candidates(
        day.rules,
        recipe,
        inputs,
        &day.production.carry[0][0],
        &segments,
        &upper.batches,
    )?;
    for batches in fallback.into_iter().rev() {
        let assignment = problem.at(&batches)?;
        if let Some(trial) = day.trial_craft((0, 0), recipe, inputs, &assignment)? {
            trial.commit(day, (0, 0));
            return Ok(assignment);
        }
    }
    Ok(Assignment::zero(
        day.rules.goods.len(),
        inputs.requirements.len(),
    ))
}

#[test]
fn largest_smaller_and_no_candidate_match_full_trial() {
    for (two_outputs, room, upper, winner) in
        [(false, 1800, 3, 3), (false, 1200, 3, 2), (true, 1000, 2, 0)]
    {
        let (rules, recipe, mut actual) = fixture(two_outputs, room);
        let (_, _, mut reference) = fixture(two_outputs, room);
        let (inputs, problem, assignment) = plan(&actual, &rules, &recipe, upper);
        let before = CraftTrial::capture(&actual.day(&rules), (0, 0));
        assert!(before == CraftTrial::capture(&reference.day(&rules), (0, 0)));
        let work = actual.production.work.clone();
        let carries = actual.production.carry.clone();
        // Exercise each refused candidate separately as well as through the
        // full search, before allowing an accepted trial to change the books.
        let segments = problem.segments(&assignment.batches).unwrap();
        let fallback = candidates(
            &rules,
            &recipe,
            &inputs,
            &actual.production.carry[0][0],
            &segments,
            &assignment.batches,
        )
        .unwrap();
        for batches in std::iter::once(assignment.batches.clone()).chain(fallback.into_iter().rev())
        {
            if batches == Q::from(winner) {
                break;
            }
            let candidate = problem.at(&batches).unwrap();
            assert!(
                actual
                    .day(&rules)
                    .trial_craft((0, 0), &recipe, &inputs, &candidate)
                    .unwrap()
                    .is_none()
            );
            assert!(
                !actual
                    .day(&rules)
                    .try_craft((0, 0), &recipe, &inputs, &candidate)
                    .unwrap()
            );
            assert!(CraftTrial::capture(&actual.day(&rules), (0, 0)) == before);
            assert_eq!(actual.production.carry, carries);
        }
        let expected = reference_select(
            &mut reference.day(&rules),
            &recipe,
            &inputs,
            &problem,
            assignment.clone(),
        )
        .unwrap();
        let selected = actual
            .day(&rules)
            .select_craft((0, 0), &recipe, &inputs, &problem, assignment)
            .unwrap();
        assert_eq!(selected, expected);
        assert_eq!(selected.batches, Q::from(winner));
        let after = CraftTrial::capture(&actual.day(&rules), (0, 0));
        assert!(after == CraftTrial::capture(&reference.day(&rules), (0, 0)));
        assert_eq!(actual.production.work, work);
        assert_eq!(actual.production.carry, reference.production.carry);
        if winner == 0 {
            assert!(after == before);
            assert_eq!(actual.production.carry, carries);
        }
    }
}

fn compare_error(
    rules: &Rules,
    recipe: &Recipe,
    actual: &mut Case,
    inputs: &Inputs,
    assignment: &Assignment,
    message: &str,
) {
    let before = CraftTrial::capture(&actual.day(rules), (0, 0));
    let work = actual.production.work.clone();
    let carries = actual.production.carry.clone();
    let Err(expected) = actual
        .day(rules)
        .trial_craft((0, 0), recipe, inputs, assignment)
    else {
        panic!("reference trial unexpectedly succeeded");
    };
    assert_eq!(expected, error(message));
    assert!(CraftTrial::capture(&actual.day(rules), (0, 0)) == before);
    assert_eq!(
        actual
            .day(rules)
            .try_craft((0, 0), recipe, inputs, assignment),
        Err(expected)
    );
    assert!(CraftTrial::capture(&actual.day(rules), (0, 0)) == before);
    assert_eq!(actual.production.work, work);
    assert_eq!(actual.production.carry, carries);
}

#[test]
fn overdraw_after_opening_aged_stock_restores_all_books() {
    let (rules, recipe, mut actual) = fixture(false, 1800);
    let (inputs, _, mut assignment) = plan(&actual, &rules, &recipe, 1);
    assignment.physical[0][good(&rules, "hardwood")] = Q::from(5);
    compare_error(
        &rules,
        &recipe,
        &mut actual,
        &inputs,
        &assignment,
        "recipe exceeds free stock",
    );
}

#[test]
fn single_and_second_output_ledger_overflow_restore_all_books() {
    for two_outputs in [false, true] {
        let (rules, mut recipe, mut actual) = fixture(two_outputs, 1800);
        let id = if two_outputs { "cow_cheese" } else { "butter" };
        let bad = good(&rules, id);
        assert!(good(&rules, "butter") < good(&rules, "cow_cheese"));
        recipe.outputs_milli.insert(id.into(), 1500);
        actual.production.carry[0][0][bad] = q(1, 4);
        let (inputs, _, assignment) = plan(&actual, &rules, &recipe, 1);
        // Establish the successful path before overflowing exactly one ledger
        // line. The first output really is routed on the two-output fixture,
        // and the failing output really changes the fractional carry.
        let before = CraftTrial::capture(&actual.day(&rules), (0, 0));
        let trial = actual
            .day(&rules)
            .trial_craft((0, 0), &recipe, &inputs, &assignment)
            .unwrap()
            .unwrap();
        trial.commit(&mut actual.day(&rules), (0, 0));
        assert_eq!(actual.receipts.today_own_make[0][bad], 1);
        if two_outputs {
            assert_eq!(actual.receipts.today_own_make[0][good(&rules, "butter")], 1);
        }
        assert_eq!(actual.production.carry[0][0][bad], q(3, 4));
        before.commit(&mut actual.day(&rules), (0, 0));
        actual.ledger.gross_recipe[bad] = u64::MAX;
        compare_error(
            &rules,
            &recipe,
            &mut actual,
            &inputs,
            &assignment,
            "physical units overflow",
        );
    }
}
