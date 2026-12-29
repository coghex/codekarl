//! Step R2: thirty days of the households' food, fuel and clothing.

use super::*;

/// Food that gives each unit of oats 3,000 kcal, so that a need is a whole number of units.
fn rules() -> Rules {
    let mut rules = shipped();
    let oats = good(&rules, "oats");
    rules.goods[oats].kcal = 3_000;
    rules
}

fn food(daily_kcal: u128) -> Household {
    Household {
        daily_kcal,
        ..Household::default()
    }
}

fn row(
    protection: &Protection,
    rows: fn(&Protection) -> &Rows,
    holding: Holding,
    rules: &Rules,
    id: &str,
) -> u64 {
    units(rows(protection), holding, rules, id)
}

fn free(protection: &Protection) -> &Rows {
    &protection.free
}

fn reserved(protection: &Protection) -> &Rows {
    &protection.reserved_household
}

/// A place of one pop, a storehouse, a farm with no levels and a barn, holding nothing.
fn village(rules: &Rules) -> (PlaceState, usize, usize, usize) {
    let mut place = place(rules, 1);
    place.pops[0].stock.fill(0);
    let house = storehouse(rules, &mut place);
    let farm = add_building(rules, &mut place, "farm", 0);
    let barn = add_building(rules, &mut place, "barn", 0);
    place.buildings[barn].storage = Some(crate::StorageIdentity {
        owner_type: "peasant".into(),
    });
    (place, house, farm, barn)
}

#[test]
fn equal_food_is_taken_from_the_lower_building_first() {
    let rules = shipped();
    let (mut place, _, first, second) = {
        let (mut place, house, _, _) = village(&rules);
        let a = add_building(&rules, &mut place, "farm", 0);
        let b = add_building(&rules, &mut place, "farm", 0);
        (place, house, a, b)
    };
    place.buildings[first].stock[good(&rules, "barley")] = 2;
    place.buildings[second].stock[good(&rules, "oats")] = 2;
    // Barley and oats keep equally long; 72,000 kcal is two units of barley.
    let protection = compute(&rules, &place, YEAR, Some(&food(2_400)));
    assert_eq!(
        row(
            &protection,
            reserved,
            Holding::Building(first),
            &rules,
            "barley"
        ),
        2
    );
    assert_eq!(
        row(&protection, free, Holding::Building(second), &rules, "oats"),
        2
    );
}

#[test]
fn personal_food_is_taken_before_any_building() {
    let rules = rules();
    let (mut place, _, farm, _) = village(&rules);
    place.pops[0].stock[good(&rules, "oats")] = 100;
    place.buildings[farm].stock[good(&rules, "oats")] = 100;
    // Eighty units of 3,000 kcal.
    let protection = compute(&rules, &place, YEAR, Some(&food(8_000)));
    assert_eq!(row(&protection, free, Holding::Pop(0), &rules, "oats"), 20);
    assert_eq!(
        row(&protection, reserved, Holding::Pop(0), &rules, "oats"),
        80
    );
    assert_eq!(
        row(&protection, free, Holding::Building(farm), &rules, "oats"),
        100
    );
}

#[test]
fn the_food_that_keeps_longest_is_taken_first() {
    let rules = rules();
    let (mut place, ..) = village(&rules);
    place.pops[0].stock[good(&rules, "oats")] = 100;
    place.pops[0].stock[good(&rules, "cow_milk")] = 100;
    let protection = compute(&rules, &place, YEAR, Some(&food(3_000)));
    assert_eq!(
        row(&protection, reserved, Holding::Pop(0), &rules, "oats"),
        30
    );
    assert_eq!(
        row(&protection, free, Holding::Pop(0), &rules, "cow_milk"),
        100
    );
}

#[test]
fn the_tiers_are_exhausted_in_order() {
    let rules = rules();
    let (mut place, house, farm, barn) = village(&rules);
    let oats = good(&rules, "oats");
    place.pops[0].stock[oats] = 10;
    let accounts = place.buildings[house].storehouse_accounts.as_mut().unwrap();
    accounts.pops[0][oats] = 10;
    accounts.communal[oats] = 10;
    place.buildings[farm].stock[oats] = 10;
    place.buildings[barn].stock[oats] = 10;
    // Forty-five units: the pop's own stock and account, the communal account, the ordinary building and half the barn.
    let protection = compute(&rules, &place, YEAR, Some(&food(4_500)));
    let account = Holding::PopAccount {
        building: house,
        pop: 0,
    };
    for (holding, taken) in [
        (Holding::Pop(0), 10),
        (account, 10),
        (Holding::Communal(house), 10),
        (Holding::Building(farm), 10),
        (Holding::Building(barn), 5),
    ] {
        assert_eq!(
            row(&protection, reserved, holding, &rules, "oats"),
            taken,
            "{holding:?}"
        );
        assert_eq!(
            row(&protection, free, holding, &rules, "oats"),
            10 - taken,
            "{holding:?}"
        );
    }
}

#[test]
fn a_need_between_two_units_takes_two_and_stops() {
    let rules = shipped();
    let (mut place, ..) = village(&rules);
    place.pops[0].stock[good(&rules, "barley")] = 5;
    // 100,020 kcal against units of 67,600.
    let protection = compute(&rules, &place, YEAR, Some(&food(3_334)));
    assert_eq!(
        row(&protection, reserved, Holding::Pop(0), &rules, "barley"),
        2
    );
    assert_eq!(row(&protection, free, Holding::Pop(0), &rules, "barley"), 3);
}

#[test]
fn fuel_is_thirty_days_less_the_hearth_taken_cheapest_per_heat_first() {
    let rules = shipped();
    let (mut place, house, ..) = village(&rules);
    for (id, held) in [("hardwood", 10), ("peat", 10), ("brushwood", 10)] {
        place.pops[0].stock[good(&rules, id)] = held;
    }
    // 33,000 milliheat less a 30,000 hearth is 3,000: ten brushwood (250 each, 2 a unit) are 2,500, then one peat (700 each).
    let household = Household {
        daily_heat_milli: 1_100,
        hearth_milli: 30_000,
        ..Household::default()
    };
    let protection = compute(&rules, &place, YEAR, Some(&household));
    assert_eq!(
        row(&protection, reserved, Holding::Pop(0), &rules, "brushwood"),
        10
    );
    assert_eq!(
        row(&protection, reserved, Holding::Pop(0), &rules, "peat"),
        1
    );
    assert_eq!(
        row(&protection, reserved, Holding::Pop(0), &rules, "hardwood"),
        0
    );

    // A pop's account in a storehouse never supplies fuel.
    let mut place = place;
    place.pops[0].stock.fill(0);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .pops[0][good(&rules, "peat")] = 50;
    let protection = compute(&rules, &place, YEAR, Some(&household));
    let account = Holding::PopAccount {
        building: house,
        pop: 0,
    };
    assert_eq!(row(&protection, free, account, &rules, "peat"), 50);
    assert_eq!(row(&protection, reserved, account, &rules, "peat"), 0);
}

#[test]
fn clothing_is_thirty_days_less_the_balance_taken_cheapest_per_person_day_first() {
    let rules = shipped();
    let (mut place, ..) = village(&rules);
    for (id, held) in [("linen", 5), ("woollen_cloth", 6), ("leather", 10)] {
        place.pops[0].stock[good(&rules, id)] = held;
    }
    // 21,000 tenths less a 2,000 balance is 19,000: the ten leather (800 each) are all there is, then five woollen cloth
    // (2,250 each). The three cost 5/16, 14/15 and 11/6 a person-day.
    let household = Household {
        daily_wear_tenths: 700,
        clothing_tenths: 2_000,
        ..Household::default()
    };
    let protection = compute(&rules, &place, YEAR, Some(&household));
    assert_eq!(
        row(&protection, reserved, Holding::Pop(0), &rules, "leather"),
        10
    );
    assert_eq!(
        row(
            &protection,
            reserved,
            Holding::Pop(0),
            &rules,
            "woollen_cloth"
        ),
        5
    );
    assert_eq!(
        row(&protection, reserved, Holding::Pop(0), &rules, "linen"),
        0
    );
}

#[test]
fn a_unit_step_r1_reserved_is_not_available_to_step_r2() {
    let mut rules = rules();
    let method = method_of(farm_def(&mut rules), "butter_making");
    method.recipes = vec![recipe("oats", "butter")];
    method.containers_per_output.clear();
    method.gear_annual_milli.clear();
    let (mut place, farm) = place_with(&rules, "farm", &[("butter_making", 1)]);
    place.buildings[farm].stock[good(&rules, "oats")] = 50;
    // Forty units are wanted, but thirty of the fifty are the recipe's.
    let protection = compute(&rules, &place, YEAR, Some(&food(4_000)));
    assert_eq!(
        row(
            &protection,
            reserved,
            Holding::Building(farm),
            &rules,
            "oats"
        ),
        20
    );
    assert_eq!(
        row(&protection, free, Holding::Building(farm), &rules, "oats"),
        0
    );
    assert_eq!(
        protection
            .reserved_recipe
            .values()
            .map(|row| row[good(&rules, "oats")])
            .sum::<u64>(),
        30
    );
}

#[test]
fn the_three_families_share_one_running_count_of_what_is_free() {
    // Leather here is both food and clothing, and a unit taken for one family is not taken again for the next.
    let rules = shipped();
    let (mut place, ..) = village(&rules);
    let leather = good(&rules, "leather");
    place.pops[0].stock[leather] = 3;
    let mut hungry = rules.clone();
    hungry.goods[leather].kcal = 1_000;
    // Food takes two of the three leather (2,000 kcal), leaving one for clothing, which wants thirty (24,000 tenths).
    let household = Household {
        daily_kcal: 2_000 / 30 + 1,
        daily_wear_tenths: 800,
        ..Household::default()
    };
    let protection = compute(&hungry, &place, YEAR, Some(&household));
    assert_eq!(
        row(&protection, reserved, Holding::Pop(0), &hungry, "leather"),
        3
    );
    assert_eq!(
        row(&protection, free, Holding::Pop(0), &hungry, "leather"),
        0
    );
}
