use super::super::*;
use super::IRELAND_SEARCH;
use ck_sim::exact_ratio::ExactRatio;
use ck_sim::travel::{Edge, TravelRules};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

#[test]
fn ireland_cart_and_barge_cannot_reach_killeany() {
    let _search = IRELAND_SEARCH.lock().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario = ck_map::load_scenario(root.join("assets/scenarios/ireland-768")).unwrap();
    let rules =
        TravelRules::parse(&std::fs::read_to_string(root.join("assets/game/travel.toml")).unwrap())
            .unwrap();
    let ways = measure_ways(&scenario, &rules).unwrap();
    let states = current_way_states(&crate::game::stretch::starting(scenario.network.as_ref()));
    let n = scenario.network.as_ref().unwrap();
    let held_shore = n.place_node("church_island_currane").unwrap().id;
    for profile in ["cart", "barge"] {
        let answer = routes_from(
            &scenario,
            &ways,
            &states,
            &rules.profiles[profile],
            &rules,
            136,
        )
        .unwrap();
        assert!(answer.to(87).is_none(), "{profile} must not reach Killeany");
        if profile == "cart" {
            assert!(answer.to(held_shore).is_none());
            assert!(
                answer
                    .to(n.place_node("inishmacsaint").unwrap().id)
                    .is_none()
            );
            let mut reachable = std::collections::BTreeSet::from([136]);
            loop {
                let before = reachable.len();
                for way in ways.iter().filter(|way| way.land_passable) {
                    if reachable.contains(&way.from) {
                        reachable.insert(way.to);
                    }
                    if reachable.contains(&way.to) {
                        reachable.insert(way.from);
                    }
                }
                if reachable.len() == before {
                    break;
                }
            }
            for node in n
                .nodes
                .iter()
                .filter(|node| node.kind == ck_map::LandNodeKind::Place)
            {
                assert_eq!(
                    answer.to(node.id).is_some(),
                    reachable.contains(&node.id),
                    "{}",
                    node.place.as_deref().unwrap()
                );
            }
        }
    }
}

#[test]
fn command_prints_a_named_profile_and_place_pair() {
    let _search = IRELAND_SEARCH.lock().unwrap();
    assert_eq!(
        command(["cart".into(), "ardfert".into(), "ciarraige_seat".into()]).unwrap(),
        "total: 2 h\nland stretch 106 forward (wades 0: 0.000 h, fords 0: 0.000 h): 1146.427 m, 1.166 h\n"
    );
    let at_one = command([
        "cart".into(),
        "ardfert".into(),
        "--within".into(),
        "1".into(),
    ])
    .unwrap();
    let at_two = command([
        "cart".into(),
        "ardfert".into(),
        "--within".into(),
        "2".into(),
    ])
    .unwrap();
    assert!(
        !at_one
            .lines()
            .any(|line| line.starts_with("ciarraige_seat:"))
    );
    assert!(at_two.lines().any(|line| line == "ciarraige_seat: 2 h"));
}

#[test]
fn ireland_slige_mor_crossing_has_two_boat_transfers() {
    let _search = IRELAND_SEARCH.lock().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario = ck_map::load_scenario(root.join("assets/scenarios/ireland-768")).unwrap();
    let rules =
        TravelRules::parse(&std::fs::read_to_string(root.join("assets/game/travel.toml")).unwrap())
            .unwrap();
    let ways = measure_ways(&scenario, &rules).unwrap();
    let states = current_way_states(&crate::game::stretch::starting(scenario.network.as_ref()));
    for profile in ["currach", "barge", "cart"] {
        let routes = routes_from(
            &scenario,
            &ways,
            &states,
            &rules.profiles[profile],
            &rules,
            268,
        )
        .unwrap();
        let trip = routes.itinerary(&scenario, &ways, 269, &rules).unwrap();
        if profile == "cart" {
            assert!(
                !trip.iter().any(
                    |leg| matches!(leg.kind, TripKind::Land { way, .. } if ways[way].id == 260)
                )
            );
        } else {
            assert_eq!(routes.to(269).unwrap().hours, ExactRatio::from(4));
            assert_eq!(
                trip.iter()
                    .filter(|leg| matches!(leg.kind, TripKind::Transfer { .. }))
                    .count(),
                2
            );
            let water: Vec<_> = trip
                .iter()
                .filter(|leg| matches!(leg.kind, TripKind::Water { .. }))
                .collect();
            assert_eq!(water.len(), 1);
            assert_eq!(water[0].length_mm, ExactRatio::ZERO);
        }
    }
}

#[test]
fn ireland_cart_detours_via_fords_between_clonmacnoise_and_clonfert() {
    let _search = IRELAND_SEARCH.lock().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario = ck_map::load_scenario(root.join("assets/scenarios/ireland-768")).unwrap();
    let rules =
        TravelRules::parse(&std::fs::read_to_string(root.join("assets/game/travel.toml")).unwrap())
            .unwrap();
    let ways = measure_ways(&scenario, &rules).unwrap();
    let states = current_way_states(&crate::game::stretch::starting(scenario.network.as_ref()));
    let n = scenario.network.as_ref().unwrap();
    let start = n.place_node("clonmacnoise").unwrap().id;
    let end = n.place_node("clonfert").unwrap().id;
    let routes = routes_from(
        &scenario,
        &ways,
        &states,
        &rules.profiles["cart"],
        &rules,
        start,
    )
    .unwrap();
    let trip = routes.itinerary(&scenario, &ways, end, &rules).unwrap();
    assert!(
        trip.iter().any(
            |leg| matches!(leg.kind, TripKind::Land { way, .. } if !ways[way].fords.is_empty())
        )
    );
    let distance: ExactRatio = trip.iter().map(|leg| &leg.length_mm).sum();
    let unrestricted: Vec<Edge> = n
        .stretches
        .iter()
        .filter(|way| !way.tidal)
        .flat_map(|way| {
            [
                Edge {
                    from: way.from,
                    to: way.to,
                    id: way.id * 2,
                    hours: ExactRatio::from_integer(num_bigint::BigInt::from(way.length_m) * 1000),
                },
                Edge {
                    from: way.to,
                    to: way.from,
                    id: way.id * 2 + 1,
                    hours: ExactRatio::from_integer(num_bigint::BigInt::from(way.length_m) * 1000),
                },
            ]
        })
        .collect();
    let direct = &ck_sim::travel::shortest_paths(start, &unrestricted)[&end].hours;
    assert!(distance > *direct);
}

#[test]
fn ireland_hilly_stretch_has_repeatable_directional_times() {
    let _search = IRELAND_SEARCH.lock().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario = ck_map::load_scenario(root.join("assets/scenarios/ireland-768")).unwrap();
    let rules =
        TravelRules::parse(&std::fs::read_to_string(root.join("assets/game/travel.toml")).unwrap())
            .unwrap();
    let mut planner = TravelPlanner::new(&scenario, &rules.profiles["cart"], &rules).unwrap();
    let speed = ck_sim::travel::land_speed(1000, 1400, None);
    let way = planner
        .ways
        .iter()
        .find(|way| {
            way.land_passable
                && way.tidal_length_m.is_none()
                && way.forward.hours(1, &speed) != way.backward.hours(1, &speed)
        })
        .unwrap()
        .clone();
    planner.ways = Arc::new(vec![way.clone()]);
    let states = current_way_states(&crate::game::stretch::starting(scenario.network.as_ref()));
    let forward = planner
        .routes_from(&scenario, &states, way.from)
        .unwrap()
        .to(way.to)
        .unwrap()
        .hours
        .clone();
    let backward = planner
        .routes_from(&scenario, &states, way.to)
        .unwrap()
        .to(way.from)
        .unwrap()
        .hours
        .clone();
    assert_ne!(forward, backward);
    assert_eq!(
        planner
            .routes_from(&scenario, &states, way.from)
            .unwrap()
            .to(way.to)
            .unwrap()
            .hours,
        forward
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The same fixture checks boat-only connections and transfer positions."
)]
fn boat_only_can_use_water_and_straits_but_cannot_portage() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario =
        ck_map::load_scenario(root.join("crates/map/tests/network/scenarios/fixture")).unwrap();
    let rules =
        TravelRules::parse(&std::fs::read_to_string(root.join("assets/game/travel.toml")).unwrap())
            .unwrap();
    let ways = measure_ways(&scenario, &rules).unwrap();
    let states = current_way_states(&crate::game::stretch::starting(scenario.network.as_ref()));
    let mut boat = rules.profiles["currach"].clone();
    boat.path = None;
    boat.road = None;
    let routes = routes_from(&scenario, &ways, &states, &boat, &rules, 1).unwrap();
    assert!(routes.to(5).is_some(), "same water reaches e");
    let water_only = routes_from(&scenario, &[], &states, &boat, &rules, 1).unwrap();
    assert!(
        water_only.to(2).is_none(),
        "the boat-only party cannot walk an inland approach"
    );
    let carrying_boat = routes_from(
        &scenario,
        &[],
        &states,
        &rules.profiles["currach"],
        &rules,
        1,
    )
    .unwrap();
    let inland = carrying_boat.itinerary(&scenario, &[], 2, &rules).unwrap();
    assert!(
        inland.iter().any(|leg| matches!(
            leg.kind,
            TripKind::Transfer {
                landing: Some(_),
                ..
            }
        ) && leg.length_mm > ExactRatio::ZERO),
        "the party with land speed pays the landing approach"
    );

    assert!(
        routes.to(4).is_none(),
        "two waters at a node do not permit portage"
    );
    let strait = routes_from(&scenario, &ways, &states, &boat, &rules, 6).unwrap();
    assert!(
        strait.to(7).is_some(),
        "a boat can cross a strait without land travel"
    );
    assert_eq!(
        strait.to(7).unwrap().legs.len(),
        3,
        "the strait has a transfer at either end"
    );
    let itinerary = strait.itinerary(&scenario, &ways, 7, &rules).unwrap();
    assert_eq!(itinerary.len(), 3);
    assert!(matches!(itinerary[1].kind, TripKind::Strait { .. }));
    assert_eq!(
        itinerary.iter().map(|leg| &leg.hours).sum::<ExactRatio>(),
        strait.to(7).unwrap().hours
    );
    assert_eq!(
        format_itinerary(&scenario, &ways, &strait, 7, &rules),
        "total: 5 h\nstrait transfer: 0.000 m, 2.000 h\nstrait isle forward: 500.000 m, 0.250 h\nstrait transfer: 0.000 m, 2.000 h\n"
    );
    let leg = &itinerary[1];
    let zero = ExactRatio::ZERO;
    let start = strait.position(&scenario, &ways, leg, &zero).unwrap();
    let end = strait
        .position(&scenario, &ways, leg, &leg.length_mm)
        .unwrap();
    let half = ExactRatio::from_signed(1, 2);
    assert_eq!(
        strait
            .position(&scenario, &ways, leg, &(&leg.length_mm * &half))
            .unwrap(),
        ck_sim::travel::interpolate(&start, &end, &half)
    );
    let n = scenario.network.as_ref().unwrap();
    let (index, landing) = n
        .landings
        .iter()
        .enumerate()
        .find(|(_, landing)| landing.approach_m > 0)
        .unwrap();
    let length = ExactRatio::from_integer(num_bigint::BigInt::from(landing.approach_m) * 1000);
    let mut approach = TripLeg {
        kind: TripKind::Transfer {
            landing: Some(index),
            node: landing.node,
            boarding: true,
        },
        length_mm: length.clone(),
        hours: zero.clone(),
    };
    let start = strait.position(&scenario, &ways, &approach, &zero).unwrap();
    let end = strait
        .position(&scenario, &ways, &approach, &length)
        .unwrap();
    assert_eq!(end, centre(&scenario, landing.shore));
    assert_eq!(
        strait
            .position(&scenario, &ways, &approach, &(&length * &half))
            .unwrap(),
        ck_sim::travel::interpolate(&start, &end, &half)
    );
    approach.kind = TripKind::Transfer {
        landing: Some(index),
        node: landing.node,
        boarding: false,
    };
    assert_eq!(
        strait.position(&scenario, &ways, &approach, &zero).unwrap(),
        end
    );
    assert_eq!(
        strait
            .position(&scenario, &ways, &approach, &length)
            .unwrap(),
        start
    );
    let mut joined = scenario.clone();
    let landing = joined
        .network
        .as_mut()
        .unwrap()
        .landings
        .iter_mut()
        .find(|landing| landing.node == 7)
        .unwrap();
    landing.approach_m = 0;
    let crossing = routes_from(&joined, &ways, &states, &boat, &rules, 1).unwrap();
    let trip = crossing.itinerary(&joined, &ways, 6, &rules).unwrap();
    assert!(
        trip.iter()
            .any(|leg| matches!(leg.kind, TripKind::Water { .. }))
    );
    assert!(
        trip.iter()
            .any(|leg| matches!(leg.kind, TripKind::Strait { .. }))
    );
    assert_eq!(
        trip.iter()
            .filter(|leg| matches!(leg.kind, TripKind::Transfer { .. }))
            .count(),
        4
    );
}

/// Review 4: two parallel ways of twelve and thirteen of the widest fords at the highest rate the rules parse (each over a `u128` of
/// seconds, so that any capped time would tie them and the leg keys, the thirteen's the earlier, would choose the longer) are searched on
/// exact hours: forward and reverse take what the accepted exact search takes, the twelve, and the seconds read for rule 8 are the
/// saturated rounding of the exact hours.
#[test]
fn a_graph_beyond_a_u128_of_seconds_is_searched_on_exact_hours_in_both_directions() {
    use num_bigint::BigInt;
    let widest = BigInt::from(i64::MAX);
    let fords = |count: i64| {
        ExactRatio::new(
            BigInt::from(count) * (&widest * &widest / BigInt::from(10)),
            BigInt::from(1000),
        )
    };
    let edge = |id, hours, leg| ck_sim::travel::ItineraryEdge {
        from: 0,
        to: 1,
        id,
        hours,
        leg_ids: vec![leg],
        water_step: false,
    };
    let edges = [edge(0, fords(13), 1), edge(1, fords(12), 2)];
    let node_ids: BTreeMap<u64, u64> = (0..2).map(|node| (node + 100, node)).collect();
    let transitions = (0..2)
        .map(|_| Transition::Strait {
            index: 0,
            backward: false,
        })
        .collect();
    let (dense, wide) = seconds_graphs(&edges, &[]);
    assert!(
        wide.is_some(),
        "the seconds do not fit and the wide weights are made"
    );
    let graph = Arc::new(TransitionGraph {
        index: ck_sim::travel::EdgeIndex::new(&edges),
        dense,
        wide,
        edges: edges.to_vec(),
        transitions,
        transition_hours: vec![ExactRatio::ONE; 2],
        water_steps: Arc::new(Vec::new()),
        endings: Vec::new(),
        next_leg: 50,
        node_ids,
    });
    assert!(!graph.dense.fits());
    let exact = ck_sim::travel::itinerary_search(0, &edges).path(1).unwrap();
    assert_eq!(
        exact.edges,
        vec![1],
        "the accepted exact search takes the twelve fords"
    );
    let forward = TransitionGraph::forward_seconds(&graph, 100, &[101]).unwrap();
    assert_eq!(forward.to(101).unwrap().edges, vec![1], "forward");
    let reverse = TransitionGraph::reverse_seconds(&graph, 101, &[100]).unwrap();
    assert_eq!(reverse.to(100).unwrap().edges, vec![1], "reverse");
    assert_eq!(
        forward.seconds(101),
        Some(u128::MAX),
        "rule 8 reads the saturated rounding"
    );
}

/// Review 5: a graph that does not fit a `u128` (one disconnected edge of thirteen of the widest fords) takes the same rounded edge weights
/// as one that does, on integers of any size, for a route that never touches that edge: a direct way of 3 599.51 seconds (3 600 rounded)
/// loses to a two-edge way of 1 799.49 and 1 800.49 (1 799 and 1 800 rounded, 3 599 in all), the way back takes one second, and the round
/// trip is 3 600, which rule 8 keeps at a limit of one hour with no margin at pace 1 000. Only the requested goals are answered.
#[test]
fn an_ordinary_route_in_a_graph_with_wide_ford_times_keeps_its_rounded_route_and_screen() {
    use num_bigint::BigInt;
    let edge = |from, to, id, hours: ExactRatio, leg| ck_sim::travel::ItineraryEdge {
        from,
        to,
        id,
        hours,
        leg_ids: vec![leg],
        water_step: false,
    };
    let seconds = |hundredths: i64| ExactRatio::from_signed(i128::from(hundredths), 360_000);
    let widest = BigInt::from(i64::MAX);
    let oversized = ExactRatio::new(
        BigInt::from(13) * (&widest * &widest / BigInt::from(10)),
        BigInt::from(1000),
    );
    let edges = [
        edge(0, 1, 0, seconds(359_951), 1),
        edge(0, 2, 1, seconds(179_949), 2),
        edge(2, 1, 2, seconds(180_049), 3),
        edge(1, 0, 3, seconds(100), 4),
        edge(5, 6, 4, oversized, 5),
    ];
    let node_ids: BTreeMap<u64, u64> = (0..7).map(|node| (node + 100, node)).collect();
    let transitions = (0..5)
        .map(|_| Transition::Strait {
            index: 0,
            backward: false,
        })
        .collect();
    let (dense, wide) = seconds_graphs(&edges, &[]);
    assert!(wide.is_some(), "the oversized edge makes the graph not fit");
    let graph = Arc::new(TransitionGraph {
        index: ck_sim::travel::EdgeIndex::new(&edges),
        dense,
        wide,
        edges: edges.to_vec(),
        transitions,
        transition_hours: vec![ExactRatio::ONE; 5],
        water_steps: Arc::new(Vec::new()),
        endings: Vec::new(),
        next_leg: 50,
        node_ids,
    });
    let forward = TransitionGraph::forward_seconds(&graph, 100, &[101]).unwrap();
    assert_eq!(
        forward.to(101).unwrap().edges,
        vec![1, 2],
        "the two-edge way wins by the edges' rounded seconds"
    );
    assert_eq!(forward.seconds(101), Some(3599));
    assert!(
        forward.to(106).is_none(),
        "only the requested goals are answered"
    );
    let reverse = TransitionGraph::reverse_seconds(&graph, 100, &[101]).unwrap();
    assert_eq!(reverse.seconds(101), Some(1));
    // Rule 8 at its limit: (3 599 + 1) x 1 000 <= (1 + 0) x 3 600 x 1 000.
    let round_trip = forward.seconds(101).unwrap() + reverse.seconds(101).unwrap();
    assert!(
        round_trip * 1000 <= 3600 * 3600 * 1000 / 3600,
        "kept: {round_trip} s"
    );
    // The same graph without the oversized edge fits and gives the same.
    let (fitting, none) = seconds_graphs(&edges[..4], &[]);
    assert!(none.is_none() && fitting.fits());
}

/// Two ways home of equal time and equal length whose legs are [1, 9] and [2, 3] in the order they are travelled: the reverse search
/// into home chooses, for the place they start from, what the forward search from that place chooses (a search that compared the
/// legs from home back would take the second).
#[test]
fn a_tied_way_home_is_the_one_the_forward_search_from_the_place_chooses() {
    let edge = |from, to, id, leg| ck_sim::travel::ItineraryEdge {
        from,
        to,
        id,
        hours: ExactRatio::ONE,
        leg_ids: vec![leg],
        water_step: false,
    };
    let edges = [
        edge(0, 1, 0, 1),
        edge(1, 3, 1, 9),
        edge(0, 2, 2, 2),
        edge(2, 3, 3, 3),
    ];
    let node_ids: BTreeMap<u64, u64> = (0..4).map(|node| (node + 100, node)).collect();
    let transitions = (0..4)
        .map(|_| Transition::Strait {
            index: 0,
            backward: false,
        })
        .collect();
    let graph = Arc::new(TransitionGraph {
        index: ck_sim::travel::EdgeIndex::new(&edges),
        dense: ck_sim::route_search::SecondsGraph::new(&edges),
        wide: None,
        edges: edges.to_vec(),
        transitions,
        transition_hours: vec![ExactRatio::ONE; 4],
        water_steps: Arc::new(Vec::new()),
        endings: Vec::new(),
        next_leg: 50,
        node_ids,
    });
    let reverse = TransitionGraph::reverse(&graph, 103, None, &[]).unwrap();
    let forward = ck_sim::travel::itinerary_search(0, &edges).path(3).unwrap();
    let chosen = reverse.to(100).expect("a way home");
    assert_eq!(forward.legs, [1, 9]);
    assert_eq!(
        (&chosen.legs, &chosen.edges, &chosen.hours),
        (&forward.legs, &forward.edges, &forward.hours)
    );
}
