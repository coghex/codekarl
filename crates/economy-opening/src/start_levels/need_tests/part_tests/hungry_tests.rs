//! CK-701: hungry people eat fresh food past its share of the diet, and a building feeds them
//! by what they eat once no field adds to the counted food.

use super::*;

/// The goods of these tests, in their order.
const FISH: usize = 0;
const GRAIN: usize = 1;
const FLOUR: usize = 2;
const TURF: usize = 3;

/// Ten people's need of a year, 24,000 kcal a day.
const YEAR: u128 = 8_760_000;
/// A level's catch: 96 fish a day, 9,600 kcal, against a room of 2,400.
const CATCH: u128 = 96 * 365;
/// The catch that fills the room.
const ROOM: u128 = 24 * 365;
/// The grain ten people store: half of a year's need.
const STORE: u128 = 43_800;

/// Fish that arrives evenly over the year, grain that keeps, flour of one kcal and turf. The farm's methods catch
/// fish, grow grain and cut turf, a unit each but for the field's five.
fn hungry_rules() -> Rules {
    let mut rules = rules_of(
        &[
            ("fish", 100, 500_000, NONE),
            ("grain", 100, 0, NONE),
            ("flour", 1, 0, NONE),
            ("turf", 0, 0, NONE),
        ],
        &[("fish", 100), ("grain", 900)],
    );
    rules.goods[GRAIN].pop_limit_milli = u64::try_from(STORE * 100).unwrap();
    rules.goods[TURF].tags = vec!["fuel".to_owned()];
    making(
        &mut rules,
        &[
            ("fish", CATCH.try_into().unwrap()),
            ("grain", STORE.try_into().unwrap()),
            ("turf", 1),
        ],
    );
    let methods = &mut rules.buildings[0].methods;
    methods[1].size_units = 5;
    methods[1].resource = "usable_land".to_owned();
    methods[2].serves = FUEL_NEED.to_owned();
    rules
}

/// The same with bees, which make 10,000 kcal of what keeps: a one-unit method after the others.
fn bee_rules() -> Rules {
    let mut rules = hungry_rules();
    let mut bees = rules.buildings[0].methods[0].clone();
    bees.id = "bees".to_owned();
    bees.annual_output = BTreeMap::from([("flour".to_owned(), 10_000)]);
    rules.buildings[0].methods.push(bees);
    rules
}

fn bees() -> Candidate {
    candidate(3, &[(FLOUR, 10_000)])
}

fn fishing() -> Candidate {
    candidate(0, &[(FISH, CATCH)])
}

/// `units` of what the farm's method `index` makes, from another building.
fn made(rules: &Rules, demand: &mut StartDemand, index: usize, good: usize, units: u128) {
    let method = &rules.buildings[0].methods[index];
    demand.provide_by_month(rules, method, &vec![(good, units)], &Vec::new());
}

/// The calories eaten in a year, and the extra among them.
fn eaten(rules: &Rules, demand: &StartDemand) -> (u128, Counted) {
    food(demand).eaten_by_the_hungry(rules, &food(demand).food, demand.food_need())
}

#[test]
fn a_hungry_building_fishes_until_its_part_of_the_year_is_eaten() {
    let rules = hungry_rules();
    let farm = &rules.buildings[0];
    let mut demand = ten(&rules);
    demand.begin_building(&rules, 5, 5);
    for year in [3_504_000, 7_008_000, YEAR] {
        assert_eq!(
            demand.choose(&rules, farm, &[fishing()], &[0; 3]),
            Some(0),
            "before {year}"
        );
        made(&rules, &mut demand, 0, FISH, CATCH);
        assert_eq!(eaten(&rules, &demand).0, year);
        // The first level fills the room, and none adds to the counted food after it.
        assert_eq!(demand.score(&rules, farm, &fishing()), 0);
        assert_eq!(demand.provided_need().0, 876_000);
    }
    assert_eq!(demand.choose(&rules, farm, &[fishing()], &[0; 3]), None);
    // With half of the units, half of the year is its part: the second level passes it.
    let mut demand = ten(&rules);
    demand.begin_building(&rules, 5, 10);
    made(&rules, &mut demand, 0, FISH, CATCH);
    assert_eq!(demand.choose(&rules, farm, &[fishing()], &[0; 3]), Some(0));
    made(&rules, &mut demand, 0, FISH, CATCH);
    assert_eq!(demand.choose(&rules, farm, &[fishing()], &[0; 3]), None);
}

#[test]
fn bees_that_score_a_little_do_not_keep_a_hungry_building_from_fishing() {
    let rules = bee_rules();
    let farm = &rules.buildings[0];
    let mut demand = ten(&rules);
    demand.begin_building(&rules, 5, 5);
    let both = [bees(), fishing()];
    for _ in 0..3 {
        assert_eq!(demand.choose(&rules, farm, &both, &[0; 4]), Some(1));
        made(&rules, &mut demand, 0, FISH, CATCH);
        assert_eq!(demand.score(&rules, farm, &fishing()), 0);
        assert!(demand.score(&rules, farm, &bees()) > 0);
    }
    // The year is eaten, and the choice is by the counted food again.
    assert_eq!(eaten(&rules, &demand).0, YEAR);
    assert_eq!(demand.choose(&rules, farm, &both, &[0; 4]), Some(0));
}

#[test]
fn while_a_field_scores_the_choice_is_by_the_counted_food() {
    let rules = bee_rules();
    let farm = &rules.buildings[0];
    let mut demand = ten(&rules);
    made(&rules, &mut demand, 0, FISH, ROOM);
    demand.begin_building(&rules, 5, 5);
    let all = [fishing(), candidate(1, &[(GRAIN, 50)]), bees()];
    let by_count = |candidate: &Candidate| demand.score(&rules, farm, candidate);
    assert!(by_count(&all[2]) > by_count(&all[1]) && by_count(&all[1]) > 0);
    assert_eq!(demand.choose(&rules, farm, &all, &[0; 4]), Some(2));
    assert_eq!(demand.choose(&rules, farm, &all[..2], &[0; 4]), Some(1));
    // Without the field the fish goes before the bees.
    let others = [fishing(), bees()];
    assert_eq!(demand.choose(&rules, farm, &others, &[0; 4]), Some(0));
}

#[test]
fn a_field_that_no_longer_fits_does_not_hold_the_fish_back() {
    let rules = bee_rules();
    let holding = || {
        let mut demand = ten(&rules);
        made(&rules, &mut demand, 0, FISH, ROOM);
        made(&rules, &mut demand, 1, GRAIN, 10_000);
        demand.begin_building(&rules, 4, 4);
        demand
    };
    // Nine units hold a field; four do not, and the hungry are fished for until the year is eaten.
    assert_eq!(filled(&rules, 9, &mut holding())[0], "grain");
    assert_eq!(
        filled(&rules, 4, &mut holding()),
        ["fish", "fish", "flour", "flour"]
    );
}

#[test]
fn a_garden_whose_vitamin_is_lacking_is_weighed_on_the_same_scale() {
    let mut rules = bee_rules();
    let farm = |rules: &Rules| rules.buildings[0].clone();
    let choice = |rules: &Rules| {
        let mut demand = ten(rules);
        made(rules, &mut demand, 0, FISH, ROOM);
        demand.begin_building(rules, 5, 5);
        demand.choose(rules, &farm(rules), &[fishing(), bees()], &[0; 4])
    };
    assert_eq!(choice(&rules), Some(0));
    // Vitamin C for far more than a year: a sixth of the whole need, and some for the calories. The fish adds four tenths.
    rules.goods[FLOUR].vitamin_c_mg = 1_000;
    assert_eq!(choice(&rules), Some(0));
    // With every nutrient lacking in it the level is worth a whole need.
    let good = &mut rules.goods[FLOUR];
    good.vitamin_a_ug = 1_000;
    good.iron_mg = 1_000;
    good.iodine_ug = 1_000;
    good.calcium_mg = 1_000;
    assert_eq!(choice(&rules), Some(1));
}

/// The score of `candidate` by what hungry people eat.
fn hungry_score(rules: &Rules, demand: &StartDemand, candidate: &Candidate) -> i128 {
    let now = food(demand);
    let count = |food: &Food| {
        let (_, extra) = now.eaten_by_the_hungry(rules, food, demand.food_need());
        now.count(rules, food).with(&extra)
    };
    let after = now.after(rules, &rules.buildings[0], candidate);
    demand.weigh(now, &count(&now.food), &count(&after))
}

#[test]
fn when_no_food_feeds_the_hungry_more_the_counted_food_chooses() {
    let mut rules = bee_rules();
    // All the fish comes in January, more than the hungry eat of it, and it is their only source of five nutrients.
    let january = vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    rules.seasons.insert("fish".to_owned(), january);
    let reference = rules.food_energy.nutrient_reference;
    let each = |nutrient: usize| u64::from(reference[nutrient]) * 3650 * 9 / 10 / 4_724;
    let fish = &mut rules.goods[FISH];
    fish.vitamin_c_mg = each(0);
    fish.vitamin_a_ug = each(1);
    fish.iron_mg = each(2);
    fish.iodine_ug = each(3);
    fish.calcium_mg = each(5);
    let farm = &rules.buildings[0];
    let mut demand = ten(&rules);
    made(&rules, &mut demand, 0, FISH, CATCH);
    demand.provide(&rules, &vec![(FLOUR, 4_000_000)]);
    demand.begin_building(&rules, 5, 5);
    // 744 fish fill the room and January's part of the hunger is 3,980 more.
    let (year, extra) = eaten(&rules, &demand);
    assert_eq!((year, extra.kcal), (4_472_355, 397_955));
    // More fish feeds nobody. Honey leaves less hunger in January, so less of the fish and its nutrients is eaten.
    assert_eq!(hungry_score(&rules, &demand, &fishing()), 0);
    assert!(hungry_score(&rules, &demand, &bees()) < 0);
    assert_eq!(demand.score(&rules, farm, &fishing()), 0);
    assert!(demand.score(&rules, farm, &bees()) > 0);
    let both = [fishing(), bees()];
    assert_eq!(demand.choose(&rules, farm, &both, &[0; 4]), Some(1));
}

#[test]
fn food_that_keeps_comes_first_and_the_whole_place_is_not_fished_for() {
    let rules = hungry_rules();
    let farm = &rules.buildings[0];
    let mut demand = ten(&rules);
    made(&rules, &mut demand, 0, FISH, ROOM);
    demand.begin_building(&rules, 5, 10);
    let both = [fishing(), candidate(1, &[(GRAIN, 100)])];
    assert_eq!(demand.choose(&rules, farm, &both, &[0; 3]), Some(1));
    assert_eq!(demand.choose(&rules, farm, &both[..1], &[0; 3]), Some(0));
    assert!(demand.go_to_whole());
    assert!(demand.provided_need().0 < demand.target_need().0);
    assert_eq!(demand.choose(&rules, farm, &both[..1], &[0; 3]), None);
}

#[test]
fn the_extra_is_the_least_of_the_excess_the_hunger_and_the_months_need() {
    let mut rules = hungry_rules();
    let with = |rules: &Rules, fish: u128, flour: u128| {
        let mut demand = ten(rules);
        made(rules, &mut demand, 0, FISH, fish);
        demand.provide(rules, &vec![(FLOUR, flour)]);
        eaten(rules, &demand)
    };
    // The room holds 876,000 kcal a year. Nobody is hungry; then the year lacks one kcal a day.
    assert_eq!(
        with(&rules, 10 * CATCH, YEAR - 876_000),
        (YEAR, Counted::NOTHING)
    );
    assert_eq!(with(&rules, 10 * CATCH, YEAR - 876_000 - 365).1.kcal, 365);
    // The whole catch in January, whose room holds 74,400 kcal and whose need is 744,000.
    let january = vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    rules.seasons.insert("fish".to_owned(), january.clone());
    assert_eq!(with(&rules, CATCH, YEAR - 74_400 - 365).1.kcal, 31);
    assert_eq!(with(&rules, CATCH, 0).0, 744_000);

    // Two rooms past their fill, of 74,400 and 37,200 kcal: 25,600 and 62,800 are past them.
    let mut rules = rules_of(
        &[
            ("fish", 100, 500_000, [10, 0, 0, 0, 0, 0]),
            ("leaf", 100, 500_000, [0, 0, 0, 0, 0, 7]),
            ("flour", 1, 0, NONE),
        ],
        &[("fish", 100), ("leaf", 50), ("flour", 850)],
    );
    rules.goods[1].tags.clear();
    making(&mut rules, &[("fish", 1), ("leaf", 1)]);
    for id in ["fish", "leaf"] {
        rules.seasons.insert(id.to_owned(), january.clone());
    }
    let mut demand = ten(&rules);
    made(&rules, &mut demand, 0, 0, 1000);
    made(&rules, &mut demand, 1, 1, 1000);
    // January's part of this hunger is 44,200 kcal, half of what is past the rooms.
    let flour = YEAR - 74_400 - 37_200 - 520_420;
    demand.provide(&rules, &vec![(2, flour)]);
    let extra = eaten(&rules, &demand).1;
    assert_eq!(extra.kcal, 44_200);
    // Half of 10,000 mg less 7,440, and half of 7,000 mg less 2,604.
    assert_eq!(extra.nutrients, [1280, 0, 0, 0, 0, 2198]);
}

#[test]
fn fuel_keeps_its_turn_when_the_eaten_fish_covers_food_better() {
    let rules = hungry_rules();
    let farm = &rules.buildings[0];
    let choice = |fuel: u128, candidates: &[Candidate]| {
        let mut demand = ten(&rules);
        demand.need[FUEL] = 100;
        demand.target_need[FUEL] = 100;
        demand.provided_need[FUEL] = fuel;
        made(&rules, &mut demand, 0, FISH, CATCH);
        demand.begin_building(&rules, 5, 5);
        // By the counted food a tenth of the need is covered, by the eaten fish four tenths.
        assert_eq!(demand.unmet_needs(), [FOOD, FUEL]);
        demand.choose(&rules, farm, candidates, &[0; 3])
    };
    let both = [fishing(), candidate(2, &[(TURF, 1)])];
    assert_eq!(choice(20, &both), Some(1));
    assert_eq!(choice(50, &both), Some(0));
    // With no fuel level to give, the hungry come next. With no fishing level, fuel has its turn as before.
    assert_eq!(choice(20, &both[..1]), Some(0));
    assert_eq!(choice(50, &both[1..]), Some(0));
}

#[test]
fn a_raise_before_the_building_leaves_the_hunger_of_one_year() {
    let rules = hungry_rules();
    let farm = &rules.buildings[0];
    let mut demand = ten(&rules);
    made(&rules, &mut demand, 0, FISH, ROOM);
    made(&rules, &mut demand, 1, GRAIN, 2 * STORE);
    demand.raise(&rules);
    demand.begin_building(&rules, 5, 5);
    // Two stores of grain are counted now, more than a year's need, though one year's food is six tenths of it.
    assert_eq!(demand.provided_need().0, 9_636_000);
    assert_eq!(eaten(&rules, &demand).0, 5_256_000);
    assert_eq!(demand.own.as_ref().unwrap().year_kcal, YEAR);
    assert_eq!(demand.choose(&rules, farm, &[fishing()], &[0; 3]), Some(0));
    made(&rules, &mut demand, 0, FISH, CATCH);
    let (year, extra) = eaten(&rules, &demand);
    assert_eq!((year, extra.kcal), (YEAR, 3_504_000));
    assert!(demand.provided_need().0 < demand.own.as_ref().unwrap().kcal);
    assert_eq!(demand.choose(&rules, farm, &[fishing()], &[0; 3]), None);
}

#[test]
fn the_next_building_does_not_see_what_the_hungry_eat() {
    let rules = hungry_rules();
    let farm = &rules.buildings[0];
    let mut demand = ten_ordering(&rules, &[100_000, 0, 0, 0]);
    demand.begin_building(&rules, 5, 10);
    for _ in 0..2 {
        assert_eq!(demand.choose(&rules, farm, &[fishing()], &[0; 3]), Some(0));
        made(&rules, &mut demand, 0, FISH, CATCH);
    }
    assert_eq!(eaten(&rules, &demand).0, 7_008_000);
    assert_eq!(demand.provided_need().0, 876_000);
    demand.begin_building(&rules, 5, 10);
    let own = demand.own.as_ref().unwrap();
    assert_eq!(own.kcal, 876_000 + 3_942_000);
    assert_eq!(own.year_kcal, own.kcal);
    assert_eq!(own.order[FISH], 70_080 + 14_960);
    let both = [fishing(), candidate(1, &[(GRAIN, STORE)])];
    assert_eq!(demand.choose(&rules, farm, &both, &[0; 3]), Some(1));
}

#[test]
fn a_field_that_scores_only_after_a_raise_loses_its_units() {
    let rules = hungry_rules();
    let holding = |grain: u128| {
        let mut demand = ten(&rules);
        made(&rules, &mut demand, 0, FISH, ROOM);
        made(&rules, &mut demand, 1, GRAIN, grain);
        demand.begin_building(&rules, 5, 5);
        demand
    };
    // The grain is over a year's store, and the year's count is six tenths of the need. Working for the whole place, the
    // building raises the needs and the field has room.
    let mut demand = holding(50_000);
    assert_eq!(eaten(&rules, &demand).0, 5_256_000);
    assert!(demand.go_to_whole());
    assert_eq!(filled(&rules, 5, &mut demand), ["grain"]);
    // On its own part it fishes first, and four units hold no field.
    assert_eq!(filled(&rules, 5, &mut holding(50_000)), ["fish"; 5]);
    // While the store is not full the field scores, and goes first.
    assert_eq!(filled(&rules, 5, &mut holding(40_000)), ["grain"]);
}
