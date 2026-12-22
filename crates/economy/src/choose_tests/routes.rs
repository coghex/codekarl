//! Vehicle selection and usual routes across land and water.

use super::*;

#[test]
fn a_plan_on_foot_is_chosen_over_a_cart_when_it_costs_less_to_run() {
    let mut rules = rules();
    // The case is about what the trip costs, not the limit: a peasant's limit here is the 168 hours it was written for.
    rules
        .expedition
        .limit_hours
        .insert("peasant".to_owned(), 168);
    // The cart takes four people and eats for them all; a few on foot do the same trade for less food.
    for vehicle in &mut rules.vehicles {
        vehicle.crew_full = 4;
        vehicle.crew_fewest = 4;
    }
    let mut home = home_place(&rules, "home", 40, 40);
    // Barley is dearer than oats for its hunger, so the supplies are oats.
    set_price(&rules, &mut home, "barley", 2);
    let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
    // A trip of some days, so that the food counts whole units of oats (1,800 hundredths each).
    let mut ways = Table::default().both("home", "dest", vec![fixed(60)], vec![fixed(60)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    let plan = plan_of(&state);
    assert!(plan.vehicles.is_empty(), "on foot, not the cart");
    assert!(
        plan.people.iter().map(|(_, count)| count).sum::<u64>() < 4,
        "fewer mouths than the cart's four"
    );
}

#[test]
fn of_two_free_carts_of_one_kind_the_lower_numbered_is_used() {
    let rules = rules();
    let go = |numbers: [u64; 2]| {
        let mut home = home_place(&rules, "home", 40, 40);
        home.trade.vehicles.clear();
        for number in numbers {
            home.trade.vehicles.push(Vehicle {
                number,
                kind: 0,
                pop: peasant(),
                free: true,
                materials: None,
            });
        }
        let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
        state.trade.vehicles = 2;
        let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
        look(&rules, &mut state, &mut ways, at(10, 2));
        plan_of(&state).vehicles.clone()
    };
    assert_eq!(go([1, 2]), vec![1]);
    assert_eq!(
        go([2, 1]),
        vec![1],
        "whatever order the vehicles are listed in"
    );
}

#[test]
fn a_boat_alone_is_a_plan_when_the_way_has_no_land_leg_and_the_party_says_so() {
    let rules = rules_with(&["simple_barge"]);
    let mut state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let mut ways = Table::default().both("home", "dest", vec![water(6)], vec![water(6)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    let plan = plan_of(&state);
    assert_eq!(plan.vehicles, vec![1], "the barge");
    assert!(plan.out.iter().all(|leg| leg.mode == Mode::Water));
    assert!(
        ways.parties.contains(&("barge".to_owned(), true)),
        "the way was asked for the boat-only party: {:?}",
        ways.parties
    );
}

#[test]
fn the_ways_out_and_home_are_the_usual_route_of_their_kind_whatever_the_load_they_carry() {
    // A hand cart carries cargo out and fish back: heavy one way, light the other, so the two loads give different paces. The network is
    // asked only for the kind (CK-465): the same on land for both ways, so the route cannot follow the load, and each way's hours are the
    // route's at the pace of its own load.
    let rules = rules_with(&["hand_cart"]);
    let mut state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let mut ways = Table::default().both("home", "dest", vec![paced(10)], vec![paced(10)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    let plan = plan_of(&state);
    assert_eq!(plan.vehicles, vec![1]);
    let asked: Vec<_> = ways
        .asked
        .iter()
        .zip(&ways.directions)
        .filter(|(asked, _)| asked.0 == "home")
        .collect();
    assert!(
        asked.iter().any(|(_, way)| **way == Way::Out)
            && asked.iter().any(|(_, way)| **way == Way::Back)
    );
    assert!(
        asked.iter().all(|(asked, _)| asked.2 == Modes::LAND),
        "a cart on land is asked for its usual route on land, whatever the load"
    );
    // The two loads do give different paces, so the same route takes a different time each way.
    assert_eq!(plan.out, plan.back, "the same route both ways");
    assert_ne!(
        way_hours(&rules, &state, plan, &plan.out, &plan.cargo),
        way_hours(&rules, &state, plan, &plan.back, &plan.wanted),
        "the loads differ, so the hours of the one route do"
    );
}

/// A land leg of `work` hours at walking pace.
fn land_work(work: u64) -> Leg {
    paced(work)
}

/// A water leg of `work` hours at walking pace.
fn water_work(work: u64) -> Leg {
    Leg {
        mode: Mode::Water,
        ..paced(work)
    }
}

#[test]
fn a_party_on_land_and_water_is_given_the_usual_route_and_not_the_one_that_is_quickest_at_the_paces_of_its_load()
 {
    // A wagon, slower on land than the currach is on water, carrying the currach over the land. Two ways, both land then water: one mostly on
    // land, one mostly on the water. At walking pace on every leg (the usual route, CK-465) the first is the shorter (41 against 49 hours);
    // at the paces each leg is really travelled at the second would be the quicker by far, and the only one that gets the round trip under
    // the peasant's 168 hours. Before CK-465 the search followed the load's paces and chose it. The route no longer depends on the load, so
    // the trip is made on the first and is over the limit: refused, and the second is never given.
    let mut rules = rules_with(&["covered_wagon", "currach"]);
    // The case is about paces, not the limit: a peasant's limit here is the 168 hours it was written for.
    rules
        .expedition
        .limit_hours
        .insert("peasant".to_owned(), 168);
    // A slow wagon (the only land vehicle with room for the currach), and light barley, so what it carries is not what limits the trade.
    rules.vehicles[0].land_pace_pm = Some(500);
    // Each carries the other: the currach rides in the wagon on land and the wagon, made smaller, rides in the currach on water.
    rules.vehicles[0].carried_ml = Some(2_000_000);
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 500;
        }
    }
    let mut home = home_place(&rules, "home", 40, 40);
    home.trade.vehicles.push(Vehicle {
        number: 2,
        kind: 1,
        pop: peasant(),
        free: true,
        materials: None,
    });
    let mostly_land = vec![land_work(40), water_work(1)];
    let mostly_water = vec![land_work(1), water_work(48)];
    let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
    let mut ways = Table::default().either(
        "home",
        "dest",
        vec![mostly_land.clone(), mostly_water.clone()],
    );
    look(&rules, &mut state, &mut ways, at(10, 2));
    // The case's set-up: at walking pace on every leg the mostly-land way is the quicker, so it is the usual route; at the real paces it is
    // over the limit and the mostly-water way is inside it.
    let usual = Paces::uniform(1000);
    assert!(
        at_paces(&mostly_land, usual) < at_paces(&mostly_water, usual),
        "at walking pace on every leg the mostly-land way is the quicker"
    );
    assert!(
        the_job(&state, 0).is_none(),
        "the usual route is the mostly-land way, which the slow wagon takes over the limit: {:?}",
        the_job(&state, 0)
    );
    assert!(
        ways.asked
            .iter()
            .any(|(home, _, modes)| home == "home" && *modes == Modes::BOTH),
        "the wagon and the currach were asked for on both modes: {:?}",
        ways.asked
    );
}

/// The refusal case's rules: the wagon and the currach each carry the other (the currach rides in the wagon on land, the wagon, made
/// smaller, in the currach on water). With `fills` the wagon takes all of the currach's space, so the pair makes the water leg bare and no
/// provisions fit beside it; without, the wagon leaves room for them.
fn wagon_and_currach(fills: bool) -> Rules {
    let mut rules = rules_with(&["covered_wagon", "currach"]);
    rules.vehicles[0].carried_g = Some(rules.vehicles[1].carries_g.min(700_000));
    rules.vehicles[0].carried_ml = Some(if fills {
        rules.vehicles[1].carries_ml
    } else {
        rules.vehicles[1].carries_ml - 1_000_000
    });
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 500;
        }
    }
    rules
}

/// A trader holding the wagon (number 1) and the currach (number 2), with a destination.
fn wagon_and_currach_world(rules: &Rules) -> EconomyState {
    let mut home = home_place(rules, "home", 40, 40);
    home.trade.vehicles.push(Vehicle {
        number: 2,
        kind: 1,
        pop: peasant(),
        free: true,
        materials: None,
    });
    world(vec![home, dest_place(rules, "dest", 100, 100)])
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One case: the isolated pair, its control, the chosen all-land pair and the carrying facts."
)]
fn a_mixed_pair_that_fits_bare_and_not_with_its_supplies_is_refused_and_the_all_land_pair_takes_the_dry_way()
 {
    // CK-465 rule 3, reviews 1 and 2. Only the shapes that carry the currach are given ways (`only_with_a_boat`), so the wagon alone is no
    // competitor: the plans worked are the pair's. Home and the destination are joined by a mixed way (land, then water), the quicker at
    // walking pace, which is the usual route of the pair allowed both modes, and by a dry way, which is the usual route of the same pair
    // wholly on land.
    //   The pair allowed both modes needs its crew on the water leg (the currach's, the most any leg needs): it makes that leg bare, and once the
    // supplies for the trip come aboard (`settle`'s next pass, after the bare timing) the wagon, filling the currach, leaves them no room, so
    // the shape is refused there. It is not moved to the dry way: with only the mixed way given, no plan is made at all. The pair wholly on
    // land is a shape of its own with the dry way as its usual route, and it is the plan chosen, on the legs its last timing used.
    let rules = wagon_and_currach(true);
    let mixed = vec![land_work(2), water_work(2)];
    let dry = vec![land_work(10)];
    let usual = Paces::uniform(1000);
    assert!(
        at_paces(&mixed, usual) < at_paces(&dry, usual),
        "the mixed way is the quicker at walking pace on both modes"
    );
    assert_eq!(at_paces(&mixed, Modes::LAND.usual_paces()), None);
    let table = |options: Vec<Vec<Leg>>| {
        Table {
            only_with_a_boat: true,
            ..Table::default()
        }
        .either("home", "dest", options)
    };
    let run = |rules: &Rules, options: Vec<Vec<Leg>>| {
        let mut state = wagon_and_currach_world(rules);
        let mut ways = table(options);
        let report = look(rules, &mut state, &mut ways, at(10, 13));
        let plan = the_job(&state, 0).cloned();
        (report, plan, ways)
    };
    // Isolated: with only the mixed way given the pair is tried on both modes and refused, and no other shape has a way.
    let (alone, none, ways) = run(&rules, vec![mixed.clone()]);
    assert!(none.is_none(), "no trip is made over the mixed way alone");
    assert_eq!(alone.plans, 0, "no plan is worked in full");
    assert!(
        alone.refused > 0,
        "the pair was tried and refused: {alone:?}"
    );
    assert!(
        ways.asked
            .iter()
            .zip(&ways.parties)
            .any(|((_, _, modes), (profile, boat_only))| {
                profile == "currach" && !boat_only && *modes == Modes::BOTH
            }),
        "the shape allowed both modes was tried: {:?}",
        ways.asked
    );
    // The control: the same trader and way with room left beside the wagon makes the trip over the mixed way, so it is the carrying fit
    // with the supplies aboard that refuses it.
    let roomy = wagon_and_currach(false);
    let (with_room, plan, _) = run(&roomy, vec![mixed.clone()]);
    assert!(with_room.plans > 0, "the pair with room left is worked");
    assert_eq!(
        plan.expect("a trip over the mixed way").out,
        mixed,
        "and it takes the mixed way"
    );
    // With both ways given the plan chosen is the pair wholly on land, by the dry way out and back: its last timing's legs.
    let (case, plan, _) = run(&rules, vec![mixed.clone(), dry.clone()]);
    let plan = plan.expect("a trip is made, the pair wholly on land");
    assert_eq!(
        plan.vehicles,
        vec![1, 2],
        "the wagon carrying the currach, not the wagon alone"
    );
    assert_eq!(
        plan.out, dry,
        "the dry way out is the route the last timing used"
    );
    assert_eq!(plan.back, dry, "and the dry way back");
    assert!(case.plans > alone.plans, "the all-land pair is worked");
    // With room left beside the wagon the same two ways give the mixed one, the quicker: it is only the fit with the supplies that sent
    // the pair to the dry way.
    let (_, roomy_plan, _) = run(&roomy, vec![mixed.clone(), dry.clone()]);
    assert_eq!(
        roomy_plan.expect("a trip with room left").out,
        mixed,
        "the pair with room left takes the quicker mixed way"
    );
    // The facts on the pair and the crews of the mixed shape (the currach's fewest and full crews), with the supplies the plan chosen
    // carries: bare the water leg is made, with supplies aboard it is not, and the supplies go by land.
    let vehicles: Vec<ExpeditionVehicle> = [(1, 0), (2, 1)]
        .iter()
        .map(|(number, kind)| ExpeditionVehicle {
            number: *number,
            kind: *kind,
            worn_hours: ratio(0, 1),
        })
        .collect();
    let nothing = vec![0; rules.goods.len()];
    assert!(
        plan.supplies.iter().any(|units| *units > 0),
        "the trip needs supplies: {:?}",
        plan.supplies
    );
    for people in [rules.vehicles[1].crew_fewest, rules.vehicles[1].crew_full] {
        assert!(
            expedition::assign_leg(&rules, &vehicles, people, &nothing, &nothing, Mode::Water)
                .is_some(),
            "bare, the pair with {people} people makes the water leg"
        );
        assert!(
            expedition::assign_leg(
                &rules,
                &vehicles,
                people,
                &nothing,
                &plan.supplies,
                Mode::Water
            )
            .is_none(),
            "with the supplies aboard the water leg has no room for them ({people} people)"
        );
    }
    let land_people: u64 = plan.people.iter().map(|(_, count)| count).sum();
    assert!(
        expedition::assign_leg(
            &rules,
            &vehicles,
            land_people,
            &nothing,
            &plan.supplies,
            Mode::Land
        )
        .is_some(),
        "and on land the pair with its {land_people} people takes them"
    );
}

#[test]
fn a_wagon_carrying_a_currach_is_tried_on_a_way_wholly_on_land_with_its_load_fitted_to_the_land_alone()
 {
    // With the shipped sizes the wagon cannot ride in the currach, so the pair can never make a leg on water, yet it makes a way wholly on
    // land: the plan restricted to land is asked for as the kind of travel on land alone (11d.2: the load must assign on
    // the itinerary's legs, not on every mode of the shape).
    let mut rules = rules_with(&["covered_wagon", "currach"]);
    for item in &mut rules.goods {
        if item.id == "barley" {
            item.weight_g = 500;
        }
    }
    let mut home = home_place(&rules, "home", 40, 40);
    home.trade.vehicles.push(Vehicle {
        number: 2,
        kind: 1,
        pop: peasant(),
        free: true,
        materials: None,
    });
    let mut state = world(vec![home, dest_place(&rules, "dest", 100, 100)]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    look(&rules, &mut state, &mut ways, at(10, 2));
    let on_land =
        ways.asked
            .iter()
            .zip(&ways.parties)
            .any(|((_, _, modes), (profile, boat_only))| {
                profile == "currach" && !boat_only && *modes == Modes::LAND
            });
    assert!(on_land, "{:?} {:?}", ways.asked, ways.parties);
    assert!(
        ways.asked
            .iter()
            .all(|(_, _, modes)| modes.land || modes.water),
        "a way is never asked for with no mode allowed"
    );
}
