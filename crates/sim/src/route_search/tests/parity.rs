//! Rounding, tie order, goal stopping and sparse state numbers.

use super::*;

#[test]
fn a_time_is_rounded_once_to_whole_seconds_halves_up() {
    let seconds = |numer: i64, denom: i64| {
        whole_seconds(&ExactRatio::from_signed(
            i128::from(numer),
            i128::from(denom),
        ))
    };
    assert_eq!(seconds(0, 1), 0);
    // One second is 1/3600 of an hour: half a second is 1/7200, which rounds up; a little less rounds down.
    assert_eq!(seconds(1, 7200), 1);
    assert_eq!(seconds(1, 7201), 0);
    assert_eq!(seconds(3, 7200), 2, "one and a half rounds up to two");
    assert_eq!(seconds(5, 2), 9000);
    assert_eq!(seconds(1, 3), 1200);
}

/// A small graph with two ways from 0 to 3, one of two hops, one of one.
fn graph() -> Vec<ItineraryEdge> {
    vec![
        edge(0, 1, 0, (1, 1), &[10], false),
        edge(1, 3, 1, (1, 1), &[11], false),
        edge(0, 2, 2, (3, 2), &[20], false),
        edge(2, 3, 3, (1, 2), &[21], false),
        edge(0, 3, 4, (5, 2), &[30], false),
    ]
}

#[test]
fn a_search_gives_the_exact_searchs_itinerary_when_times_are_whole() {
    let edges = graph();
    let graph = SecondsGraph::new(&edges);
    let ours = itinerary_search_seconds(0, &edges, &graph, &[]);
    let exact = itinerary_search(0, &edges);
    for state in 0..4 {
        let (a, b) = (ours.path(state), exact.path(state));
        assert_eq!(
            a.as_ref().map(|path| (&path.legs, &path.edges)),
            b.as_ref().map(|path| (&path.legs, &path.edges)),
            "state {state}"
        );
    }
    // 0 -> 1 -> 3 takes 2 hours and 0 -> 2 -> 3 takes 2 hours, 0 -> 3 takes 2.5: a tie at 7200 s, broken by the fewer legs and then the
    // legs in the order they are travelled: [10, 11] before [20, 21].
    assert_eq!(ours.seconds(3), Some(7200));
    assert_eq!(ours.path(3).unwrap().legs, vec![10, 11]);
}

#[test]
fn a_tie_is_broken_by_the_existing_order_in_both_directions() {
    let edges = graph();
    let graph = SecondsGraph::new(&edges);
    let forward = itinerary_search_seconds(0, &edges, &graph, &[]);
    let reverse = itinerary_search_to_seconds(3, &edges, &graph, &[], &[], &[]);
    let exact = itinerary_search_to(3, &edges);
    assert_eq!(forward.path(3).unwrap().legs, vec![10, 11]);
    assert_eq!(reverse.path(0).unwrap().legs, vec![10, 11]);
    assert_eq!(reverse.path(0).unwrap().edges, exact.path(0).unwrap().edges);
}

#[test]
fn two_ways_within_the_rounding_of_each_other_are_one_time_and_the_order_chooses() {
    // 1/7201 of an hour apart is under half a second: both round to the same whole seconds, so the order decides, and the exact search
    // would have chosen the other way.
    let edges = vec![
        edge(0, 1, 0, (1, 1), &[40], false),
        edge(0, 1, 1, (7202, 7201), &[10], false),
    ];
    let graph = SecondsGraph::new(&edges);
    let seconds = edge_seconds::<Secs>(&edges);
    assert_eq!(seconds, vec![3600, 3600]);
    let ours = itinerary_search_seconds(0, &edges, &graph, &[]);
    assert_eq!(ours.path(1).unwrap().legs, vec![10]);
    assert_eq!(itinerary_search(0, &edges).path(1).unwrap().legs, vec![40]);
}

#[test]
fn a_search_stops_when_every_goal_is_final_and_settles_no_more_than_that() {
    // A line 0 - 1 - 2 - ... - 9, an hour each: the goals 2 and 3 are final after those two settle.
    let edges: Vec<ItineraryEdge> = (0..9)
        .map(|state| edge(state, state + 1, state, (1, 1), &[state], false))
        .collect();
    let graph = SecondsGraph::new(&edges);
    let all = itinerary_search_seconds(0, &edges, &graph, &[]);
    let some = itinerary_search_seconds(0, &edges, &graph, &[Goal::at(2), Goal::at(3)]);
    assert_eq!(all.settled(), 10);
    assert!(!all.stopped());
    assert!(some.stopped(), "it stopped before the end");
    assert!(some.settled() < all.settled(), "a far part was not worked");
    for goal in [2, 3] {
        assert_eq!(some.path(goal).unwrap().legs, all.path(goal).unwrap().legs);
        assert_eq!(some.seconds(goal), all.seconds(goal));
    }
    assert!(some.path(8).is_none());
    let reverse = itinerary_search_to_seconds(9, &edges, &graph, &[], &[], &[7, 6]);
    let reverse_all = itinerary_search_to_seconds(9, &edges, &graph, &[], &[], &[]);
    assert!(reverse.stopped() && reverse.settled() < reverse_all.settled());
    assert_eq!(
        reverse.path(7).unwrap().legs,
        reverse_all.path(7).unwrap().legs
    );
}

#[test]
fn a_goal_with_a_second_way_waits_for_nothing_shorter_than_it() {
    // State 5 is reached by a long own way (10 hours) and by a landing from state 1 (1 hour + a half hour transfer): the landing's
    // seconds are 5400, and the goal is final only once the next label is over them.
    let edges = vec![
        edge(0, 1, 0, (1, 1), &[1], false),
        edge(0, 2, 1, (2, 1), &[2], false),
        edge(2, 3, 2, (3, 1), &[3], false),
        edge(3, 5, 3, (5, 1), &[4], false),
    ];
    let graph = SecondsGraph::new(&edges);
    let goal = Goal {
        state: 5,
        via: Some((1, 1800)),
    };
    let search = itinerary_search_seconds(0, &edges, &graph, &[goal]);
    assert!(
        search.stopped(),
        "it stopped when nothing shorter than the landing was left"
    );
    assert_eq!(search.seconds(1), Some(3600));
    assert!(
        search.seconds(5).is_none(),
        "its own, longer way was never settled"
    );
}

#[test]
fn states_numbered_sparsely_cost_nothing_and_the_exact_search_still_runs_on_them() {
    // One edge from state 0 to the greatest u64: the tables of a search are as long as the states there are (two), not as the greatest
    // id, and the accepted exact search takes the same edges.
    let edges = vec![edge(0, u64::MAX, 7, (3, 2), &[5], false)];
    let graph = SecondsGraph::new(&edges);
    assert_eq!(graph.states(), 2);
    let ours = itinerary_search_seconds(0, &edges, &graph, &[Goal::at(u64::MAX)]);
    assert_eq!(ours.seconds(u64::MAX), Some(5400));
    assert_eq!(ours.path(u64::MAX).unwrap().edges, vec![7]);
    let reverse = itinerary_search_to_seconds(u64::MAX, &edges, &graph, &[], &[], &[0]);
    assert_eq!(reverse.path(0).unwrap().edges, vec![7]);
    let index = EdgeIndex::new(&edges);
    let exact = itinerary_search_indexed(0, &edges, &index, None);
    assert_eq!(exact.path(u64::MAX).unwrap().edges, vec![7]);
    // A start or a goal no edge has is numbered after the others and found, not an error.
    let alone = itinerary_search_seconds(99, &edges, &graph, &[Goal::at(99)]);
    assert_eq!(alone.seconds(99), Some(0));
    assert!(alone.path(u64::MAX).is_none());
}
