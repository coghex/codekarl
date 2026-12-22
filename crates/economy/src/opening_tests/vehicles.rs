//! Opening fleet, vehicle choice and gifts.

use super::*;

/// A noble pop at place `id` over a demesne whose horses are `horses` head, a monk, and a peasant.
fn noble_place(rules: &Rules, id: &str, horses: u64) -> PlaceState {
    let mut place = empty_home(rules, id);
    place.pops[PEASANT].kind = "noble".to_owned();
    let demesne = add_building(rules, &mut place, "demesne", 1);
    let definition = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    let farming = definition
        .methods
        .iter()
        .position(|method| method.resource != "sea")
        .unwrap();
    let species = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "horses")
        .unwrap();
    place.buildings[demesne].method_levels[farming] = 1;
    place.buildings[demesne].herds = vec![0; rules.herd_species.len()];
    place.buildings[demesne].herds[species] = horses;
    place
}

fn fleet_of(state: &EconomyState, place: usize, pop: usize, rules: &Rules) -> Vec<String> {
    state.places[place]
        .trade
        .vehicles
        .iter()
        .filter(|vehicle| vehicle.pop as usize == pop)
        .map(|vehicle| rules.vehicles[vehicle.kind as usize].id.clone())
        .collect()
}

#[test]
fn fleets_follow_the_nobles_horses_the_landing_and_the_island_and_include_their_animals() {
    let mut rules = fixtures::rules();
    rules.expedition.looks = true;
    let horses_max = rules
        .buildings
        .iter()
        .find(|b| b.id == "demesne")
        .unwrap()
        .herds["horses"]
        .maximum;
    assert!(horses_max > 1);
    let mut places = vec![
        noble_place(&rules, "wagon", horses_max),
        noble_place(&rules, "cart", 0),
        noble_place(&rules, "landing", 0),
        noble_place(&rules, "isle", 0),
        empty_home(&rules, "monastery"),
        empty_home(&rules, "isle_monastery"),
        empty_home(&rules, "isle_foreign"),
    ];
    for index in [4, 5, 6] {
        places[index].pops[CLERGY].kind = "clergy".to_owned();
    }
    // Only the Irish build currachs (r47): the island noble and monastery are Irish, the third island's monks are not.
    for index in [3, 5] {
        for pop in &mut places[index].pops {
            "ulaid".clone_into(&mut pop.culture);
        }
    }
    "northumbrian".clone_into(&mut places[6].pops[CLERGY].culture);
    let herds_before: Vec<Vec<u64>> = places
        .iter()
        .flat_map(|p| p.buildings.iter().map(|b| b.herds.clone()))
        .collect();
    let mut state = world(places);
    let handoff = fixtures::no_imports(&rules, &mut state);
    let mut net = Net::default()
        .both("wagon", "cart", 5)
        .both("landing", "monastery", 5);
    net.landings.insert("landing".to_owned());
    net.islands.insert("isle".to_owned());
    net.islands.insert("isle_monastery".to_owned());
    net.islands.insert("isle_foreign".to_owned());
    run_opening(
        &rules,
        &mut state,
        &handoff,
        None,
        start(),
        9,
        &mut net,
        &mut (),
    )
    .unwrap();
    assert_eq!(fleet_of(&state, 0, PEASANT, &rules), ["covered_wagon"]);
    assert_eq!(fleet_of(&state, 1, PEASANT, &rules), ["ox_cart"]);
    assert_eq!(
        fleet_of(&state, 2, PEASANT, &rules),
        ["ox_cart", "simple_barge"],
        "a landing a barge can use"
    );
    assert_eq!(
        fleet_of(&state, 3, PEASANT, &rules),
        ["ox_cart", "currach"],
        "a place on an island with no barge landing"
    );
    assert_eq!(fleet_of(&state, 4, CLERGY, &rules), ["ox_cart"]);
    assert_eq!(
        fleet_of(&state, 5, CLERGY, &rules),
        ["currach"],
        "an island monastery's currach"
    );
    assert_eq!(
        fleet_of(&state, 6, CLERGY, &rules),
        ["ox_cart"],
        "the cart where its culture may not build a currach"
    );
    // The vehicles are free, built (no materials spent) and no herd lost an animal for them.
    assert!(
        state
            .places
            .iter()
            .flat_map(|p| &p.trade.vehicles)
            .all(|v| v.materials.is_none())
    );
    let herds_after: Vec<Vec<u64>> = state
        .places
        .iter()
        .flat_map(|p| p.buildings.iter().map(|b| b.herds.clone()))
        .collect();
    assert_eq!(herds_before, herds_after);
    let numbers: Vec<u64> = state
        .places
        .iter()
        .flat_map(|p| p.trade.vehicles.iter().map(|v| v.number))
        .collect();
    let distinct: BTreeSet<u64> = numbers.iter().copied().collect();
    assert_eq!(
        numbers.len(),
        distinct.len(),
        "each vehicle has its own number"
    );
    assert_eq!(usize::try_from(state.trade.vehicles), Ok(numbers.len()));
}

/// The peasant's vehicles at home.
fn peasants_vehicles(state: &EconomyState) -> Vec<&Vehicle> {
    state.places[0]
        .trade
        .vehicles
        .iter()
        .filter(|vehicle| vehicle.pop as usize == PEASANT)
        .collect()
}

/// Rules in which nobody can carry a trip on foot, so a plan with a vehicle is the only one.
fn needing_a_vehicle(vehicles: &[&str]) -> Rules {
    let mut rules = keeping_trade_rules(vehicles);
    rules.expedition.pack_g = 1_000;
    rules.expedition.pack_ml = 1_000;
    rules
}

#[test]
fn the_opening_uses_a_vehicle_the_trader_owns_before_a_new_one_and_makes_a_job() {
    // The cart the peasant owns is the only kind the rules hold: a trip that pays is made with it and nothing is given.
    let rules = needing_a_vehicle(&["ox_cart"]);
    let mut state = trade_world(&rules, true);
    let handoff = fixtures::no_imports(&rules, &mut state);
    let mut net = Net::default().both("home", "dest", 6);
    let report = run_opening(
        &rules,
        &mut state,
        &handoff,
        None,
        start(),
        5,
        &mut net,
        &mut (),
    )
    .unwrap();
    assert_eq!(report.looks.given, 0);
    assert!(report.looks.jobs >= 1, "the peasant's trip pays");
    assert_eq!(peasants_vehicles(&state).len(), 1);
    // Every trader has looked once; the peasant at the opening's own hour, the idle ones within the timer before the start.
    let peasant = &state.places[0].trade.looks[&u32::try_from(PEASANT).unwrap()];
    // A first look that made a job has last look S, the first tick's hour (the designer's intent), not the hour before it that stages trips.
    assert_eq!(peasant.last, start());
    for (place, slot) in &report.looks.idle {
        let look = state.places[*place].trade.looks[slot];
        assert!(look.last > start() - rules.expedition.look_hours && look.last <= start());
    }
    assert_eq!(
        report.looks.order.len(),
        state.places.iter().map(|p| p.pops.len()).sum::<usize>(),
        "every trader looked once"
    );
}

#[test]
fn a_cart_the_trader_owns_is_used_before_a_cheaper_one_that_would_be_given() {
    // The peasant owns a free ox-cart (the first kind in the shipped data order is the hand cart, a cheaper one to give), has the
    // hardwood to make a hand cart of, and nothing is given: what it owns costs nothing in the ranking.
    let rules = needing_a_vehicle(&["hand_cart", "ox_cart"]);
    let mut state = trade_world(&rules, true);
    let handoff = fixtures::no_imports(&rules, &mut state);
    state.places[0].trade.vehicles[0].kind = u32::try_from(
        rules
            .vehicles
            .iter()
            .position(|v| v.id == "ox_cart")
            .unwrap(),
    )
    .unwrap();
    state.places[0].pops[PEASANT].stock[good(&rules, "hardwood")] += 20;
    let mut net = Net::default().both("home", "dest", 6);
    let report = run_opening(
        &rules,
        &mut state,
        &handoff,
        None,
        start(),
        5,
        &mut net,
        &mut (),
    )
    .unwrap();
    let mine = peasants_vehicles(&state);
    assert_eq!(report.looks.given, 0, "{report:?}");
    assert_eq!(mine.len(), 1);
    assert_eq!(rules.vehicles[mine[0].kind as usize].id, "ox_cart");
    assert!(mine[0].free, "the placed trip has already returned");
    assert!(state.places[0].trade.expeditions.is_empty());
    assert!(
        state.places[0].trade.looks[&u32::try_from(PEASANT).unwrap()]
            .rest
            .is_some()
    );
}

#[test]
fn of_the_kinds_a_place_could_make_the_one_that_costs_least_over_a_year_is_given() {
    // The peasant has the hardwood for a hand cart and an ox-cart and cattle above the standard level; the hand cart costs less.
    let rules = needing_a_vehicle(&["hand_cart", "ox_cart"]);
    let mut state = trade_world(&rules, false);
    let handoff = fixtures::no_imports(&rules, &mut state);
    state.places[0].pops[PEASANT].stock[good(&rules, "hardwood")] += 40;
    let farm = cattle_farm(&rules, &mut state.places[0], 10, &[(PEASANT, 1)]);
    let _ = farm;
    let mut net = Net::default().both("home", "dest", 6);
    let report = run_opening(
        &rules,
        &mut state,
        &handoff,
        None,
        start(),
        5,
        &mut net,
        &mut (),
    )
    .unwrap();
    assert_eq!(report.looks.given, 1, "{report:?}");
    let mine = peasants_vehicles(&state);
    assert_eq!(rules.vehicles[mine[0].kind as usize].id, "hand_cart");
}

#[test]
fn a_vehicle_a_chosen_plan_lacks_is_given_already_built_and_no_input_or_animal_is_spent() {
    let rules = needing_a_vehicle(&["ox_cart", "hand_cart"]);
    let mut state = trade_world(&rules, false);
    let handoff = fixtures::no_imports(&rules, &mut state);
    // The peasant has the hardwood and the cattle above the standard level that a cart is made of; nothing is spent for the gift.
    let hardwood = good(&rules, "hardwood");
    state.places[0].pops[PEASANT].stock[hardwood] += 20;
    let before = state.places[0].pops[PEASANT].stock[hardwood];
    let mut net = Net::default().both("home", "dest", 6);
    let report = run_opening(
        &rules,
        &mut state,
        &handoff,
        None,
        start(),
        5,
        &mut net,
        &mut (),
    )
    .unwrap();
    assert!(report.looks.given >= 1, "{report:?}");
    let vehicles = peasants_vehicles(&state);
    assert_eq!(vehicles.len() as u64, report.looks.given);
    assert!(vehicles.iter().all(|v| v.materials.is_none()));
    // The hardwood is where it was (the trip's own cargo and supplies aside, which are not hardwood).
    assert!(
        state.places[0].pops[PEASANT].stock[hardwood]
            + state.places[0]
                .trade
                .expeditions
                .iter()
                .chain(&[])
                .map(|e| e.supplies[hardwood] + e.cargo[hardwood])
                .sum::<u64>()
            >= before,
        "no hardwood went into the vehicle"
    );
    // This seeded trip has completed before the opening; its gifted vehicle is back and a rest look is pending.
    assert!(vehicles.iter().all(|v| v.free));
    assert!(!report.looks.started.is_empty());
    assert!(state.places[0].trade.expeditions.is_empty());
    assert!(
        state.places[0].trade.looks[&u32::try_from(PEASANT).unwrap()]
            .rest
            .is_some()
    );
}

#[test]
fn a_plan_whose_vehicle_has_no_inputs_at_the_place_is_not_given_one() {
    let rules = needing_a_vehicle(&["ox_cart"]);
    let mut state = trade_world(&rules, false);
    let handoff = fixtures::no_imports(&rules, &mut state);
    let mut net = Net::default().both("home", "dest", 6);
    let report = run_opening(
        &rules,
        &mut state,
        &handoff,
        None,
        start(),
        5,
        &mut net,
        &mut (),
    )
    .unwrap();
    assert_eq!(
        report.looks.given, 0,
        "no hardwood and no cattle at the place"
    );
    assert!(peasants_vehicles(&state).is_empty());
}
