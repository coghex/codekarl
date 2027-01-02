//! Whole-day salted-meat keeping tests (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use super::evening_keeping as ek;
use super::*;

/// Two farms with a salter and pork, in a place that wants `orders` pounds and has nine.
fn place(rules: &Rules, orders: u128) -> PlaceState {
    let store = [("pork", 400), ("sea_salt", 100), ("hardwood", 100)];
    let mut place = ek::farm(rules, &[("meat_salting", 1)], 1, &store);
    let second = add_building(rules, &mut place, "farm", 1);
    own(&mut place, second, 0, 1);
    place.buildings[second] = place.buildings[0].clone();
    prepare_test_people(&mut place);
    // The home has salt for its table and its year of wood, so that it leaves the farms' for the barrels.
    for (id, units) in [("sea_salt", 50), ("hardwood", 100_000), ("salted_meat", 9)] {
        place.pops[0].stock[good(rules, id)] = units;
    }
    place.salted_meat_orders = orders;
    place
}

/// Everyone lives on oats, and there is room for all that is salted.
fn pork() -> Rules {
    let mut rules = ek::rules("oats", 0);
    let salted = good(&rules, "salted_meat");
    rules.goods[salted].stacked_outside = true;
    rules
}

#[test]
fn a_game_saved_at_noon_salts_what_the_place_wants_at_supper() {
    let rules = pork();
    let salted = good(&rules, "salted_meat");
    let made = [0, 9, 20, 40, 1000].map(|orders| {
        let mut state = world(vec![place(&rules, orders)]);
        ek::until_supper(&rules, &mut state, 6);
        ek::check(&rules, &state, 6).unwrap();
        let mut saved = ek::reloaded(&rules, &state);
        assert_eq!(saved.places[0].salted_meat_orders, orders);
        let evening = ek::supper(&rules, &mut state, 6);
        assert_eq!(ek::supper(&rules, &mut saved, 6), evening);
        assert_eq!(saved.to_bytes().unwrap(), state.to_bytes().unwrap());
        // Neither the evening nor its save changes what is wanted.
        assert_eq!(state.places[0].salted_meat_orders, orders);
        let farms = &state.places[0].buildings;
        let made = [0, 1].map(|farm| farms[farm].current_made.get(salted).copied().unwrap_or(0));
        let entered = evening[2].entered.get("production");
        assert_eq!(entered.map_or(0, |all| all[salted]), made[0] + made[1]);
        made
    });
    // Without iron tools a salter's day is 25 pounds. The second gets what the first leaves of the room.
    assert_eq!(made, [[0, 0], [0, 0], [11, 0], [25, 6], [25, 25]]);
}

#[test]
fn a_supper_that_fails_leaves_the_orders_and_its_repeat_salts_the_same() {
    let rules = pork();
    let salted = good(&rules, "salted_meat");
    let mut state = world(vec![place(&rules, 20)]);
    ek::until_supper(&rules, &mut state, 6);
    let mut control = state.clone();
    let rows = ek::supper(&rules, &mut control, 6);
    let count = &mut state.places[0].counters.current.produced[salted];
    let count = std::mem::replace(count, u64::MAX);
    let before = state.clone();
    run_supper(&rules, &mut state, ek::at(6, 18), &BTreeMap::new()).unwrap_err();
    assert_eq!(state, before);
    state.places[0].counters.current.produced[salted] = count;
    assert_eq!(ek::supper(&rules, &mut state, 6), rows);
    assert_eq!(state.to_bytes().unwrap(), control.to_bytes().unwrap());
}

#[test]
fn a_salter_beside_a_butcher_is_slowed_once_and_both_do_their_own_work() {
    let rules = pork();
    let salted = good(&rules, "salted_meat");
    // The pounds salted in a day, and the thousandths of a day's cutting done of the ten days that a carcass takes.
    let day = |salts: bool, cuts: bool, iron: u64| {
        let store = [
            ("pork", 400),
            ("sea_salt", 100),
            ("hardwood", 100),
            ("iron_tools", iron),
        ];
        let levels = [
            ("meat_salting", u32::from(salts)),
            ("butchering", u32::from(cuts)),
        ];
        // A salter works alone, and butchers work in pairs.
        let hands = u64::from(salts) + 2 * u64::from(cuts);
        let mut place = ek::farm(&rules, &levels, hands, &store);
        for (id, units) in [("sea_salt", 50), ("hardwood", 100_000)] {
            place.pops[0].stock[good(&rules, id)] = units;
        }
        place.salted_meat_orders = 1000;
        if cuts {
            let carcass = WorkInHand {
                species: "cattle".into(),
                work_milli: 10_000,
                outputs_milli: BTreeMap::from([("hides".into(), 10_000)]),
                ..Default::default()
            };
            let cutting = &mut place.buildings[0].recipe_state.work_in_hand;
            cutting.insert("butchering".into(), carcass);
        }
        let mut state = world(vec![place]);
        ek::until_supper(&rules, &mut state, 6);
        ek::supper(&rules, &mut state, 6);
        let farm = &state.places[0].buildings[0];
        let made = farm.current_made.get(salted).copied().unwrap_or(0);
        let carcass = farm.recipe_state.work_in_hand.get("butchering");
        let cut = carcass.map_or(0, |carcass| 10_000 - carcass.work_milli);
        (made, cut)
    };
    for (iron, pounds, cut) in [(100, 50, 2000), (0, 25, 1000)] {
        assert_eq!(day(true, false, iron), (pounds, 0), "{iron}");
        assert_eq!(day(false, true, iron), (0, cut), "{iron}");
        assert_eq!(day(true, true, iron), (pounds, cut), "{iron}");
    }
}

#[test]
fn what_the_homes_eat_at_supper_is_salted_again_the_same_evening() {
    let mut rules = pork();
    for diet in rules.diet_profiles.values_mut() {
        *diet = BTreeMap::from([("oats".into(), 500), ("salted_meat".into(), 500)]);
    }
    let salted = good(&rules, "salted_meat");
    let mut place = place(&rules, 0);
    // Less than the salters can make in a day, and less than the homes would eat.
    place.pops[0].stock[salted] = 40;
    // The place has all that it wants until its homes sit down.
    let farms = place.buildings.iter().map(|farm| farm.stock[salted]);
    place.salted_meat_orders = u128::from(40 + farms.sum::<u64>());
    let mut state = world(vec![place]);
    ek::until_supper(&rules, &mut state, 6);
    let wanted = |state: &EconomyState| {
        let place = &state.places[0];
        let locks = contracts::PlaceEstateLocks::before_parts(place, &state.contracts).unwrap();
        let room = ck_economy_production::internal::testing::salting_room(
            &rules,
            place,
            place.salted_meat_orders,
            &locks,
            0,
        );
        room.unwrap().unwrap()
    };
    assert_eq!(wanted(&state), 0_u64.into());
    ek::supper(&rules, &mut state, 6);
    let farms = &state.places[0].buildings;
    let made = [0, 1].map(|farm| farms[farm].current_made.get(salted).copied().unwrap_or(0));
    assert_eq!(made, [25, 15]);
    // Nothing is left to salt but what could not be weighed out.
    let short = ck_sim::exact_ratio::ExactRatio::from_unsigned(1, 100);
    assert!(wanted(&state) < short, "{made:?} {:?}", wanted(&state));
}
