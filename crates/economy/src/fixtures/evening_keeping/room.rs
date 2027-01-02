//! The same farms with stores that have room for a number of pounds (CK-822).

pub use super::farm;
use super::method;
use crate::{
    PlaceState, Rooms, Rules, fixtures,
    overflow_routes::StandingRooms,
    population::Sex,
    stock_receipts::{own_store_room, receipt_room},
};

pub const CURER: [(&str, u32); 1] = [("fish_curing", 1)];

pub const CATCH: [(&str, u64); 3] = [("white_fish", 91), ("sea_salt", 10), ("hardwood", 20)];

/// The rules of the evening cases. What the recipes use up lies outside the store, so that no room comes free as it goes.
pub fn rules(raw: &str, a_year: u64) -> Rules {
    let mut rules = super::rules(raw, a_year);
    for id in ["white_fish", "cow_milk", "sea_salt", "hardwood"] {
        let good = fixtures::good(&rules, id);
        rules.goods[good].stacked_outside = true;
    }
    rules
}

/// The kept food whose room the cases count.
pub fn cured(rules: &Rules) -> usize {
    fixtures::good(rules, "cured_fish")
}

/// Leaves a home's own store room for `units` more cured fish. Iron, which is no food, fills the rest.
pub fn home_leaves(rules: &Rules, place: &mut PlaceState, pop: usize, units: u64) {
    let good = cured(rules);
    let iron = fixtures::good(rules, "wrought_iron");
    let [each, filler] = [good, iron].map(|good| rules.goods[good].volume_ml);
    let room = |place: &PlaceState| StandingRooms { rules, place, good }.home(pop).unwrap();
    place.pops[pop].stock[iron] += (room(place) - units) * each / filler;
    assert_eq!(room(place), units);
}

/// Leaves a building's store room for `units` more cured fish, its own make or from outside.
pub fn building_leaves(rules: &Rules, place: &mut PlaceState, index: usize, units: u64) {
    let good = cured(rules);
    let building = &place.buildings[index];
    let room = if building.kind == "barn" || building.kind == "granary" {
        receipt_room(rules, building, good).unwrap()
    } else {
        own_store_room(rules, building, good).unwrap()
    };
    place.buildings[index].stock[good] += room - units;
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

/// A barn or granary of the first home's, with room for `room` pounds of cured fish if it has a keeper.
pub fn add_store(
    rules: &Rules,
    place: &mut PlaceState,
    kind: &str,
    staffed: bool,
    room: u64,
) -> usize {
    let index = fixtures::add_building(rules, place, kind, 1);
    let building = &mut place.buildings[index];
    building.heir = Some(0);
    building.storage = Some(crate::StorageIdentity {
        owner_type: "peasant".into(),
    });
    if staffed {
        assert!(building.employment[0].add_sex_job("keepers", Sex::Man, 1));
    }
    if room > 0 {
        building_leaves(rules, place, index, room);
    }
    index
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

/// Rules under which the fish and the salt lie in the store, a pound of fish in a litre, and the wood outside. The farm of
/// [`full_of_fish`] keeps no more than four pounds of cured fish.
pub fn indoor_rules() -> Rules {
    let mut rules = super::rules("oats", 0);
    let wood = fixtures::good(&rules, "hardwood");
    rules.goods[wood].stacked_outside = true;
    let volume = |id| rules.goods[fixtures::good(&rules, id)].volume_ml;
    assert_eq!(
        ["white_fish", "sea_salt", "cured_fish"].map(volume),
        [1000, 400, 600]
    );
    let good = cured(&rules);
    let empty = farm(&rules, &CURER, 1, &[]);
    let room = |rules: &Rules| own_store_room(rules, &empty.buildings[0], good).unwrap();
    let (mut low, mut high) = (0, rules.goods[good].pop_limit_milli);
    while high - low > 1 {
        let limit = low.midpoint(high);
        rules.goods[good].pop_limit_milli = limit;
        if room(&rules) < 4 {
            low = limit;
        } else {
            high = limit;
        }
    }
    rules.goods[good].pop_limit_milli = high;
    assert_eq!(room(&rules), 4);
    rules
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

/// Farms whose stores hold a hundred litres: their fish and salt, and what a day of work leaves, as pounds cured, fish and salt.
pub const FULL_STORES: [([u64; 2], [u64; 3]); 3] = [
    // Four pounds are the most that the farm keeps. They take eleven fish and a pound of salt.
    ([96, 10], [4, 85, 9]),
    // The eleven litres of the fish make room for 2.4, past the 8.6 that the store has too many.
    ([103, 14], [4, 92, 13]),
    // With nine litres too many they do not, and those of the salt do not count.
    ([105, 10], [0, 105, 10]),
];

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

/// What [`a_little_less_each_time`] comes to: the pounds cured, the fish left, and how often the batch was planned again. Each plan finds
/// room for one pound less than it makes. After four of them the fish that it opens no longer count.
pub const FIVE_PLANS: ([u64; 2], usize) = ([899, 101], 5);
