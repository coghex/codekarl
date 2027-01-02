//! Places and workshops whose purposes ask for goods of other places.

use crate::fixtures::{add_building, good, level};
use crate::supply::walk_purposes;
use ck_economy::internal::consumption::food_rules::daily_need;
use ck_economy::internal::production::state_records::supply::Input;
use ck_economy::population::Population;
use ck_economy::{BuildingCost, PlaceState, RecipeInput, Rules};

/// The shipped rules with the design's isolating conditions: a share of 1000 per-mille, goods days equal to the target days.
pub fn rules() -> Rules {
    let mut rules = crate::fixtures::rules();
    rules.expedition.looks = true;
    rules.expedition.opening.share_pm = [1000, 1000];
    rules.expedition.opening.goods_days = rules.expedition.opening.target_days;
    rules
}

/// A place of one peasant pop of `workers` and `dependents` people, holding nothing but the clothing its year needs, with its
/// derived prices filled.
pub fn place(rules: &Rules, id: &str, workers: u64, dependents: u64) -> PlaceState {
    let mut place = crate::fixtures::place(rules, 1);
    id.clone_into(&mut place.id);
    let pop = &mut place.pops[0];
    pop.workers = workers;
    pop.dependents = dependents;
    pop.cells = Population::opening(workers, dependents, false);
    pop.clothing_state.balance_tenths = daily_need(&pop.cells).unwrap() * 365;
    place.month_opening_prices_milli = place.prices_milli.clone();
    place
}

/// Make the wright's one recipe a recipe of `input` that asks `units` thousandths over `denominator` of it per batch, and `batches` a
/// year (a non-leap year, the level's four places working every day).
pub fn recipe_of(
    rules: &mut Rules,
    input: RecipeInput,
    units: u64,
    denominator: u64,
    batches: u64,
) {
    // No structural material is wanted, so that only the recipe and the tools ask.
    for costs in rules.building_costs.values_mut() {
        for cost in costs.values_mut() {
            *cost = BuildingCost {
                work_days: 1,
                ..BuildingCost::default()
            };
        }
    }
    let wright = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "wright")
        .unwrap();
    let recipe = &mut wright.methods[0].recipes[0];
    recipe.input = input;
    recipe.input_units = units;
    recipe.input_denominator = denominator;
    recipe.work_milli = 4 * 365 * 1000 / batches;
}

/// A wright's workshop of one working level in the place, holding the tools it needs (so that only its recipe asks),
/// and no owner (the peasants' limit then applies). Returns its index.
pub fn add_workshop(rules: &Rules, place: &mut PlaceState) -> usize {
    place.supply_year = 769;
    let index = add_building(rules, place, "wright", 1);
    let building = &mut place.buildings[index];
    building.method_levels[0] = 1;
    building.level_records.push(level(0, 0, None, 13));
    building.stock[good(rules, "iron_tools")] = 1;
    index
}

pub fn tools_only(rules: &mut Rules, input: RecipeInput, batches: u64) {
    recipe_of(rules, input, 1000, 1, batches);
}

/// A wright whose costs are all zero but wood, and the walk of its purposes: `(class, target)`.
pub fn structural(cost: &BuildingCost) -> (Rules, PlaceState, usize) {
    let mut rules = rules();
    tools_only(&mut rules, RecipeInput::Good("oats".to_owned()), 1);
    for costs in rules.building_costs.values_mut() {
        for item in costs.values_mut() {
            *item = cost.clone();
        }
    }
    let mut home = place(&rules, "home", 6, 4);
    let works = add_workshop(&rules, &mut home);
    (rules, home, works)
}

pub fn walked_target(
    rules: &Rules,
    home: &PlaceState,
    works: usize,
    class: &str,
) -> (ck_sim::exact_ratio::ExactRatio, Vec<String>) {
    let prices: Vec<u64> = rules
        .goods
        .iter()
        .map(|item| item.base_price * 1000)
        .collect();
    let walked = walk_purposes(
        rules,
        &home.buildings[works],
        home.supply_year,
        &prices,
        &home.buildings[works].stock,
    )
    .unwrap();
    let found = walked
        .iter()
        .find(|item| matches!(&item.purpose.input, Input::BuildingClass(id) if id == class))
        .unwrap_or_else(|| panic!("no {class} purpose"));
    (
        found.purpose.target.clone(),
        found
            .members
            .iter()
            .map(|(member, _)| rules.goods[*member].id.clone())
            .collect(),
    )
}
