//! Land and water graph routing and changed-way tests.

use super::*;

#[test]
fn routes_compare_exact_time_then_leg_count_then_ids() {
    let edges = vec![
        Edge {
            from: 0,
            to: 1,
            id: 8,
            hours: fraction(1, 1),
        },
        Edge {
            from: 0,
            to: 1,
            id: 2,
            hours: fraction(1, 1),
        },
        Edge {
            from: 1,
            to: 2,
            id: 3,
            hours: fraction(1, 1999),
        },
        Edge {
            from: 0,
            to: 2,
            id: 5,
            hours: fraction(1001, 1000),
        },
    ];
    let paths = shortest_paths(0, &edges);
    assert_eq!(paths[&2].legs, vec![2, 3]);
    assert!(paths[&2].hours > fraction(1, 1));
    assert!(paths[&2].hours < fraction(1001, 1000));
    assert!(!paths.contains_key(&3));
}

#[test]
fn water_ties_use_fewest_steps_then_earliest_predecessor() {
    let edges = vec![
        Edge {
            from: 3,
            to: 2,
            id: 1,
            hours: fraction(1, 1),
        },
        Edge {
            from: 2,
            to: 1,
            id: 2,
            hours: fraction(0, 1),
        },
        Edge {
            from: 1,
            to: 2,
            id: 3,
            hours: fraction(0, 1),
        },
        Edge {
            from: 1,
            to: 4,
            id: 4,
            hours: fraction(1, 1),
        },
        Edge {
            from: 2,
            to: 4,
            id: 5,
            hours: fraction(1, 1),
        },
    ];
    assert_eq!(water_path(3, 2, &edges).unwrap().legs, vec![1]);
    assert_eq!(water_path(3, 4, &edges).unwrap().legs, vec![1, 5]);
    let equal = vec![
        Edge {
            from: 0,
            to: 2,
            id: 1,
            hours: fraction(1, 1),
        },
        Edge {
            from: 0,
            to: 1,
            id: 2,
            hours: fraction(1, 1),
        },
        Edge {
            from: 1,
            to: 4,
            id: 3,
            hours: fraction(1, 1),
        },
        Edge {
            from: 2,
            to: 4,
            id: 4,
            hours: fraction(1, 1),
        },
    ];
    assert_eq!(water_path(0, 4, &equal).unwrap().legs, vec![2, 3]);
}

#[test]
fn equal_ways_around_an_unusable_lake_cell_choose_the_earlier_cells() {
    // Row-major IDs for a three-by-three lake; the middle cell is unusable,
    // so its adjacent corners cannot be cut.
    let pairs = [
        (3, 0),
        (0, 1),
        (1, 2),
        (2, 5),
        (3, 6),
        (6, 7),
        (7, 8),
        (8, 5),
    ];
    let mut edges = Vec::new();
    for (id, (from, to)) in pairs.into_iter().enumerate() {
        edges.push(Edge {
            from,
            to,
            id: u64::try_from(id).unwrap(),
            hours: fraction(1, 3),
        });
        edges.push(Edge {
            from: to,
            to: from,
            id: u64::try_from(id + 8).unwrap(),
            hours: fraction(1, 3),
        });
    }
    for _ in 0..5 {
        let way = water_path(3, 5, &edges).unwrap();
        assert_eq!(way.legs, [0, 1, 2, 3]);
        assert_eq!(way.hours, fraction(4, 3));
    }
}

#[test]
fn lake_reaches_and_the_open_cell_join_each_take_their_distance() {
    let reach = water_travel_hours(&fraction(500_000, 1), 1500, 1000);
    let join = water_travel_hours(&half_cell_mm(500_000), 1500, 1000);
    let edges = vec![
        Edge {
            from: 0,
            to: 1,
            id: 0,
            hours: reach.clone(),
        },
        Edge {
            from: 1,
            to: 2,
            id: 1,
            hours: reach.clone(),
        },
        Edge {
            from: 1,
            to: 10,
            id: 2,
            hours: join.clone(),
        },
    ];
    let search = water_search(0, &edges);
    assert_eq!(search.path(2).unwrap().hours, fraction(2, 3));
    assert_eq!(search.path(10).unwrap().hours, fraction(1, 2));
}

#[test]
fn limit_compares_before_rounding_and_includes_its_boundary() {
    let edges = vec![
        Edge {
            from: 0,
            to: 1,
            id: 1,
            hours: fraction(1, 1),
        },
        Edge {
            from: 1,
            to: 2,
            id: 2,
            hours: fraction(1, 1999),
        },
    ];
    let within = within_hours(0, &edges, 1);
    assert!(within.contains_key(&0));
    assert!(within.contains_key(&1));
    assert!(!within.contains_key(&2));
    assert_eq!(shown_hours(&fraction(2000, 1999)), BigInt::from(2));
}

#[test]
fn current_road_condition_changes_the_next_answer() {
    let rules_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/travel.toml");
    let rules = TravelRules::parse(&std::fs::read_to_string(rules_path).unwrap()).unwrap();
    let step = LandStep {
        length_mm: fraction(600_000, 1),
        rise_mm: 0,
        ground_from: 0,
        ground_to: 0,
    };
    let measure = LandMeasure::from_steps(&[step], 20);
    let way = LandWay {
        id: 1,
        from: 1,
        to: 2,
        forward: measure.clone(),
        backward: measure,
        wades: 0,
        fords: vec![],
        land_passable: true,
        tidal_length_m: None,
        tidal_wait_hours: 0,
    };
    let profile = &rules.profiles["cart"];
    let mut states = BTreeMap::from([(
        1,
        WayState {
            road: true,
            level: 0,
            condition: 1000,
        },
    )]);
    let first = land_edges(std::slice::from_ref(&way), &states, profile, &rules);
    assert_eq!(shortest_paths(1, &first)[&2].hours, fraction(1, 2));
    states.get_mut(&1).unwrap().condition = 0;
    let ruined = land_edges(std::slice::from_ref(&way), &states, profile, &rules);
    assert_eq!(shortest_paths(1, &ruined)[&2].hours, fraction(1, 1));
    states.get_mut(&1).unwrap().road = false;
    assert_eq!(
        land_edges(&[way], &states, profile, &rules)[0].hours,
        fraction(1, 1)
    );
}

/// CK-493 rule 6: a tidal stretch shut in every hour of its sample is not `land_passable`, so no edge is made over it; a place reached
/// both by it and by another way keeps the other way, and a tidal stretch with a wait is an edge of the walking time and the wait.
#[test]
fn a_tidal_stretch_that_never_opens_makes_no_edge_and_the_other_way_stands() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/travel.toml");
    let rules = TravelRules::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    let measure = LandMeasure::from_steps(&[], 20);
    let way = |id, tidal_length_m, tidal_wait_hours, land_passable| LandWay {
        id,
        from: 1,
        to: 2,
        forward: measure.clone(),
        backward: measure.clone(),
        wades: 0,
        fords: vec![],
        land_passable,
        tidal_length_m,
        tidal_wait_hours,
    };
    let profile = &rules.profiles["cart"];
    let states = BTreeMap::from([
        (
            1,
            WayState {
                road: false,
                level: 0,
                condition: 0,
            },
        ),
        (
            2,
            WayState {
                road: false,
                level: 0,
                condition: 0,
            },
        ),
    ]);
    // The tidal stretch alone, shut in the whole sample: no edge.
    let never = way(1, Some(0), 0, false);
    assert!(land_edges(std::slice::from_ref(&never), &states, profile, &rules).is_empty());
    // The tidal stretch of no length and a wait of 7 hours: an edge of 7 hours each way.
    let waits = way(1, Some(0), 7, true);
    let edges = land_edges(std::slice::from_ref(&waits), &states, profile, &rules);
    assert_eq!(edges.len(), 2);
    assert!(edges.iter().all(|edge| edge.hours == fraction(7, 1)));
    // Beside another way of the same two places, the shut stretch gives nothing and the other way is the route.
    let other = way(2, None, 0, true);
    let both = land_edges(&[never, other], &states, profile, &rules);
    assert_eq!(both.len(), 2);
    assert!(
        both.iter().all(|edge| edge.id / 2 == 1),
        "the other way's edges"
    );
    assert!(shortest_paths(1, &both).contains_key(&2));
}
