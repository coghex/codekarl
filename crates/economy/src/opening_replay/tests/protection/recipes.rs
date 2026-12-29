//! Step R1: thirty days of every working building's recipe inputs and upkeep.

use super::*;

fn method_index(rules: &Rules, kind: &str, id: &str) -> usize {
    rules
        .buildings
        .iter()
        .find(|item| item.id == kind)
        .unwrap()
        .methods
        .iter()
        .position(|method| method.id == id)
        .unwrap()
}

/// What every upkeep purpose of one building reserves of a good.
fn upkeep_units(protection: &Protection, rules: &Rules, building: usize, id: &str) -> u64 {
    protection
        .reserved_upkeep
        .iter()
        .filter(|((index, _), _)| *index == building)
        .map(|(_, row)| row[good(rules, id)])
        .sum()
}

/// Shipped rules in which the farm's butter-making is one recipe of `oats` alone, a batch a day at one place: 365 oats a year.
fn oat_rules() -> Rules {
    let mut rules = shipped();
    let method = method_of(farm_def(&mut rules), "butter_making");
    method.recipes = vec![recipe("oats", "butter")];
    method.containers_per_output.clear();
    method.gear_annual_milli.clear();
    rules
}

fn oat_farm(rules: &Rules, held: u64) -> (PlaceState, usize) {
    let (mut place, farm) = place_with(rules, "farm", &[("butter_making", 1)]);
    place.buildings[farm].stock[good(rules, "oats")] = held;
    (place, farm)
}

#[test]
fn one_recipe_is_a_group_of_one_and_reserves_thirty_days() {
    let rules = oat_rules();
    let (place, farm) = oat_farm(&rules, 50);
    let method = method_index(&rules, "farm", "butter_making");
    let protection = compute(&rules, &place, YEAR, None);
    assert_eq!(recipe_units(&protection, &rules, farm, method, "oats"), 30);
    assert_eq!(
        units(&protection.free, Holding::Building(farm), &rules, "oats"),
        20
    );
    assert_eq!(protection.reserved_recipe.len(), 1);
}

#[test]
fn the_shipped_singletons_reserve_their_inputs_and_nothing_for_containers() {
    // Only a container can serve the container purpose, so nothing else could take the hardwood.
    let rules = container_rules();
    let (mut place, farm) = place_with(&rules, "farm", &[("butter_making", 1)]);
    for (id, held) in [
        ("cow_milk", 5_000),
        ("sea_salt", 5_000),
        ("hardwood", 1_000),
    ] {
        place.buildings[farm].stock[good(&rules, id)] = held;
    }
    let butter = method_index(&rules, "farm", "butter_making");
    let protection = compute(&rules, &place, YEAR, None);
    // Nothing is kept for a recipe of a food that keeps under thirty days (CK-775).
    assert_eq!(
        recipe_units(&protection, &rules, farm, butter, "cow_milk"),
        0
    );
    assert!(recipe_units(&protection, &rules, farm, butter, "sea_salt") > 0);
    assert_eq!(
        units(
            &protection.free,
            Holding::Building(farm),
            &rules,
            "hardwood"
        ),
        1_000
    );

    let (mut place, smithy) = place_with(&rules, "smithy", &[("smithing", 1)]);
    for (id, held) in [
        ("wrought_iron", 1_000),
        ("charcoal", 1_000),
        ("bone", 1_000),
    ] {
        place.buildings[smithy].stock[good(&rules, id)] = held;
    }
    let smithing = method_index(&rules, "smithy", "smithing");
    let protection = compute(&rules, &place, YEAR, None);
    // Two places at 0.6 work-days a batch make 3,650/3 batches a year, 100 in thirty days; a batch takes 6/5 iron, one charcoal and a
    // handle, here two pounds of bone (CK-802).
    assert_eq!(
        recipe_units(&protection, &rules, smithy, smithing, "wrought_iron"),
        120
    );
    assert_eq!(
        recipe_units(&protection, &rules, smithy, smithing, "charcoal"),
        100
    );
    assert_eq!(
        recipe_units(&protection, &rules, smithy, smithing, "bone"),
        200
    );
}

#[test]
fn recipes_are_reserved_before_upkeep_and_apart_from_it() {
    let mut rules = oat_rules();
    // Iron tools feed both the recipe and the building's tools upkeep, which is 73 a year (0.1 for the level's ore factor and
    // 0.024 for the structure besides the 72.876 of gear) and so six in thirty days.
    method_of(farm_def(&mut rules), "butter_making").recipes = vec![recipe("iron_tools", "butter")];
    method_of(farm_def(&mut rules), "butter_making")
        .gear_annual_milli
        .insert("tools".into(), 72_876);
    let method = method_index(&rules, "farm", "butter_making");
    let tools = good(&rules, "iron_tools");
    let at = |held: u64| {
        let (mut place, farm) = place_with(&rules, "farm", &[("butter_making", 1)]);
        place.buildings[farm].stock[tools] = held;
        let protection = compute(&rules, &place, YEAR, None);
        (
            recipe_units(&protection, &rules, farm, method, "iron_tools"),
            upkeep_units(&protection, &rules, farm, "iron_tools"),
            units(
                &protection.free,
                Holding::Building(farm),
                &rules,
                "iron_tools",
            ),
        )
    };
    assert_eq!(at(32), (30, 2, 0));
    assert_eq!(at(40), (30, 6, 4));
}

#[test]
fn an_alternative_is_scaled_to_the_month_before_it_is_allocated() {
    let mut rules = shipped();
    let method = method_of(farm_def(&mut rules), "cheese_making");
    // The oats recipe is the cheaper, so the barley recipe is the alternative that goes through the limit.
    method.recipes = vec![
        recipe("oats", "cow_cheese"),
        recipe("barley", "sheep_cheese"),
    ];
    method.containers_per_output.clear();
    let (mut place, farm) = place_with(&rules, "farm", &[("cheese_making", 1)]);
    place.buildings[farm].stock[good(&rules, "barley")] = 100;
    let cheese = method_index(&rules, "farm", "cheese_making");
    let protection = compute(&rules, &place, YEAR, None);
    // 365 batches a year are 30 in a month: allocating the year and scaling afterwards would give 9.
    assert_eq!(
        recipe_units(&protection, &rules, farm, cheese, "barley"),
        30
    );
    assert_eq!(
        units(&protection.free, Holding::Building(farm), &rules, "barley"),
        70
    );
}

#[test]
fn the_grouped_planner_reserves_an_alternatives_salt_and_not_its_fresh_fish() {
    let mut rules = shipped();
    let mut alternative = method_of(farm_def(&mut rules), "fish_curing").recipes[0].clone();
    alternative.input = RecipeInput::Good("clay".into());
    alternative.input_units = 1;
    alternative.input_denominator = 1000;
    alternative.extra_inputs.clear();
    method_of(farm_def(&mut rules), "fish_curing")
        .recipes
        .push(alternative);
    let (mut place, farm) = place_with(&rules, "farm", &[("fish_curing", 1)]);
    for (id, held) in [("white_fish", 3), ("sea_salt", 1), ("hardwood", 1)] {
        place.buildings[farm].stock[good(&rules, id)] = held;
    }
    let curing = method_index(&rules, "farm", "fish_curing");
    let protection = compute(&rules, &place, YEAR, None);
    // A recipe outside the craft workshops has no claim on the homes' fuel, nor have the repairs of its units (CK-697).
    for (id, reserved, free) in [("white_fish", 0, 3), ("sea_salt", 1, 0), ("hardwood", 0, 1)] {
        assert_eq!(
            recipe_units(&protection, &rules, farm, curing, id),
            reserved
        );
        assert_eq!(
            units(&protection.free, Holding::Building(farm), &rules, id),
            free
        );
    }
}

#[test]
fn a_paused_level_still_reserves_but_an_abandoned_building_does_not() {
    let rules = oat_rules();
    let (mut place, farm) = oat_farm(&rules, 50);
    place.buildings[farm].level_records[0].paused = true;
    let method = method_index(&rules, "farm", "butter_making");
    let protection = compute(&rules, &place, YEAR, None);
    assert_eq!(recipe_units(&protection, &rules, farm, method, "oats"), 30);

    place.buildings[farm].abandoned = true;
    let protection = compute(&rules, &place, YEAR, None);
    assert!(protection.reserved_recipe.is_empty());
    assert!(protection.reserved_upkeep.is_empty());
    assert!(!protection.free.contains_key(&Holding::Building(farm)));
}

#[test]
fn a_recordless_barn_reserves_its_upkeep() {
    let rules = shipped();
    let mut place = place(&rules, 1);
    place.supply_year = YEAR;
    let barn = add_building(&rules, &mut place, "barn", 1);
    place.buildings[barn].storage = Some(crate::StorageIdentity {
        owner_type: "peasant".into(),
    });
    assert!(place.buildings[barn].level_records.is_empty());
    place.buildings[barn].stock.fill(1_000);
    let protection = compute(&rules, &place, YEAR, None);
    assert!(protection.reserved_recipe.is_empty());
    assert!(
        protection
            .reserved_upkeep
            .keys()
            .all(|(index, _)| *index == barn)
    );
    assert!(!protection.reserved_upkeep.is_empty());
}

#[test]
fn a_storehouse_reserves_from_its_communal_account_only() {
    let rules = shipped();
    let mut place = place(&rules, 1);
    place.supply_year = YEAR;
    place.pops[0].stock.fill(0);
    let house = storehouse(&rules, &mut place);
    let accounts = place.buildings[house].storehouse_accounts.as_mut().unwrap();
    accounts.communal.fill(1_000);
    accounts.pops[0].fill(1_000);
    let protection = compute(&rules, &place, YEAR, None);
    assert!(!protection.reserved_upkeep.is_empty());
    let account = Holding::PopAccount {
        building: house,
        pop: 0,
    };
    assert_eq!(protection.free[&account], vec![1_000; rules.goods.len()]);
    assert!(
        protection.free[&Holding::Communal(house)]
            .iter()
            .any(|&units| units < 1_000)
    );
    assert!(!protection.free.contains_key(&Holding::Building(house)));
}

#[test]
fn two_workshops_reserve_only_from_their_own_stock() {
    let rules = oat_rules();
    let (mut place, first) = oat_farm(&rules, 50);
    let second = add_building(&rules, &mut place, "farm", 1);
    let method = method_index(&rules, "farm", "butter_making");
    place.buildings[second].method_levels[method] = 1;
    sync_levels(&rules, &mut place.buildings[second]);
    place.buildings[second].stock[good(&rules, "oats")] = 20;
    let protection = compute(&rules, &place, YEAR, None);
    assert_eq!(recipe_units(&protection, &rules, first, method, "oats"), 30);
    assert_eq!(
        recipe_units(&protection, &rules, second, method, "oats"),
        20
    );
    assert_eq!(
        units(&protection.free, Holding::Building(first), &rules, "oats"),
        20
    );
    assert_eq!(
        units(&protection.free, Holding::Building(second), &rules, "oats"),
        0
    );
}

#[test]
fn year_zero_is_year_one() {
    let rules = oat_rules();
    let (place, _) = oat_farm(&rules, 50);
    assert_eq!(
        compute(&rules, &place, 0, None),
        compute(&rules, &place, 1, None)
    );
}

/// Shipped rules in which only a container can serve the container class: the hardwood, whose other classes are removed.
fn container_rules() -> Rules {
    let mut rules = shipped();
    let wood = good(&rules, "hardwood");
    rules.goods[wood].tags = vec!["container".into()];
    rules.goods[wood].supplies = BTreeMap::from([("container".into(), 1000)]);
    // Its worth for walls and tools has a row of its own (CK-825).
    let walls = rules.building_class_values.get_mut("wood").unwrap();
    walls.remove("hardwood").unwrap();
    rules
}

/// An extra input of one container a batch.
fn container_input() -> crate::RecipeIngredient {
    crate::RecipeIngredient {
        input: RecipeInput::Class("container".into()),
        quantity: crate::ProductionRatio {
            numerator: 1,
            denominator: 1,
        },
    }
}

#[test]
fn a_container_a_recipe_asks_for_is_not_reserved() {
    let mut rules = container_rules();
    let method = method_of(farm_def(&mut rules), "butter_making");
    let mut oats = recipe("oats", "butter");
    oats.extra_inputs.push(container_input());
    method.recipes = vec![oats];
    method.containers_per_output.clear();
    method.gear_annual_milli.clear();
    let (mut place, farm) = place_with(&rules, "farm", &[("butter_making", 1)]);
    place.buildings[farm].stock[good(&rules, "oats")] = 50;
    place.buildings[farm].stock[good(&rules, "hardwood")] = 100;
    let butter = method_index(&rules, "farm", "butter_making");
    let protection = compute(&rules, &place, YEAR, None);
    assert_eq!(recipe_units(&protection, &rules, farm, butter, "oats"), 30);
    assert_eq!(
        recipe_units(&protection, &rules, farm, butter, "hardwood"),
        0
    );
    assert_eq!(upkeep_units(&protection, &rules, farm, "hardwood"), 0);
    assert_eq!(
        units(
            &protection.free,
            Holding::Building(farm),
            &rules,
            "hardwood"
        ),
        100
    );
}

#[test]
fn a_container_does_not_limit_an_alternative() {
    let mut rules = container_rules();
    let method = method_of(farm_def(&mut rules), "cheese_making");
    // The oats recipe is the cheaper, so the barley recipe is the alternative that goes through the limit, and it asks for a
    // container the building does not hold.
    let mut barley = recipe("barley", "sheep_cheese");
    barley.extra_inputs.push(container_input());
    method.recipes = vec![recipe("oats", "cow_cheese"), barley];
    method.containers_per_output.clear();
    let (mut place, farm) = place_with(&rules, "farm", &[("cheese_making", 1)]);
    place.buildings[farm].stock[good(&rules, "barley")] = 100;
    let cheese = method_index(&rules, "farm", "cheese_making");
    let protection = compute(&rules, &place, YEAR, None);
    assert_eq!(
        recipe_units(&protection, &rules, farm, cheese, "barley"),
        30
    );
    assert_eq!(
        units(&protection.free, Holding::Building(farm), &rules, "barley"),
        70
    );

    // With containers held they are still left free.
    place.buildings[farm].stock[good(&rules, "hardwood")] = 100;
    let protection = compute(&rules, &place, YEAR, None);
    assert_eq!(
        recipe_units(&protection, &rules, farm, cheese, "hardwood"),
        0
    );
    assert_eq!(
        units(
            &protection.free,
            Holding::Building(farm),
            &rules,
            "hardwood"
        ),
        100
    );
}

/// A cheese method whose alternatives, in this order, ask for `barley`, `oats` or only containers (`big` ones a batch, which
/// makes it the dearest alternative, or a thousandth of one, the cheapest). All make the same cheese in the same work, so
/// they keep their order, and the cheapest is the group's preferred alternative. Returns the building holding `barley` barley
/// and 100 oats, and its method.
fn container_only_group(order: &[&str], barley: u64) -> (Rules, PlaceState, usize, usize) {
    let mut rules = container_rules();
    let alternatives = order
        .iter()
        .map(|kind| match *kind {
            "barley" | "oats" => recipe(kind, "cow_cheese"),
            other => {
                let mut only = recipe("oats", "cow_cheese");
                only.input = RecipeInput::Class("container".into());
                (only.input_units, only.input_denominator) = if other == "big" {
                    (1_000_000, 1)
                } else {
                    (1, 1_000)
                };
                only
            }
        })
        .collect();
    let method = method_of(farm_def(&mut rules), "cheese_making");
    method.recipes = alternatives;
    method.containers_per_output.clear();
    let (mut place, farm) = place_with(&rules, "farm", &[("cheese_making", 1)]);
    place.buildings[farm].stock[good(&rules, "barley")] = barley;
    place.buildings[farm].stock[good(&rules, "oats")] = 100;
    place.buildings[farm].stock[good(&rules, "hardwood")] = 100;
    let cheese = method_index(&rules, "farm", "cheese_making");
    (rules, place, farm, cheese)
}

fn container_only_reserve(order: &[&str]) -> (u64, u64, u64) {
    container_only_reserve_with(order, 10)
}

fn container_only_reserve_with(order: &[&str], barley: u64) -> (u64, u64, u64) {
    let (rules, place, farm, cheese) = container_only_group(order, barley);
    let protection = compute(&rules, &place, YEAR, None);
    (
        recipe_units(&protection, &rules, farm, cheese, "barley"),
        recipe_units(&protection, &rules, farm, cheese, "oats"),
        units(
            &protection.free,
            Holding::Building(farm),
            &rules,
            "hardwood",
        ),
    )
}

#[test]
fn a_dearer_container_only_alternative_is_skipped() {
    // Whether it comes first or in the middle it takes no share of the work: the barley takes the 10 batches its stock allows and
    // the oats, the preferred alternative, the other 20. The containers stay free.
    assert_eq!(
        container_only_reserve(&["big", "barley", "oats"]),
        (10, 20, 100)
    );
    assert_eq!(
        container_only_reserve(&["barley", "big", "oats"]),
        (10, 20, 100)
    );
    // Beside the preferred alternative alone it leaves all the month's work to it.
    assert_eq!(container_only_reserve(&["big", "oats"]), (0, 30, 100));
    assert_eq!(container_only_reserve(&["oats", "big"]), (0, 30, 100));
}

#[test]
fn a_cheaper_container_only_alternative_is_the_preferred_one_and_draws_nothing() {
    // The barley (10 batches) and then the oats (the other 20 of the 30) are run first, whichever side it is on.
    assert_eq!(
        container_only_reserve(&["barley", "oats", "tiny"]),
        (10, 20, 100)
    );
    assert_eq!(
        container_only_reserve(&["tiny", "barley", "oats"]),
        (10, 20, 100)
    );
    assert_eq!(container_only_reserve(&["tiny", "oats"]), (0, 30, 100));
}

#[test]
fn a_skipped_alternative_leaves_the_work_to_the_others_in_the_numbers_of_the_spec() {
    // Spec cases A10 (X is the barley): none of it held, 30 oats are reserved; 20 of it, and the 20 take two thirds of the work.
    assert_eq!(
        container_only_reserve_with(&["big", "barley", "oats"], 0),
        (0, 30, 100)
    );
    assert_eq!(
        container_only_reserve_with(&["big", "barley", "oats"], 20),
        (20, 10, 100)
    );
    // A11: the preferred recipe asks for nothing but containers; 100 of the other alternative's input reserve 30, 12 reserve 12.
    assert_eq!(
        container_only_reserve_with(&["tiny", "barley"], 100),
        (30, 0, 100)
    );
    assert_eq!(
        container_only_reserve_with(&["tiny", "barley"], 12),
        (12, 0, 100)
    );
}

#[test]
fn ck813_a_tanners_month_is_fifteen_hides_or_the_skins_in_store_first() {
    let rules = shipped();
    let tanning = method_index(&rules, "farm", "tanning");
    for (hides, skins, expected) in [(100, 0, (15, 0)), (100, 4, (14, 4)), (0, 100, (0, 60))] {
        let (mut place, farm) = place_with(&rules, "farm", &[("tanning", 1)]);
        place.buildings[farm].stock[good(&rules, "hides")] = hides;
        place.buildings[farm].stock[good(&rules, "sheepskins")] = skins;
        let protection = compute(&rules, &place, YEAR, None);
        let kept =
            ["hides", "sheepskins"].map(|id| recipe_units(&protection, &rules, farm, tanning, id));
        assert_eq!((kept[0], kept[1]), expected, "{hides} hides, {skins} skins");
    }
}
