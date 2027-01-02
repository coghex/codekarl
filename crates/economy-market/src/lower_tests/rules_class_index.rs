//! The index of market foods by the live rules, in the lots and parts of a building.

#[test]
fn market_foods_tracks_live_fuel_toggle_in_both_directions_for_lots_and_parts() {
    let mut rules = crate::fixtures::shipped();
    let oats = rules
        .goods
        .iter()
        .position(|g| g.id == "oats")
        .expect("oats good");
    // Tag a staple food as fuel so toggling `supplies["fuel"]` flips its market-food status.
    if !rules.goods[oats].tags.iter().any(|t| t == "fuel") {
        rules.goods[oats].tags.push("fuel".into());
    }
    rules.goods[oats].supplies.insert("fuel".into(), 1000);
    rules.invalidate_derived_caches();

    // Warm the index with fuel > 0 (excluded from market_foods).
    assert!(!rules.market_foods().contains(&oats));

    // Toggle positive -> 0 without invalidating: must immediately enter market_foods.
    rules.goods[oats].supplies.insert("fuel".into(), 0);
    let live = crate::live_species(&rules);
    assert!(crate::food_lots::is_market_food(&rules, &live, oats));
    assert!(rules.market_foods().contains(&oats));

    // Verify FoodLots::divide and BuildingParts::whole see the toggled good as food (with a
    // household holding part of the lot for its own food target, lowering BuildingParts spare).
    let mut place = crate::fixtures::place(&rules, 1);
    crate::fixtures::fishery(&rules, &mut place);
    place.buildings[0].opening_owner = Some(0);
    place.pops[0].stock.fill(0);
    let prices: Vec<u64> = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    place.prices_milli.clone_from(&prices);
    place.buildings[0].stock[oats] = 20;
    let lots_food = crate::food_lots::FoodLots::divide(&rules, &place, &prices).unwrap();
    assert_eq!(lots_food.of(0, 0, oats), 20);
    let food_as_food = crate::food_lots::PlaceFood::now(&rules, &place, &prices, None).unwrap();
    let parts_as_food = crate::swap::BuildingParts::whole(
        &rules,
        &place,
        &place,
        &prices,
        0,
        &crate::contracts::PlaceEstateLocks::default(),
        food_as_food,
    )
    .unwrap();
    assert!(
        parts_as_food.spare[0][0][oats] < 20,
        "household should retain part of the food lot while fuel supply is zero (got spare={})",
        parts_as_food.spare[0][0][oats]
    );

    // Toggle 0 -> positive without invalidating: must immediately leave market_foods and lots.
    rules.goods[oats].supplies.insert("fuel".into(), 1000);
    assert!(!crate::food_lots::is_market_food(&rules, &live, oats));
    assert!(!rules.market_foods().contains(&oats));
    let lots_fuel = crate::food_lots::FoodLots::divide(&rules, &place, &prices).unwrap();
    assert_eq!(lots_fuel.of(0, 0, oats), 0);
    let food_as_fuel = crate::food_lots::PlaceFood::now(&rules, &place, &prices, None).unwrap();
    let parts_as_fuel = crate::swap::BuildingParts::whole(
        &rules,
        &place,
        &place,
        &prices,
        0,
        &crate::contracts::PlaceEstateLocks::default(),
        food_as_fuel,
    )
    .unwrap();
    assert_eq!(parts_as_fuel.spare[0][0][oats], 20);
}
