//! The same farms with stores that have room for a number of pounds (CK-822).

use crate::dated_alms::StandingRooms;
use crate::{PlaceState, Rules};
use ck_economy::fixtures;
use ck_economy::fixtures::evening_keeping::room::CATCH;
use ck_economy::fixtures::evening_keeping::room::CURER;
use ck_economy::fixtures::evening_keeping::room::cured;
use ck_economy::fixtures::evening_keeping::{farm, method};
use ck_economy::internal::consumption::overflow_routes::Rooms;
use ck_economy_production::fixtures::evening_keeping::room::building_leaves;
use ck_economy_production::fixtures::evening_keeping::room::indoor_rules;

/// Leaves a home's own store room for `units` more cured fish. Iron, which is no food, fills the rest.
pub fn home_leaves(rules: &Rules, place: &mut PlaceState, pop: usize, units: u64) {
    let good = cured(rules);
    let iron = fixtures::good(rules, "wrought_iron");
    let [each, filler] = [good, iron].map(|good| rules.goods[good].volume_ml);
    let room = |place: &PlaceState| StandingRooms { rules, place, good }.home(pop).unwrap();
    place.pops[pop].stock[iron] += (room(place) - units) * each / filler;
    assert_eq!(room(place), units);
}

/// A farm with a curer, whose own store has room for `store` pounds of cured fish and whose owner's home has room for `home`.
pub fn curer(rules: &Rules, store: u64, home: u64) -> PlaceState {
    let mut place = farm(rules, &CURER, 1, &CATCH);
    building_leaves(rules, &mut place, 0, store);
    home_leaves(rules, &mut place, 0, home);
    place
}

/// Another home. It has oats for `days` or so, and room for `room` pounds of cured fish.
pub fn add_home(rules: &Rules, place: &mut PlaceState, kind: &str, oats: u64, room: u64) -> usize {
    let mut pop = place.pops[0].clone();
    pop.id += 100 * place.pops.len() as u64;
    pop.kind = kind.into();
    pop.stock.fill(0);
    pop.stock[fixtures::good(rules, "oats")] = oats;
    for job in &mut pop.employment {
        *job = crate::Employment::default();
    }
    place.pops.push(pop);
    for building in &mut place.buildings {
        building.employment.push(crate::Employment::default());
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.pops.push(vec![0; rules.goods.len()]);
        }
    }
    fixtures::prepare_test_people(place);
    let pop = place.pops.len() - 1;
    home_leaves(rules, place, pop, room);
    pop
}

/// A curer without room that two homes own half and half: the first is full, and the second has room for thirty pounds and is so little
/// short of sixty days of food that it takes alms (`hungry`) only until it has a few pounds more.
pub fn nearly_fed(rules: &Rules, hungry: impl Fn(&PlaceState, usize) -> bool) -> PlaceState {
    let [oats, seaweed, iron] =
        ["oats", "seaweed", "wrought_iron"].map(|id| fixtures::good(rules, id));
    assert_eq!(
        [oats, seaweed].map(|good| rules.goods[good].kcal),
        [40_600, 1000]
    );
    let with = |pounds: u64| {
        let mut place = curer(rules, 0, 0);
        let other = add_home(rules, &mut place, "peasant", 0, 30);
        let stock = &mut place.pops[other].stock;
        (stock[oats], stock[seaweed], stock[iron]) = (pounds / 40, pounds % 40, 0);
        home_leaves(rules, &mut place, other, 30);
        fixtures::own(&mut place, 0, other, 1);
        fixtures::prepare_test_people(&mut place);
        building_leaves(rules, &mut place, 0, 0);
        (place, other)
    };
    let (mut short, mut enough) = (0_u64, 40 * 5000);
    while enough - short > 1 {
        let pounds = short.midpoint(enough);
        let (place, other) = with(pounds);
        if hungry(&place, other) {
            short = pounds;
        } else {
            enough = pounds;
        }
    }
    let (mut place, other) = with(short);
    assert!(short > 0 && hungry(&place, other));
    place.buildings[0].stock[fixtures::good(rules, "sea_salt")] = 100;
    place
}

/// A curer whose farm holds this much fish and salt, and whose owner's home is full.
pub fn full_of_fish(rules: &Rules, fish: u64, salt: u64) -> PlaceState {
    let stock = [("white_fish", fish), ("sea_salt", salt), ("hardwood", 20)];
    let mut place = farm(rules, &CURER, 1, &stock);
    let good = cured(rules);
    let rooms = StandingRooms {
        rules,
        place: &place,
        good,
    };
    let room = rooms.home(0).unwrap();
    place.pops[0].stock[good] += room;
    place
}

/// A curer who makes a pound out of a fish and nothing else, a thousand of them in a day. A fish takes 999 millilitres and a pound cured a
/// thousand. The farm's store holds a hundred litres and is full of a thousand fish. The owner's home has room for 899 pounds.
pub fn a_little_less_each_time() -> (Rules, PlaceState) {
    let mut rules = indoor_rules();
    let [fish, good] = [fixtures::good(&rules, "white_fish"), cured(&rules)];
    rules.goods[fish].volume_ml = 999;
    rules.goods[good].volume_ml = 1000;
    rules.goods[good].pop_limit_milli = 1_000_000_000;
    let curing = method(&rules, "fish_curing");
    let farm_type = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    let curing = &mut farm_type.unwrap().methods[curing];
    curing.containers_per_output.clear();
    let recipe = &mut curing.recipes[0];
    recipe.input = crate::RecipeInput::Good("white_fish".into());
    (recipe.input_units, recipe.input_denominator) = (1, 1);
    recipe.extra_inputs.clear();
    recipe.physical_byproducts.clear();
    recipe.outputs_milli = [("cured_fish".to_owned(), 1000)].into();
    recipe.work_milli = 1;
    let mut place = farm(&rules, &CURER, 1, &[("white_fish", 1000)]);
    home_leaves(&rules, &mut place, 0, 899);
    (rules, place)
}
