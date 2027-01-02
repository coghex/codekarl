//! What was eaten early counts at the next pass of spoilage, and only there (CK-832).

use super::{super::spoil_place, *};
use crate::{
    EconomyState, PlaceState, Rules, contracts::ContractBook, fixtures, swap_tests,
    workers_part::FoodPart,
};

const AGE: u128 = 375_000;

/// A place with a farm that holds ten pounds of fish, which lose four a night, and three of which are the workers'.
fn farm() -> (Rules, PlaceState, usize) {
    let mut rules = fixtures::shipped();
    let fish = fixtures::good(&rules, "white_fish");
    rules.goods[fish].spoil_ppm = 400_000;
    for kind in &mut rules.buildings {
        kind.spoil_pm.goods.clear();
        kind.spoil_pm.classes.clear();
        kind.spoil_pm.default_pm = 1000;
    }
    let mut place = fixtures::place(&rules, 1);
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.stock[fish] = 10;
    let key = u32::try_from(fish).unwrap();
    building.recipe_state.stock_spoilage.set(key, AGE);
    let part = FoodPart {
        units: 3,
        counts: 3,
        carry: 0,
    };
    building.workers_part.foods.insert(key, part);
    (rules, place, fish)
}

/// The hungry eat `units` of the fish.
fn opens(place: &mut PlaceState, fish: usize, units: u64) {
    let key = u32::try_from(fish).unwrap();
    let building = &mut place.buildings[0];
    let recipe = &mut building.recipe_state;
    let age = recipe.stock_spoilage.get(key);
    let gone = crate::spoilage::moved_remainder(building.stock[fish], age, units).unwrap();
    recipe.stock_spoilage.set(key, age - gone);
    recipe.eaten_early.add(key, units, gone).unwrap();
    building.stock[fish] -= units;
}

fn saved(rules: &Rules, place: PlaceState) -> PlaceState {
    let state = fixtures::world(vec![place]);
    let bytes = state.to_bytes().unwrap();
    let mut loaded = EconomyState::from_bytes(&bytes).unwrap();
    assert_eq!(loaded.to_bytes().unwrap(), bytes);
    let (before, after) = (&state.places[0].buildings, &loaded.places[0].buildings);
    assert_eq!(
        before[0].recipe_state.eaten_early,
        after[0].recipe_state.eaten_early
    );
    let definition = rules.buildings.iter().find(|kind| kind.id == "farm");
    crate::check_recipe_state(rules, definition.unwrap(), &after[0], "farm").unwrap();
    loaded.places.remove(0)
}

/// One pass of spoilage. Returns what it took of the fish.
fn night(rules: &Rules, place: &mut PlaceState, fish: usize) -> u64 {
    let lost = spoil_place(rules, place, &mut ContractBook::default()).unwrap();
    assert!(place.buildings[0].recipe_state.eaten_early.is_empty());
    lost.measured[fish]
}

/// The fish in the farm, its age, and the workers' part of it.
fn holds(place: &PlaceState, fish: usize) -> (u64, u128, u64) {
    let key = u32::try_from(fish).unwrap();
    let farm = &place.buildings[0];
    let age = farm.recipe_state.stock_spoilage.get(key);
    (farm.stock[fish], age, farm.workers_part.foods[&key].units)
}

#[test]
fn owners_and_workers_have_as_much_as_if_nobody_had_eaten_early() {
    let mut second = Vec::new();
    for units in [0, 2, 4] {
        let (rules, mut place, fish) = farm();
        assert_eq!(
            coming_loss(
                &rules,
                &place.buildings[0],
                farm_kind(&rules),
                fish,
                &crate::LiveCaps
            ),
            Some(4)
        );
        opens(&mut place, fish, units);
        if units == 2 {
            let early = place.buildings[0]
                .recipe_state
                .eaten_early
                .get(u32::try_from(fish).unwrap());
            assert_eq!((early.units, early.age), (2, 75_000));
        }
        let mut place = saved(&rules, place);
        assert_eq!(night(&rules, &mut place, fish), 4 - units);
        // The part loses three times four tenths, a whole unit.
        assert_eq!(holds(&place, fish), (6, AGE, 2), "{units} eaten");
        night(&rules, &mut place, fish);
        second.push(holds(&place, fish));
    }
    assert!(second.iter().all(|night| *night == second[0]));
}

fn farm_kind(rules: &Rules) -> &crate::BuildingType {
    rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap()
}

#[test]
fn a_store_that_was_sold_down_has_no_credit_for_a_later_night() {
    let (rules, mut place, fish) = farm();
    let key = u32::try_from(fish).unwrap();
    opens(&mut place, fish, 4);
    // Five of the six that are left are sold, with their age.
    let building = &mut place.buildings[0];
    let age = building.recipe_state.stock_spoilage.get(key);
    let sold = crate::spoilage::moved_remainder(6, age, 5).unwrap();
    building.recipe_state.stock_spoilage.set(key, age - sold);
    building.stock[fish] = 1;
    building.workers_part.clip(key, 1);
    // Five units lose two, and four were eaten: nothing more goes, and no age is left.
    assert_eq!(night(&rules, &mut place, fish), 0);
    assert_eq!(holds(&place, fish), (1, 0, 1));
    // New fish loses its whole share the next night.
    place.buildings[0].stock[fish] = 11;
    assert_eq!(night(&rules, &mut place, fish), 4);

    // An empty store forgets it too.
    opens(&mut place, fish, 2);
    let building = &mut place.buildings[0];
    building.stock[fish] = 0;
    building.recipe_state.stock_spoilage.set(key, 0);
    building.workers_part.clip(key, 0);
    assert_eq!(night(&rules, &mut place, fish), 0);
    assert_eq!(holds(&place, fish), (0, 0, 0));
}

#[test]
fn a_saved_count_is_of_fresh_food_with_units_and_a_possible_age() {
    let (rules, _, fish) = farm();
    let key = u32::try_from(fish).unwrap();
    let count = |good: usize, units, age| {
        let mut early = EatenEarly::default();
        early.add(u32::try_from(good).unwrap(), units, age).unwrap();
        early
    };
    assert!(valid(&count(fish, 2, 0), &rules.goods));
    assert!(valid(&count(fish, 2, 3_000_000), &rules.goods));
    assert!(!valid(&count(fish, 2, 3_000_001), &rules.goods));
    for good in [fixtures::good(&rules, "oats"), rules.goods.len()] {
        assert!(!valid(&count(good, 2, 0), &rules.goods));
    }
    // A row twice, and a row without units.
    for rows in [vec![(key, 1_u64), (key, 1)], vec![(key, 0)]] {
        let mut bytes = Vec::new();
        encode_length(rows.len(), &mut bytes).unwrap();
        for (good, units) in rows {
            good.encode(&mut bytes).unwrap();
            units.encode(&mut bytes).unwrap();
            0_u128.encode(&mut bytes).unwrap();
        }
        assert!(EatenEarly::decode(&mut Reader::new(&bytes)).is_err());
    }
}
