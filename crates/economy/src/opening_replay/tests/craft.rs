//! CK-583: craft delivery, exact fallback search and isolated trials.
use super::super::{
    allocation::{Assignment, Inputs, Problem},
    craft::CraftTrial,
};
use super::recipes::{Case, q, stock, synthetic};
use super::*;
use crate::{Method, Recipe, RecipeInput};
use ck_sim::exact_ratio::ExactRatio as Q;

mod search;
mod shipped;

const FIRST: &str = "butter";
const SECOND: &str = "cow_cheese";
const FILLER: &str = "clay";
const WOOD: &str = "hardwood";

fn method<'a>(rules: &'a Rules, kind: &str) -> &'a Method {
    &rules
        .buildings
        .iter()
        .find(|def| def.id == kind)
        .unwrap()
        .methods[0]
}
fn replace_recipe(rules: &mut Rules, kind: &str, recipe: &Recipe) {
    let method = &mut rules
        .buildings
        .iter_mut()
        .find(|def| def.id == kind)
        .unwrap()
        .methods[0];
    method.containers_per_output.clear();
    method.recipes = vec![recipe.clone()];
}
fn building(rules: &Rules, kind: &str, levels: u32) -> BuildingState {
    let mut building = building_state(rules, kind, levels, 1);
    building.method_levels[0] = levels;
    sync_levels(rules, &mut building);
    building
}
fn fixture(rules: &Rules, kind: &str) -> PlaceState {
    empty_fixture(rules, building(rules, kind, 1))
}
fn late_consumer(rules: &mut Rules, input: &str) -> BuildingState {
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    let mi = def
        .methods
        .iter()
        .position(|m| m.id == "butter_making")
        .unwrap();
    def.methods[mi].recipes = vec![synthetic(RecipeInput::Good(input.into()), 1)];
    def.methods[mi].containers_per_output.clear();
    farm(rules, &[("butter_making", 1)], "pasture")
}
fn output_good(rules: &mut Rules, id: &str, volume: u64) {
    let g = good(rules, id);
    rules.goods[g].volume_ml = volume;
    rules.goods[g].stacked_outside = false;
    rules.goods[g].pop_limit_milli = 1_000_000;
    rules.goods[g].spoil_ppm = 0;
}
fn synthetic_rules(first: u64, second: u64) -> Rules {
    let mut rules = shipped();
    output_good(&mut rules, FIRST, first);
    output_good(&mut rules, SECOND, second);
    output_good(&mut rules, FILLER, 1);
    rules
}
fn outputs_recipe(input: &str, outputs: &[(&str, u64)]) -> Recipe {
    let mut recipe = synthetic(RecipeInput::Good(input.into()), 1);
    recipe.outputs_milli = outputs
        .iter()
        .map(|&(id, amount)| (id.to_owned(), amount))
        .collect();
    recipe
}
/// Leave exactly the desired indoor room, using an unrelated good as filler.
fn room(rules: &Rules, building: &mut BuildingState, free_ml: u128) {
    let capacity = crate::receipt_capacity_ml(rules, building).unwrap();
    let used = crate::volume_used(rules, &building.stock, None).unwrap();
    building.stock[good(rules, FILLER)] = u64::try_from(capacity - used - free_ml).unwrap();
    assert_eq!(
        capacity - crate::volume_used(rules, &building.stock, None).unwrap(),
        free_ml
    );
}
fn plan(
    case: &Case,
    rules: &Rules,
    b: usize,
    recipe: &Recipe,
    upper: &Q,
) -> (Inputs, Problem, Assignment) {
    let inputs = Inputs::new(rules, method(rules, &case.place.buildings[b].kind), recipe).unwrap();
    let (free, reserved) =
        case.pantries
            .availability(&case.place, &case.protection, b, 0, rules.goods.len());
    let problem = Problem::new(rules, &inputs, &free, &reserved)
        .unwrap()
        .unwrap();
    let assignment = problem.at(upper).unwrap();
    (inputs, problem, assignment)
}
fn execute(case: &mut Case, rules: &Rules, b: usize, recipe: &Recipe, batches: &Q) -> Assignment {
    let kind = case.place.buildings[b].kind.clone();
    case.setup_work(b, 0, recipe, batches.clone());
    case.day(rules)
        .execute(b, 0, method(rules, &kind), recipe)
        .unwrap()
}
fn no_change(case: &mut Case, rules: &Rules, recipe: &Recipe, batches: &Q) {
    case.setup_work(0, 0, recipe, batches.clone());
    let before = CraftTrial::capture(&case.day(rules), (0, 0));
    let work = case.production.work.clone();
    let carries = case.production.carry.clone();
    assert_eq!(
        case.day(rules)
            .execute(0, 0, method(rules, "wright"), recipe)
            .unwrap()
            .batches,
        Q::ZERO
    );
    assert!(CraftTrial::capture(&case.day(rules), (0, 0)) == before);
    assert_eq!(case.production.work, work);
    assert_eq!(case.production.carry, carries);
}

#[test]
fn an_exact_fit_is_accepted_using_pre_delivery_room() {
    let mut rules = synthetic_rules(800, 600);
    let recipe = outputs_recipe(WOOD, &[(FIRST, 1000)]);
    replace_recipe(&mut rules, "wright", &recipe);
    let mut place = fixture(&rules, "wright");
    stock(&rules, &mut place, 0, &[(WOOD, 1)]);
    room(&rules, &mut place.buildings[0], 800);
    let mut case = Case::new(&rules, place);
    let g = good(&rules, FIRST);
    assert_eq!(
        case.receipts
            .operational_room(&rules, &case.place, 0, g)
            .unwrap(),
        1
    );
    assert_eq!(
        execute(&mut case, &rules, 0, &recipe, &Q::ONE).batches,
        Q::ONE
    );
    assert_eq!(case.receipts.today_own_make[0][g], 1);
    assert_eq!(
        case.receipts
            .operational_room(&rules, &case.place, 0, g)
            .unwrap(),
        0
    );
    case.commit(&rules);
    case.finish(&rules);
}

#[test]
fn input_frees_room_but_sequential_delivery_cannot_reassign_first_output() {
    let mut rules = synthetic_rules(800, 600);
    let wood = good(&rules, WOOD);
    rules.goods[wood].stacked_outside = false;
    rules.goods[wood].volume_ml = 200;
    let recipe = outputs_recipe(WOOD, &[(FIRST, 1000), (SECOND, 1000)]);
    replace_recipe(&mut rules, "wright", &recipe);
    let consumer = late_consumer(&mut rules, FIRST);
    let mut place = fixture(&rules, "wright");
    place.buildings.push(consumer);
    stock(&rules, &mut place, 0, &[(WOOD, 1)]);
    room(&rules, &mut place.buildings[0], 600);
    room(&rules, &mut place.buildings[1], 800);
    let mut case = Case::new(&rules, place);
    let (a, b) = (good(&rules, FIRST), good(&rules, SECOND));
    assert!(a < b);
    assert_eq!(
        case.receipts
            .operational_room(&rules, &case.place, 0, a)
            .unwrap(),
        1
    );
    assert_eq!(
        case.receipts
            .operational_room(&rules, &case.place, 0, b)
            .unwrap(),
        1
    );
    // T2 frees 200 ml at source; A now has two destinations but must use
    // the source first, leaving none for B.
    let (inputs, _, assignment) = plan(&case, &rules, 0, &recipe, &Q::ONE);
    let mut after = case.place.clone();
    after.buildings[0].stock[wood] = 0;
    assert_eq!(
        case.receipts
            .operational_room(&rules, &after, 0, a)
            .unwrap(),
        2
    );
    assert_eq!(
        case.receipts
            .operational_room(&rules, &after, 0, b)
            .unwrap(),
        1
    );
    assert!(
        case.day(&rules)
            .trial_craft((0, 0), &recipe, &inputs, &assignment)
            .unwrap()
            .is_none()
    );
    no_change(&mut case, &rules, &recipe, &Q::ONE);
}

#[test]
fn two_outputs_cannot_share_one_limited_volume() {
    let mut rules = synthetic_rules(600, 600);
    let recipe = outputs_recipe(WOOD, &[(FIRST, 1000), (SECOND, 1000)]);
    replace_recipe(&mut rules, "wright", &recipe);
    let mut place = fixture(&rules, "wright");
    stock(&rules, &mut place, 0, &[(WOOD, 1)]);
    room(&rules, &mut place.buildings[0], 1000);
    let mut case = Case::new(&rules, place);
    no_change(&mut case, &rules, &recipe, &Q::ONE);
}

#[test]
fn earlier_receipts_occupy_downstream_room_before_smithing() {
    let mut rules = synthetic_rules(600, 600);
    output_good(&mut rules, "iron_tools", 800);
    output_good(&mut rules, "sea_salt", 400);
    let recipe = outputs_recipe(WOOD, &[("iron_tools", 1000)]);
    replace_recipe(&mut rules, "smithy", &recipe);
    let consumer = late_consumer(&mut rules, "iron_tools");
    let mut place = fixture(&rules, "smithy");
    place.buildings.push(consumer);
    stock(&rules, &mut place, 0, &[(WOOD, 1)]);
    room(&rules, &mut place.buildings[0], 0);
    room(&rules, &mut place.buildings[1], 1000);
    let mut case = Case::new(&rules, place);
    let (salt, tool) = (good(&rules, "sea_salt"), good(&rules, "iron_tools"));
    assert_eq!(
        case.receipts
            .operational_room(&rules, &case.place, 0, tool)
            .unwrap(),
        1
    );
    assert_eq!(
        case.receipts
            .route_operational(&rules, &case.place, 1, salt, 1)
            .unwrap(),
        0
    );
    assert_eq!(
        case.receipts
            .operational_room(&rules, &case.place, 0, tool)
            .unwrap(),
        0
    );
    let before = CraftTrial::capture(&case.day(&rules), (0, 0));
    assert_eq!(
        execute(&mut case, &rules, 0, &recipe, &Q::ONE).batches,
        Q::ZERO
    );
    assert!(CraftTrial::capture(&case.day(&rules), (0, 0)) == before);
    assert_eq!(case.production.work[0][0], Q::ONE);
}

#[test]
fn barn_is_excluded_and_earlier_workshop_wins_the_single_consumer_slot() {
    let mut rules = synthetic_rules(800, 600);
    let recipe = outputs_recipe(WOOD, &[(FIRST, 1000)]);
    replace_recipe(&mut rules, "wright", &recipe);
    let consumer = late_consumer(&mut rules, FIRST);
    let mut place = fixture(&rules, "wright");
    place.buildings.push(building(&rules, "wright", 1));
    place.buildings.push(consumer);
    let barn = add_building(&rules, &mut place, "barn", 1);
    place.buildings[barn].storage = Some(crate::StorageIdentity {
        owner_type: "peasant".into(),
    });
    place.buildings[barn].employment[0]
        .jobs
        .insert("keepers".into(), 1);
    for b in 0..2 {
        stock(&rules, &mut place, b, &[(WOOD, 1)]);
        room(&rules, &mut place.buildings[b], 0);
    }
    room(&rules, &mut place.buildings[2], 800);
    let g = good(&rules, FIRST);
    assert_eq!(
        crate::receive_building(&rules, &mut place.buildings[barn].clone(), g, 1).unwrap(),
        0
    );
    let mut case = Case::new(&rules, place);
    assert_eq!(
        case.receipts
            .operational_room(&rules, &case.place, 0, g)
            .unwrap(),
        1
    );
    for b in 0..2 {
        case.setup_work(b, 0, &recipe, Q::ONE);
    }
    case.day(&rules).run(date(769, 1, 2, 12)).unwrap();
    assert_eq!(case.production.work[0][0], Q::ZERO);
    assert_eq!(case.production.work[1][0], Q::ONE);
    assert_eq!(case.place.buildings[1].stock[good(&rules, WOOD)], 1);
    case.commit(&rules);
    assert_eq!(case.place.buildings[2].stock[g], 1);
    assert_eq!(case.place.buildings[barn].stock[g], 0);
    case.finish(&rules);
}
