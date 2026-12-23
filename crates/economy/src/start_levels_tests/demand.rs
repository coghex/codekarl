//! Opening orders and household demand for food, fuel and comfort.

use super::*;

#[test]
fn shared_opening_order_matches_each_individual_good() {
    for rules in [fixtures::rules(), fixtures::shipped()] {
        let place = fixtures::place(&rules, 1);
        let pop = &place.pops[0];
        let expected = (0..rules.goods.len())
            .map(|good| projected_pop_order_units(&rules, pop, good).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(projected_pop_orders(&rules, pop).unwrap(), expected);
    }
}

// ---------------------------------------------------------------- needs and orders

#[test]
fn opening_food_credit_uses_calories_and_ignores_nonfood() {
    let mut rules = farm_of(vec![farming("farming")], 4);
    let oats = units(&rules, "oats");
    let hardwood = units(&rules, "hardwood");
    rules.goods[oats].kcal = 1320;
    rules.goods[oats].hunger_centi = 0;
    rules.goods[hardwood].kcal = 0;
    rules.goods[hardwood].hunger_centi = 900;
    assert_eq!(
        StartDemand::food_credit(&rules, &vec![(oats, 3), (hardwood, 7)]),
        3960
    );
}

#[test]
fn the_fixture_people_need_and_order_what_the_spec_states() {
    let rules = farm_of(vec![farming("farming")], 4);
    let demand = StartDemand::new(&rules, &peasants(&rules, 50)).unwrap();
    assert_eq!(demand.food_need(), 43_800_000);
    assert_eq!(demand.fuel_need(), 73_000);
    let mut orders = vec![0_u128; rules.goods.len()];
    orders[units(&rules, "oats")] = 4000;
    orders[units(&rules, "white_fish")] = 750;
    orders[units(&rules, "beef")] = 250;
    assert_eq!(demand.orders(), orders);
    // A food's order is the existing yearly projection.
    for food in ["oats", "white_fish", "beef"] {
        assert_eq!(
            demand.orders()[units(&rules, food)],
            projected_buy_units(&rules, &peasants(&rules, 50), food).unwrap(),
            "{food}"
        );
    }
}

#[test]
fn fuel_need_is_zero_without_data_and_shipped_at_twenty() {
    let rules = farm_of(vec![farming("farming")], 0);
    let demand = StartDemand::new(&rules, &peasants(&rules, 50)).unwrap();
    assert_eq!(demand.fuel_need(), 0);
    let shipped =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    assert!(
        shipped
            .pop_types
            .iter()
            .all(|kind| kind.fuel_need_milli_day == 20)
    );
    let fuel_methods: Vec<_> = shipped
        .buildings
        .iter()
        .flat_map(|b| &b.methods)
        .filter(|m| m.serves == "fuel")
        .map(|m| m.id.as_str())
        .collect();
    assert_eq!(fuel_methods, ["turf_cutting", "woodcutting"]);
}

#[test]
fn a_comfort_is_ordered_for_a_year_of_the_tier_rule_and_the_larger_tier_counts() {
    let mut rules = farm_of(vec![farming("farming")], 0);
    with_ale_order(&mut rules, 100);
    let pops = peasants(&rules, 50);
    let demand = StartDemand::new(&rules, &pops).unwrap();
    let ale = units(&rules, "ale");
    assert_eq!(demand.orders()[ale], 500);
    assert_eq!(
        demand.orders()[ale],
        tier_target_units_for_days(&rules, "peasant", 50, ale, 1, 365).unwrap()
    );
    // The live market's own target is for 240 days, and is unchanged.
    assert_eq!(
        tier_target_units(&rules, "peasant", 50, ale, 1).unwrap(),
        329
    );
    // Where a good is in both tiers, the larger amount is ordered, not the sum.
    rules.pop_types[0].luxuries_expectation_pm = 300;
    rules.goods[ale].luxuries_centi = 365;
    rules.comfort_profiles.get_mut("peasant").unwrap().insert(
        "luxuries".to_owned(),
        BTreeMap::from([("ale".to_owned(), 1000)]),
    );
    let demand = StartDemand::new(&rules, &pops).unwrap();
    assert_eq!(
        demand.orders()[ale],
        1500,
        "the luxuries amount is the larger"
    );
}

#[test]
fn two_pops_order_a_good_by_each_pops_larger_amount_and_the_place_adds_them() {
    // Fifty people whose diet gives a food 100‰ with no comfort for it, and fifty others with
    // none of that food in their diet whose niceties are all of it.
    let mut rules = farm_of(vec![farming("farming")], 0);
    rules.goods.push(good("bread", 365, 100, 2, false));
    rules.pop_types[1].niceties_expectation_pm = 100;
    rules.pop_types[0].niceties_expectation_pm = 0;
    rules.diet_profiles.insert(
        "peasant".to_owned(),
        BTreeMap::from([("oats".to_owned(), 900), ("bread".to_owned(), 100)]),
    );
    rules.diet_profiles.insert(
        "noble".to_owned(),
        BTreeMap::from([("oats".to_owned(), 1000)]),
    );
    rules.comfort_profiles.get_mut("noble").unwrap().insert(
        "niceties".to_owned(),
        BTreeMap::from([("bread".to_owned(), 1000)]),
    );
    let pops = vec![
        make_pop(&rules, "peasant", "connachta", "christianity", 50).unwrap(),
        make_pop(&rules, "noble", "connachta", "christianity", 50).unwrap(),
    ];
    let bread = units(&rules, "bread");
    assert_eq!(
        projected_pop_order_units(&rules, &pops[0], bread).unwrap(),
        500
    );
    assert_eq!(
        projected_pop_order_units(&rules, &pops[1], bread).unwrap(),
        1825
    );
    let demand = StartDemand::new(&rules, &pops).unwrap();
    assert_eq!(
        demand.orders()[bread],
        2325,
        "not the larger of the sums, 1,825"
    );
}

#[test]
fn fuel_has_no_opening_order_even_where_a_comfort_profile_names_it() {
    // Nobody needs fuel, but the peasants expect niceties at 100‰ and hardwood, a fuel good, is the whole of them: the daily market
    // would order it, the opening does not. A monastery level feeds everyone and fills every food order; the farm's one level is then
    // fishing (which gives the more food, after the year's raise), not farming for the hardwood that farming also makes.
    let mut rules = rules_with(
        vec![
            monastery_of(vec![method(
                "pre",
                "sea",
                "food",
                &[("oats", 5000), ("beef", 800), ("white_fish", 800)],
            )]),
            building(
                "farm",
                vec![
                    fishing(),
                    method(
                        "farming",
                        "usable_land",
                        "food",
                        &[("oats", 600), ("beef", 100), ("hardwood", 100)],
                    ),
                ],
            ),
        ],
        0,
    );
    let hardwood = units(&rules, "hardwood");
    rules.goods[hardwood].niceties_centi = 365;
    rules.pop_types[0].niceties_expectation_pm = 100;
    rules.comfort_profiles.get_mut("peasant").unwrap().insert(
        "niceties".to_owned(),
        BTreeMap::from([("hardwood".to_owned(), 1000)]),
    );
    let demand = StartDemand::new(&rules, &peasants(&rules, 50)).unwrap();
    assert_eq!(demand.orders()[units(&rules, "hardwood")], 0);
    // The daily market's own order for it is unchanged.
    assert_eq!(
        tier_target_units(&rules, "peasant", 50, units(&rules, "hardwood"), 1).unwrap(),
        329
    );
    let place = Place {
        monastery: 1,
        ..Place::new(50)
    };
    assert_eq!(place.sequence(&rules, "farm", 1), "S");
}

#[test]
fn needs_are_compared_exactly_through_the_start_when_their_products_overflow_128_bits() {
    // Twenty million people each need 10^18 thousandths of fuel a day: a year's fuel need of 7.3 x 10^27 and a year's food need of
    // 7.3 x 10^11. One fishing level provides half the food and none of the fuel; the cross products of the two shares are near
    // 2.7 x 10^39, beyond `u128`, so the comparison is exact in any size. The second level goes to the less covered need, fuel.
    let rules = farm_of(
        vec![
            method("fishing", "sea", "food", &[("white_fish", 1_000_000_000)]),
            wood(),
        ],
        1_000_000_000_000_000_000,
    );
    let place = Place::new(20_000_000);
    assert_eq!(place.sequence(&rules, "farm", 2), "SW");
}

#[test]
fn a_fuel_method_is_never_taken_for_the_food_it_also_makes() {
    // Nothing here serves food but a fuel method that makes plenty of it.
    let rules = farm_of(
        vec![method(
            "wood",
            "sea",
            "fuel",
            &[("hardwood", 100), ("oats", 4000), ("beef", 1000)],
        )],
        0,
    );
    let place = Place::new(50);
    assert_eq!(place.sequence(&rules, "farm", 3), "xxx");
}
