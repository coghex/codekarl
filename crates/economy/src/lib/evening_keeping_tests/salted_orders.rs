//! What a place wants of salted meat is saved with it, and supper goes by it (CK-835).

use super::*;
use crate::contracts::PlaceEstateLocks;

/// The mark of the saved state with the orders in it, as it lies in the bytes.
const MARK: [u8; 4] = 0x434b_3737_u32.to_le_bytes();

/// Two farms with a salter and pork, in a place that wants `orders` pounds and has nine.
fn place(rules: &Rules, orders: u128) -> PlaceState {
    let store = [("pork", 400), ("sea_salt", 100), ("hardwood", 100)];
    let mut place = farm(rules, &[("meat_salting", 1)], 1, &store);
    let second = swap_tests::add_building(rules, &mut place, "farm", 1);
    swap_tests::own(&mut place, second, 0, 1);
    place.buildings[second] = place.buildings[0].clone();
    tests::prepare_test_people(&mut place);
    // The home has salt for its table and its year of wood, so that it leaves the farms' for the barrels.
    for (id, units) in [("sea_salt", 50), ("hardwood", 100_000), ("salted_meat", 9)] {
        place.pops[0].stock[fixtures::good(rules, id)] = units;
    }
    place.salted_meat_orders = orders;
    place
}

/// Everyone lives on oats, and there is room for all that is salted.
fn pork() -> Rules {
    let mut rules = rules("oats", 0);
    let salted = fixtures::good(&rules, "salted_meat");
    rules.goods[salted].stacked_outside = true;
    rules
}

#[test]
fn a_game_saved_at_noon_salts_what_the_place_wants_at_supper() {
    let rules = pork();
    let salted = fixtures::good(&rules, "salted_meat");
    let made = [0, 9, 20, 40, 1000].map(|orders| {
        let mut state = fixtures::world(vec![place(&rules, orders)]);
        until_supper(&rules, &mut state, 6);
        check(&rules, &state, 6).unwrap();
        let mut saved = reloaded(&rules, &state);
        assert_eq!(saved.places[0].salted_meat_orders, orders);
        let evening = supper(&rules, &mut state, 6);
        assert_eq!(supper(&rules, &mut saved, 6), evening);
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
    let salted = fixtures::good(&rules, "salted_meat");
    let mut state = fixtures::world(vec![place(&rules, 20)]);
    until_supper(&rules, &mut state, 6);
    let mut control = state.clone();
    let rows = supper(&rules, &mut control, 6);
    let count = &mut state.places[0].counters.current.produced[salted];
    let count = std::mem::replace(count, u64::MAX);
    let before = state.clone();
    run_supper(&rules, &mut state, at(6, 18), &BTreeMap::new()).unwrap_err();
    assert_eq!(state, before);
    state.places[0].counters.current.produced[salted] = count;
    assert_eq!(supper(&rules, &mut state, 6), rows);
    assert_eq!(state.to_bytes().unwrap(), control.to_bytes().unwrap());
}

#[test]
fn the_orders_are_part_of_the_saved_state() {
    let rules = pork();
    let bytes = [0, 1428, u128::MAX].map(|orders| {
        let state = fixtures::world(vec![place(&rules, orders)]);
        let bytes = state.to_bytes().unwrap();
        let loaded = EconomyState::from_bytes(&bytes).unwrap();
        assert_eq!(loaded.places[0].salted_meat_orders, orders);
        assert_eq!(loaded.to_bytes().unwrap(), bytes);
        bytes
    });
    // The digest of a trace is taken of these bytes.
    assert!(bytes[0] != bytes[1] && bytes[1] != bytes[2]);
    // A state of the schema before is refused.
    let mut old = bytes[1].clone();
    let at = old.windows(4).position(|part| part == MARK).unwrap();
    old[at] ^= 1;
    EconomyState::from_bytes(&old).unwrap_err();
}

#[test]
fn a_salter_beside_a_butcher_is_slowed_once_and_both_do_their_own_work() {
    let rules = pork();
    let salted = fixtures::good(&rules, "salted_meat");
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
        let mut place = farm(&rules, &levels, hands, &store);
        for (id, units) in [("sea_salt", 50), ("hardwood", 100_000)] {
            place.pops[0].stock[fixtures::good(&rules, id)] = units;
        }
        place.salted_meat_orders = 1000;
        if cuts {
            let carcass = crate::WorkInHand {
                species: "cattle".into(),
                work_milli: 10_000,
                outputs_milli: BTreeMap::from([("hides".into(), 10_000)]),
                ..Default::default()
            };
            let cutting = &mut place.buildings[0].recipe_state.work_in_hand;
            cutting.insert("butchering".into(), carcass);
        }
        let mut state = fixtures::world(vec![place]);
        until_supper(&rules, &mut state, 6);
        supper(&rules, &mut state, 6);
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
    let salted = fixtures::good(&rules, "salted_meat");
    let mut place = place(&rules, 0);
    // Less than the salters can make in a day, and less than the homes would eat.
    place.pops[0].stock[salted] = 40;
    // The place has all that it wants until its homes sit down.
    let farms = place.buildings.iter().map(|farm| farm.stock[salted]);
    place.salted_meat_orders = u128::from(40 + farms.sum::<u64>());
    let mut state = fixtures::world(vec![place]);
    until_supper(&rules, &mut state, 6);
    let wanted = |state: &EconomyState| {
        let place = &state.places[0];
        let locks = PlaceEstateLocks::before_parts(place, &state.contracts).unwrap();
        let room = crate::salting::room(&rules, place, place.salted_meat_orders, &locks, 0);
        room.unwrap().unwrap()
    };
    assert_eq!(wanted(&state), 0_u64.into());
    supper(&rules, &mut state, 6);
    let farms = &state.places[0].buildings;
    let made = [0, 1].map(|farm| farms[farm].current_made.get(salted).copied().unwrap_or(0));
    assert_eq!(made, [25, 15]);
    // Nothing is left to salt but what could not be weighed out.
    let short = ck_sim::exact_ratio::ExactRatio::from_unsigned(1, 100);
    assert!(wanted(&state) < short, "{made:?} {:?}", wanted(&state));
}
