//! Exact candidate set and rejected-trial atomicity.
use super::super::super::{craft::candidates, recipes::outputs};
use super::*;
use crate::{PhysicalByproduct, ProductionRatio, RecipeIngredient};

fn class_member(rules: &mut Rules, id: &str, contribution: u64, price: u64) {
    let g = good(rules, id);
    rules.goods[g].tags.push("craft_input".into());
    rules.goods[g]
        .supplies
        .insert("craft_input".into(), contribution);
    rules.goods[g].base_price = price;
    rules.goods[g].stacked_outside = true;
}

#[test]
fn zero_emission_input_kink_is_not_a_fallback() {
    let mut rules = synthetic_rules(600, 600);
    class_member(&mut rules, "oats", 500, 1);
    class_member(&mut rules, "barley", 1000, 3);
    let mut recipe = outputs_recipe("oats", &[(FIRST, 1000), (SECOND, 1000)]);
    recipe.input = RecipeInput::Class("craft_input".into());
    recipe.input_units = 1000;
    replace_recipe(&mut rules, "wright", &recipe);
    let mut place = fixture(&rules, "wright");
    stock(&rules, &mut place, 0, &[("oats", 1), ("barley", 1)]);
    room(&rules, &mut place.buildings[0], 1000);
    let mut case = Case::new(&rules, place);
    let (inputs, problem, upper) = plan(&case, &rules, 0, &recipe, &Q::ONE);
    assert_eq!(upper.batches, Q::ONE);
    let segments = problem.segments(&upper.batches).unwrap();
    assert_eq!(segments.len(), 2);
    assert_eq!(segments[0].end.batches, q(1, 2));
    assert_eq!(segments[0].end, segments[1].start);
    assert_eq!(segments[1].end, upper);
    assert!(
        candidates(
            &rules,
            &recipe,
            &inputs,
            &case.production.carry[0][0],
            &segments,
            &upper.batches
        )
        .unwrap()
        .is_empty()
    );
    no_change(&mut case, &rules, &recipe, &Q::ONE);
}

#[test]
fn constant_byproduct_interval_has_only_its_admissible_endpoint() {
    let mut rules = synthetic_rules(600, 600);
    class_member(&mut rules, "oats", 1000, 1);
    class_member(&mut rules, "barley", 2000, 3);
    let mut recipe = outputs_recipe("oats", &[(FIRST, 1000)]);
    recipe.input = RecipeInput::Class("craft_input".into());
    recipe.input_units = 1000;
    recipe.extra_inputs.push(RecipeIngredient {
        input: RecipeInput::Good("oats".into()),
        quantity: ProductionRatio {
            numerator: 1,
            denominator: 1,
        },
    });
    recipe.physical_byproducts.push(PhysicalByproduct {
        input_class: "craft_input".into(),
        output_good: SECOND.into(),
        quantity: ProductionRatio {
            numerator: 1,
            denominator: 1,
        },
    });
    replace_recipe(&mut rules, "wright", &recipe);
    let mut place = fixture(&rules, "wright");
    stock(&rules, &mut place, 0, &[("oats", 2), ("barley", 1)]);
    room(&rules, &mut place.buildings[0], 1200);
    let mut case = Case::new(&rules, place);
    let (inputs, problem, upper) = plan(&case, &rules, 0, &recipe, &Q::from(2));
    assert_eq!(upper.batches, Q::from(2));
    let segments = problem.segments(&upper.batches).unwrap();
    assert_eq!(segments.len(), 2);
    assert_eq!(segments[1].start.batches, Q::ONE);
    assert_eq!(segments[1].end, upper);
    let byproduct = good(&rules, SECOND);
    for endpoint in [&segments[1].start, &segments[1].end] {
        assert_eq!(
            outputs(&rules, &recipe, &inputs, endpoint).unwrap()[byproduct],
            Q::ONE
        );
    }
    assert_eq!(
        candidates(
            &rules,
            &recipe,
            &inputs,
            &case.production.carry[0][0],
            &segments,
            &upper.batches
        )
        .unwrap()
        .into_iter()
        .collect::<Vec<_>>(),
        vec![Q::ONE]
    );
    let selected = execute(&mut case, &rules, 0, &recipe, &Q::from(2));
    assert_eq!(selected.batches, Q::ONE);
    assert_eq!(selected.physical[0][good(&rules, "oats")], Q::ONE);
    assert_eq!(selected.physical[1][good(&rules, "oats")], Q::ONE);
    assert_eq!(case.ledger.gross_recipe[good(&rules, FIRST)], 1);
    assert_eq!(case.ledger.gross_recipe[byproduct], 1);
    case.commit(&rules);
    case.finish(&rules);
}

#[test]
fn larger_of_two_accepted_fallbacks_is_committed() {
    let mut rules = synthetic_rules(600, 600);
    let recipe = outputs_recipe(WOOD, &[(FIRST, 1000)]);
    replace_recipe(&mut rules, "wright", &recipe);
    let mut place = fixture(&rules, "wright");
    stock(&rules, &mut place, 0, &[(WOOD, 3)]);
    room(&rules, &mut place.buildings[0], 1200);
    let mut case = Case::new(&rules, place);
    let (inputs, problem, upper) = plan(&case, &rules, 0, &recipe, &Q::from(3));
    let segments = problem.segments(&upper.batches).unwrap();
    let fallback = candidates(
        &rules,
        &recipe,
        &inputs,
        &case.production.carry[0][0],
        &segments,
        &upper.batches,
    )
    .unwrap();
    assert_eq!(
        fallback.into_iter().collect::<Vec<_>>(),
        vec![Q::ONE, Q::from(2)]
    );
    for count in [1, 2] {
        let assignment = problem.at(&Q::from(count)).unwrap();
        assert!(
            case.day(&rules)
                .trial_craft((0, 0), &recipe, &inputs, &assignment)
                .unwrap()
                .is_some()
        );
    }
    assert_eq!(
        execute(&mut case, &rules, 0, &recipe, &Q::from(3)).batches,
        Q::from(2)
    );
    assert_eq!(case.ledger.gross_recipe[good(&rules, FIRST)], 2);
    case.commit(&rules);
    case.finish(&rules);
}

#[test]
fn failed_trial_leaves_aged_borrowed_stock_books_and_receipts_unchanged() {
    let mut rules = synthetic_rules(600, 600);
    let recipe = outputs_recipe(WOOD, &[(FIRST, 1000), (SECOND, 1000)]);
    replace_recipe(&mut rules, "wright", &recipe);
    let consumer = late_consumer(&mut rules, FIRST);
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    let method = def
        .methods
        .iter_mut()
        .find(|method| method.id == "butter_making")
        .unwrap();
    method.recipes[0].extra_inputs.push(RecipeIngredient {
        input: RecipeInput::Good(SECOND.into()),
        quantity: ProductionRatio {
            numerator: 1,
            denominator: 1,
        },
    });
    let wood = good(&rules, WOOD);
    let key = u32::try_from(wood).unwrap();
    for (receiver_room, winner) in [(1800, 1), (600, 0)] {
        let mut place = fixture(&rules, "wright");
        place.buildings.push(building_state(&rules, "farm", 0, 1));
        place.buildings.push(consumer.clone());
        stock(&rules, &mut place, 1, &[(WOOD, 2)]);
        place.buildings[1]
            .recipe_state
            .stock_spoilage
            .set(key, 800_000);
        room(&rules, &mut place.buildings[0], 0);
        room(&rules, &mut place.buildings[2], receiver_room);
        let mut case = Case::new(&rules, place);
        case.make[1][wood] = 2;
        case.setup_work(0, 0, &recipe, Q::from(2));
        let (inputs, _, upper) = plan(&case, &rules, 0, &recipe, &Q::from(2));
        assert_eq!(upper.batches, Q::from(2));
        let before = CraftTrial::capture(&case.day(&rules), (0, 0));
        let work = case.production.work.clone();
        let carries = case.production.carry.clone();
        assert!(
            case.day(&rules)
                .trial_craft((0, 0), &recipe, &inputs, &upper)
                .unwrap()
                .is_none()
        );
        assert!(CraftTrial::capture(&case.day(&rules), (0, 0)) == before);
        assert_eq!(case.production.work, work);
        assert_eq!(case.production.carry, carries);
        let selected = case
            .day(&rules)
            .execute(0, 0, super::method(&rules, "wright"), &recipe)
            .unwrap();
        assert_eq!(selected.batches, Q::from(winner));
        if winner == 0 {
            assert!(CraftTrial::capture(&case.day(&rules), (0, 0)) == before);
            assert_eq!(case.production.work, work);
            assert_eq!(case.production.carry, carries);
        } else {
            assert_eq!(case.place.buildings[1].stock[wood], 1);
            assert_eq!(
                case.place.buildings[1].recipe_state.stock_spoilage.get(key),
                400_000
            );
            assert_eq!(case.make[1][wood], 1);
            assert_eq!(case.protection.free[&Holding::Building(1)][wood], 1);
            assert_eq!(case.ledger.recipe_opened[wood], 1);
            assert_eq!(case.ledger.pantry_consumed_milli[wood], Q::from(1000));
            assert_eq!(case.production.work[0][0], Q::ONE);
        }
        case.commit(&rules);
        assert_eq!(case.place.buildings[2].stock[good(&rules, FIRST)], winner);
        assert_eq!(case.place.buildings[2].stock[good(&rules, SECOND)], winner);
        case.finish(&rules);
    }
}

#[test]
fn positive_fraction_at_full_bound_requires_room_even_without_whole_emission() {
    let mut rules = synthetic_rules(600, 600);
    let recipe = outputs_recipe(WOOD, &[(FIRST, 500)]);
    replace_recipe(&mut rules, "wright", &recipe);
    for (free, accepted) in [(0, 0), (600, 1)] {
        let mut place = fixture(&rules, "wright");
        stock(&rules, &mut place, 0, &[(WOOD, 1)]);
        room(&rules, &mut place.buildings[0], free);
        let mut case = Case::new(&rules, place);
        let wood = good(&rules, WOOD);
        let g = good(&rules, FIRST);
        assert_eq!(
            execute(&mut case, &rules, 0, &recipe, &Q::ONE).batches,
            Q::from(accepted)
        );
        assert_eq!(case.ledger.recipe_opened[wood], accepted);
        assert_eq!(case.ledger.gross_recipe[g], 0);
        assert_eq!(case.production.work[0][0], Q::from(1 - accepted));
        assert_eq!(case.production.carry[0][0][g], q(accepted, 2));
        case.commit(&rules);
        case.finish(&rules);
    }
}
