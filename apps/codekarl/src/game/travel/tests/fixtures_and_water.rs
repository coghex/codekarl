use super::super::*;
use super::IRELAND_SEARCH;
use ck_sim::travel::{TravelRules, cell_step_mm};
use std::path::Path;

#[test]
fn fixture_network_measures_both_directions_from_loaded_data() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario =
        ck_map::load_scenario(root.join("crates/map/tests/network/scenarios/fixture")).unwrap();
    let rules =
        TravelRules::parse(&std::fs::read_to_string(root.join("assets/game/travel.toml")).unwrap())
            .unwrap();
    let ways = measure_ways(&scenario, &rules).unwrap();
    assert_eq!(
        ways.len(),
        scenario.network.as_ref().unwrap().stretches.len()
    );
    assert!(ways.windows(2).all(|pair| pair[0].id < pair[1].id));
    let states = current_way_states(&crate::game::stretch::starting(scenario.network.as_ref()));
    let network = scenario.network.as_ref().unwrap();
    let first = network
        .nodes
        .iter()
        .find(|node| node.place.is_some())
        .unwrap()
        .id;
    let answer = routes_from(
        &scenario,
        &ways,
        &states,
        &rules.profiles["cart"],
        &rules,
        first,
    )
    .unwrap();
    assert_eq!(answer.to(first).unwrap().hours, ExactRatio::ZERO);
    let mut planner = TravelPlanner::new(&scenario, &rules.profiles["cart"], &rules).unwrap();
    let one = planner
        .ways
        .iter()
        .find(|way| way.land_passable && way.tidal_length_m.is_none())
        .unwrap()
        .clone();
    planner.ways = Arc::new(vec![one.clone()]);
    let mut current = states;
    let state = current.get_mut(&one.id).unwrap();
    state.road = true;
    state.condition = 1000;
    let good = planner
        .routes_from(&scenario, &current, one.from)
        .unwrap()
        .to(one.to)
        .unwrap()
        .hours
        .clone();
    current.get_mut(&one.id).unwrap().condition = 0;
    let ruined = planner
        .routes_from(&scenario, &current, one.from)
        .unwrap()
        .to(one.to)
        .unwrap()
        .hours
        .clone();
    current.get_mut(&one.id).unwrap().road = false;
    let path = planner
        .routes_from(&scenario, &current, one.from)
        .unwrap()
        .to(one.to)
        .unwrap()
        .hours
        .clone();
    assert!(good > ExactRatio::ZERO);
    assert_eq!(ruined, path);
    current.get_mut(&one.id).unwrap().road = true;
    current.get_mut(&one.id).unwrap().condition = 1000;
    assert_eq!(
        planner
            .routes_from(&scenario, &current, one.from)
            .unwrap()
            .to(one.to)
            .unwrap()
            .hours,
        good
    );
}

#[test]
fn crossing_fixture_counts_shared_stretches_and_refuses_unforded_crossings() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut scenario =
        ck_map::load_scenario(root.join("crates/map/tests/network/scenarios/fixture")).unwrap();
    let crossings: ck_map::LandNetwork = toml::from_str(
        &std::fs::read_to_string(
            root.join("crates/map/tests/network/scenarios/fixture/crossings-roads.toml"),
        )
        .unwrap(),
    )
    .unwrap();
    let network = scenario.network.as_mut().unwrap();
    network.nodes = crossings.nodes;
    network.stretches = crossings.stretches;
    let rules =
        TravelRules::parse(&std::fs::read_to_string(root.join("assets/game/travel.toml")).unwrap())
            .unwrap();
    let ways = measure_ways(&scenario, &rules).unwrap();
    let states = current_way_states(&crate::game::stretch::starting(scenario.network.as_ref()));
    let cart = routes_from(
        &scenario,
        &ways,
        &states,
        &rules.profiles["cart"],
        &rules,
        1,
    )
    .unwrap();
    let trip = cart.itinerary(&scenario, &ways, 2, &rules).unwrap();
    let ids: Vec<_> = trip
        .iter()
        .filter_map(|leg| match leg.kind {
            TripKind::Land { way, .. } => Some(ways[way].id),
            _ => None,
        })
        .collect();
    assert_eq!(
        ids.iter().filter(|id| **id == 5).count(),
        1,
        "shared trunk is travelled once"
    );
    assert!(ids.contains(&4), "both ford delays belong to the crossing");
    let leg = trip
        .iter()
        .find(|leg| matches!(leg.kind, TripKind::Land { way, .. } if ways[way].id == 5))
        .unwrap();
    let zero = ExactRatio::ZERO;
    let half = ExactRatio::from_signed(1, 2);
    let start = cart.position(&scenario, &ways, leg, &zero).unwrap();
    let end = cart
        .position(&scenario, &ways, leg, &leg.length_mm)
        .unwrap();
    assert_eq!(
        cart.position(&scenario, &ways, leg, &(&leg.length_mm * &half))
            .unwrap(),
        ck_sim::travel::interpolate(&start, &end, &half)
    );

    let blocked = routes_from(
        &scenario,
        &ways,
        &states,
        &rules.profiles["cart"],
        &rules,
        4,
    )
    .unwrap();
    assert!(
        blocked.to(13).is_none(),
        "an unforded crossing is not a land edge"
    );
}

#[test]
fn water_graph_keeps_reaches_and_zero_cost_joins_as_distinct_steps() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario =
        ck_map::load_scenario(root.join("crates/map/tests/network/scenarios/fixture")).unwrap();
    let rules =
        TravelRules::parse(&std::fs::read_to_string(root.join("assets/game/travel.toml")).unwrap())
            .unwrap();
    let graph = water_graph(&scenario, &rules.profiles["currach"]).unwrap();
    let n = scenario.network.as_ref().unwrap();
    assert_eq!(
        graph
            .steps
            .iter()
            .filter(|step| matches!(step, WaterStep::Reach { .. }))
            .count(),
        n.reaches.iter().filter(|r| r.usable).count() * 2
    );
    assert_eq!(
        graph
            .steps
            .iter()
            .filter(|step| matches!(step, WaterStep::ReachJoin { .. }))
            .count(),
        n.water_joins
            .iter()
            .filter(|join| join.to_reach.is_some())
            .count()
            * 2
    );
    let step = graph
        .steps
        .iter()
        .find(|step| matches!(step, WaterStep::Open { .. }))
        .unwrap();
    let width = usize::try_from(scenario.map.data.crop.width).unwrap();
    let surface = |cell: [i32; 2]| {
        scenario.map.data.cells
            [usize::try_from(cell[1]).unwrap() * width + usize::try_from(cell[0]).unwrap()]
    };
    let (edge, from, to) = graph
        .edges
        .iter()
        .zip(graph.steps.iter())
        .find_map(|(edge, step)| match step {
            WaterStep::Open { from, to }
                if matches!(
                    (surface(*from), surface(*to)),
                    (ck_map::Surface::Lake, ck_map::Surface::Sea { .. })
                ) =>
            {
                Some((edge, *from, *to))
            }
            _ => None,
        })
        .unwrap();
    let sides = &n.cell_side_mm;
    let length = cell_step_mm(
        sides[usize::try_from(from[1]).unwrap()],
        sides[usize::try_from(to[1]).unwrap()],
        from[0] != to[0] && from[1] != to[1],
    );
    assert_eq!(
        edge.hours,
        ck_sim::travel::mixed_water_hours(&length, 1700, 2000, 1000)
    );
    let zero = ExactRatio::ZERO;
    let one = ExactRatio::ONE;
    let half = ExactRatio::from_signed(1, 2);
    let start = step.position(&scenario, &zero).unwrap();
    let end = step.position(&scenario, &one).unwrap();
    assert_eq!(
        step.position(&scenario, &half).unwrap(),
        ck_sim::travel::interpolate(&start, &end, &half)
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The shared Ireland graph verifies joins, moves, and positions together."
)]
fn ireland_water_graph_contains_reaches_and_legal_open_moves() {
    let _search = IRELAND_SEARCH.lock().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario = ck_map::load_scenario(root.join("assets/scenarios/ireland-768")).unwrap();
    let rules =
        TravelRules::parse(&std::fs::read_to_string(root.join("assets/game/travel.toml")).unwrap())
            .unwrap();
    let graph = water_graph(&scenario, &rules.profiles["currach"]).unwrap();
    assert!(
        graph
            .steps
            .iter()
            .any(|step| matches!(step, WaterStep::Reach { .. }))
    );
    assert!(
        graph
            .steps
            .iter()
            .any(|step| matches!(step, WaterStep::Open { .. }))
    );
    let first = graph.edges.first().unwrap();
    let paths = ck_sim::travel::water_search(first.from, &graph.edges);
    assert!(paths.path(first.to).is_some());
    let n = scenario.network.as_ref().unwrap();
    let class = n
        .classes
        .iter()
        .position(|class| class.id == "currach")
        .unwrap();
    let open: std::collections::HashSet<_> = graph
        .steps
        .iter()
        .filter_map(|step| match step {
            WaterStep::Open { from, to } => Some((*from, *to)),
            _ => None,
        })
        .collect();
    let mut allowed = false;
    let mut refused = false;
    for y in 0..i32::try_from(scenario.map.data.crop.height).unwrap() - 1 {
        for x in 0..i32::try_from(scenario.map.data.crop.width).unwrap() - 1 {
            let a = [x, y];
            let b = [x + 1, y + 1];
            if !n.water().cell_usable(class, a) || !n.water().cell_usable(class, b) {
                continue;
            }
            let legal = n.water().cell_usable(class, [x + 1, y])
                && n.water().cell_usable(class, [x, y + 1]);
            let present = open.contains(&(a, b));
            assert_eq!(present, legal);
            allowed |= legal;
            refused |= !legal;
        }
    }
    assert!(allowed && refused, "Ireland exercises both corner cases");
    let join = n
        .water_joins
        .iter()
        .find(|join| join.to_reach.is_some())
        .unwrap();
    let upper = &n.reaches[join.reach];
    let lower = &n.reaches[join.to_reach.unwrap()];
    let selected: Vec<_> = graph
        .edges
        .iter()
        .zip(graph.steps.iter())
        .filter_map(|(edge, step)| match step {
            WaterStep::Reach { reach, .. } if *reach == upper.id || *reach == lower.id => {
                Some(edge.clone())
            }
            WaterStep::ReachJoin { from, to }
                if (*from == upper.to && *to == lower.from)
                    || (*from == lower.from && *to == upper.to) =>
            {
                Some(edge.clone())
            }
            _ => None,
        })
        .collect();
    let upper_start = u64::try_from(upper.from).unwrap();
    let lower_start = u64::try_from(lower.from).unwrap();
    let lower_end = u64::try_from(lower.to).unwrap();
    let down = ck_sim::travel::water_search(upper_start, &selected)
        .path(lower_end)
        .unwrap();
    assert_eq!(down.legs.len(), 3, "two reaches and their zero-length join");
    let upper_time = &selected
        .iter()
        .find(|edge| edge.from == upper_start && edge.to == u64::try_from(upper.to).unwrap())
        .unwrap()
        .hours;
    let lower_time = &selected
        .iter()
        .find(|edge| edge.from == lower_start && edge.to == lower_end)
        .unwrap()
        .hours;
    assert_eq!(down.hours, upper_time + lower_time);
    let reverse = ck_sim::travel::water_search(lower_end, &selected)
        .path(lower_start)
        .unwrap();
    assert_eq!(
        reverse.legs.len(),
        1,
        "the shortest way does not loop through the join"
    );
    let (joint, cell) = graph
        .steps
        .iter()
        .find_map(|step| match step {
            WaterStep::CellJoin {
                joint,
                cell,
                to_cell: true,
            } if joint_position(&scenario, *joint)
                .is_some_and(|point| point != centre(&scenario, *cell)) =>
            {
                Some((*joint, *cell))
            }
            _ => None,
        })
        .unwrap();
    let forward = WaterStep::CellJoin {
        joint,
        cell,
        to_cell: true,
    };
    let reverse = WaterStep::CellJoin {
        joint,
        cell,
        to_cell: false,
    };
    let zero = ExactRatio::ZERO;
    let one = ExactRatio::ONE;
    let half = ExactRatio::from_signed(1, 2);
    let joint_point = joint_position(&scenario, joint).unwrap();
    let cell_point = centre(&scenario, cell);
    assert_eq!(forward.position(&scenario, &zero).unwrap(), joint_point);
    assert_eq!(forward.position(&scenario, &one).unwrap(), cell_point);
    assert_eq!(reverse.position(&scenario, &zero).unwrap(), cell_point);
    assert_eq!(reverse.position(&scenario, &one).unwrap(), joint_point);
    assert_eq!(
        forward.position(&scenario, &half),
        reverse.position(&scenario, &half)
    );
}

#[test]
fn ireland_currach_reaches_killeany_with_water_and_transfers() {
    let _search = IRELAND_SEARCH.lock().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario = ck_map::load_scenario(root.join("assets/scenarios/ireland-768")).unwrap();
    let rules =
        TravelRules::parse(&std::fs::read_to_string(root.join("assets/game/travel.toml")).unwrap())
            .unwrap();
    let ways = measure_ways(&scenario, &rules).unwrap();
    let states = current_way_states(&crate::game::stretch::starting(scenario.network.as_ref()));
    let routes = routes_from(
        &scenario,
        &ways,
        &states,
        &rules.profiles["currach"],
        &rules,
        136,
    )
    .unwrap();
    let trip = routes.itinerary(&scenario, &ways, 87, &rules).unwrap();
    assert!(
        trip.iter()
            .any(|leg| matches!(leg.kind, TripKind::Land { .. }))
    );
    assert!(
        trip.iter()
            .any(|leg| matches!(leg.kind, TripKind::Water { .. }))
    );
    assert!(
        trip.iter()
            .filter(|leg| matches!(leg.kind, TripKind::Transfer { .. }))
            .count()
            >= 2
    );
    let sum: ExactRatio = trip.iter().map(|leg| &leg.hours).sum();
    assert_eq!(sum, routes.to(87).unwrap().hours);
    for leg in &trip {
        let zero = ExactRatio::ZERO;
        let half = &leg.length_mm / num_bigint::BigInt::from(2);
        assert!(routes.position(&scenario, &ways, leg, &zero).is_some());
        assert!(routes.position(&scenario, &ways, leg, &half).is_some());
        assert!(
            routes
                .position(&scenario, &ways, leg, &leg.length_mm)
                .is_some()
        );
    }
    let n = scenario.network.as_ref().unwrap();
    for node in n
        .nodes
        .iter()
        .filter(|node| node.kind == ck_map::LandNodeKind::Place)
    {
        assert!(
            routes.to(node.id).is_some(),
            "{}",
            node.place.as_deref().unwrap()
        );
    }
    let held_shore = n.place_node("church_island_currane").unwrap().id;
    assert!(
        routes
            .itinerary(&scenario, &ways, held_shore, &rules)
            .unwrap()
            .iter()
            .any(|leg| matches!(leg.kind, TripKind::Strait { .. }))
    );
    assert!(
        routes
            .to(n.place_node("inishmacsaint").unwrap().id)
            .is_some()
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One crossing is reused to compare both banks, a refused bank, and disconnected waters."
)]
fn an_unforded_river_needs_both_landings_and_two_transfers() {
    let _search = IRELAND_SEARCH.lock().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut scenario = ck_map::load_scenario(root.join("assets/scenarios/ireland-768")).unwrap();
    let rules =
        TravelRules::parse(&std::fs::read_to_string(root.join("assets/game/travel.toml")).unwrap())
            .unwrap();
    let network = scenario.network.as_mut().unwrap();
    // Ireland has a real crossing whose banks contact the same river joint.
    // Treat its ford as absent to exercise an otherwise identical unforded crossing.
    let crossing = network
        .stretches
        .iter()
        .find_map(|stretch| {
            let ends: Vec<_> = network
                .landings
                .iter()
                .filter(|landing| landing.crossing == Some(stretch.id))
                .cloned()
                .collect();
            (ends.len() == 2 && ends[0].joint.is_some() && ends[0].joint == ends[1].joint)
                .then_some((stretch.id, stretch.from, stretch.to, ends))
        })
        .unwrap();
    let class = network
        .classes
        .iter()
        .position(|class| class.id == "currach")
        .unwrap();
    let first_body = crossing.3[0].bodies[class];
    let mut other_river = network
        .landings
        .iter()
        .find(|landing| {
            landing.joint.is_some()
                && landing.bodies[class] >= 0
                && landing.bodies[class] != first_body
        })
        .unwrap()
        .clone();
    other_river.node = crossing.2;
    other_river.approach_m = 0;
    network.landings = crossing.3;
    network.straits.clear();
    let mut ways: Vec<_> = measure_ways(&scenario, &rules)
        .unwrap()
        .into_iter()
        .filter(|way| way.id == crossing.0)
        .collect();
    ways[0].land_passable = false;
    let states = current_way_states(&crate::game::stretch::starting(scenario.network.as_ref()));
    let cart = routes_from(
        &scenario,
        &ways,
        &states,
        &rules.profiles["cart"],
        &rules,
        crossing.1,
    )
    .unwrap();
    assert!(cart.to(crossing.2).is_none());
    let boat = routes_from(
        &scenario,
        &ways,
        &states,
        &rules.profiles["currach"],
        &rules,
        crossing.1,
    )
    .unwrap();
    let trip = boat
        .itinerary(&scenario, &ways, crossing.2, &rules)
        .unwrap();
    assert_eq!(
        trip.iter()
            .filter(|leg| matches!(leg.kind, TripKind::Transfer { .. }))
            .count(),
        2
    );
    assert_eq!(boat.to(crossing.2).unwrap().hours, ExactRatio::from(4));
    assert!(
        trip.iter()
            .filter(|leg| matches!(leg.kind, TripKind::Water { .. }))
            .all(|leg| leg.length_mm == ExactRatio::ZERO)
    );
    scenario
        .network
        .as_mut()
        .unwrap()
        .landings
        .retain(|landing| landing.node != crossing.2);
    let refused = routes_from(
        &scenario,
        &ways,
        &states,
        &rules.profiles["currach"],
        &rules,
        crossing.1,
    )
    .unwrap();
    assert!(
        refused.to(crossing.2).is_none(),
        "a boat cannot cross with the far bank refused"
    );
    // Give the far bank a contact on a different, disconnected river.
    scenario
        .network
        .as_mut()
        .unwrap()
        .landings
        .push(other_river);
    let separate = routes_from(
        &scenario,
        &ways,
        &states,
        &rules.profiles["currach"],
        &rules,
        crossing.1,
    )
    .unwrap();
    assert!(
        separate.to(crossing.2).is_none(),
        "landings on separate waters do not connect them"
    );
}
