//! Forward and reverse itinerary search and indexing tests.

use super::*;
use std::{cmp::Reverse, collections::BinaryHeap};

#[test]
fn itinerary_search_counts_a_whole_water_way_as_one_leg() {
    let edge = |from, to, id, time, legs: Vec<u64>, water| ItineraryEdge {
        from,
        to,
        id,
        hours: time,
        leg_ids: legs,
        water_step: water,
    };
    let edges = vec![
        edge(0, 1, 0, fraction(1, 1), vec![10], false),
        edge(0, 2, 1, fraction(0, 1), vec![20, 21], false),
        edge(2, 3, 2, fraction(1, 2), vec![], true),
        edge(3, 4, 3, fraction(1, 2), vec![], true),
        edge(4, 1, 4, fraction(0, 1), vec![22], false),
    ];
    let paths = itinerary_search(0, &edges);
    assert_eq!(paths.path(1).unwrap().legs, vec![10]);
    assert_eq!(paths.path(4).unwrap().legs, vec![20, 21]);
    assert_eq!(paths.path(4).unwrap().edges, vec![1, 2, 3]);
}

#[test]
fn itinerary_water_ties_do_not_loop_on_zero_time_joins() {
    let edge = |from, to, id, hours| ItineraryEdge {
        from,
        to,
        id,
        hours,
        leg_ids: vec![],
        water_step: true,
    };
    let edges = vec![
        edge(3, 2, 0, fraction(1, 1)),
        edge(2, 1, 1, fraction(0, 1)),
        edge(1, 2, 2, fraction(0, 1)),
        edge(1, 4, 3, fraction(1, 1)),
        edge(2, 4, 4, fraction(1, 1)),
    ];
    let paths = itinerary_search(3, &edges);
    assert_eq!(paths.path(2).unwrap().edges, [0]);
    assert_eq!(paths.path(4).unwrap().edges, [0, 4]);
    let equal = vec![
        edge(0, 2, 0, fraction(1, 1)),
        edge(0, 1, 1, fraction(1, 1)),
        edge(1, 4, 2, fraction(1, 1)),
        edge(2, 4, 3, fraction(1, 1)),
    ];
    assert_eq!(itinerary_search(0, &equal).path(4).unwrap().edges, [1, 2]);
}

/// CK-460: a search stopped at a frontier settles exactly the states whose quickest time is at most the frontier (the states at it
/// included, whatever the order of ties and the zero-time joins that reach them) with the itinerary a complete search gives them,
/// forward and reverse, and says it stopped; a frontier past every state gives the complete search.
#[test]
fn a_search_stopped_at_a_frontier_settles_the_states_at_or_under_it_as_a_complete_search_does() {
    let edge = |from, to, id, hours, legs: &[u64], water| ItineraryEdge {
        from,
        to,
        id,
        hours,
        leg_ids: legs.to_vec(),
        water_step: water,
    };
    // Ties on time and on legs, zero-time joins, two ways of equal time to the state at the frontier, and states beyond it.
    let edges = vec![
        edge(0, 1, 0, fraction(1, 1), &[3], false),
        edge(0, 2, 1, fraction(1, 1), &[1], false),
        edge(1, 3, 2, fraction(0, 1), &[], true),
        edge(2, 3, 3, fraction(0, 1), &[], true),
        edge(3, 4, 4, fraction(1, 1), &[5], false),
        edge(1, 4, 5, fraction(1, 1), &[4], false),
        edge(4, 5, 6, fraction(2, 1), &[6], false),
        edge(3, 6, 7, fraction(7, 3), &[7], false),
        edge(6, 0, 8, fraction(1, 1), &[8], false),
    ];
    let complete = itinerary_search(0, &edges);
    let complete_to = itinerary_search_to(0, &edges);
    for numerator in 0..14 {
        let frontier = fraction(numerator, 3);
        let near = itinerary_search_within(0, &edges, Some(&frontier));
        let near_to = itinerary_search_to_within(0, &edges, &[], Some(&frontier));
        let mut over = false;
        for state in 0..8 {
            let (found, exact) = (near.path(state), complete.path(state));
            match exact {
                Some(exact) if exact.hours <= frontier => {
                    let found = found.expect("a state at or under the frontier is settled");
                    assert_eq!(
                        (&found.hours, &found.legs, &found.edges),
                        (&exact.hours, &exact.legs, &exact.edges),
                        "state {state} at frontier {frontier}"
                    );
                }
                Some(_) => {
                    over = true;
                    assert!(found.is_none(), "state {state} is over {frontier}");
                }
                None => assert!(found.is_none()),
            }
            let (found, exact) = (near_to.path(state), complete_to.path(state));
            match exact {
                Some(exact) if exact.hours <= frontier => {
                    let found = found.expect("a state at or under the frontier is settled");
                    assert_eq!(
                        (&found.hours, &found.legs, &found.edges),
                        (&exact.hours, &exact.legs, &exact.edges)
                    );
                }
                Some(_) | None => assert!(found.is_none()),
            }
        }
        assert_eq!(
            near.frontier().is_some(),
            over,
            "the search says it stopped exactly when a state is left over at {frontier}"
        );
    }
    let past = fraction(100, 1);
    assert!(
        itinerary_search_within(0, &edges, Some(&past))
            .frontier()
            .is_none(),
        "a search that runs out of states before its frontier is complete"
    );
}

/// CK-460: the search as it was before its edges were indexed and its labels left unbuilt when a float showed they could not win:
/// every edge made a label, and every label was kept only if it beat the one held.
fn reference_search(start: u64, edges: &[ItineraryEdge]) -> BTreeMap<u64, (ExactRatio, Vec<u64>)> {
    type Key = (ExactRatio, usize, Vec<u64>, usize, u64, u64);
    let initial: Key = (fraction(0, 1), 0, Vec::new(), 0, start, 0);
    let mut pending = BTreeMap::from([(start, initial.clone())]);
    let mut queue = BinaryHeap::from([Reverse((initial, start))]);
    let mut best: BTreeMap<u64, Key> = BTreeMap::new();
    while let Some(Reverse((key, node))) = queue.pop() {
        if best.contains_key(&node) || pending.get(&node) != Some(&key) {
            continue;
        }
        pending.remove(&node);
        for edge in edges.iter().filter(|edge| edge.from == node) {
            if best.contains_key(&edge.to) {
                continue;
            }
            let mut legs = key.2.clone();
            legs.extend_from_slice(&edge.leg_ids);
            let steps = if edge.water_step { key.3 + 1 } else { 0 };
            let candidate = (&key.0 + &edge.hours, legs.len(), legs, steps, node, edge.id);
            if pending.get(&edge.to).is_none_or(|old| candidate < *old) {
                pending.insert(edge.to, candidate.clone());
                queue.push(Reverse((candidate, edge.to)));
            }
        }
        best.insert(node, key);
    }
    best.keys()
        .map(|&state| {
            let mut chain = Vec::new();
            let mut at = state;
            while at != start {
                let (_, _, _, _, previous, edge) = &best[&at];
                chain.push(*edge);
                at = *previous;
            }
            chain.reverse();
            (state, (best[&state].0.clone(), chain))
        })
        .collect()
}

/// CK-460: on graphs of many shapes, with zero-time edges, ties, water steps and times of every size, the search that indexes its
/// edges and leaves out a label a float shows cannot win gives every state the time, legs and transitions the reference gives it, and
/// so does the search into a state; and a frontier search agrees with it up to the frontier.
#[test]
fn the_indexed_search_gives_the_states_of_the_unindexed_one_on_many_graphs() {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move |most: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % most
    };
    for round in 0..60 {
        let states = 4 + next(40);
        let count = states + next(states * 4);
        let mut edges = Vec::new();
        for id in 0..count {
            let (from, to) = (next(states), next(states));
            if from == to {
                continue;
            }
            // Times of every size: none, whole, small ratios, and ratios whose parts exceed what a float keeps.
            let hours = match next(5) {
                0 => fraction(0, 1),
                1 => fraction(i64::try_from(next(6)).unwrap(), 1),
                2 => fraction(
                    i64::try_from(next(500) + 1).unwrap(),
                    i64::try_from(next(90) + 1).unwrap(),
                ),
                3 => ExactRatio::new(
                    BigInt::from(next(1 << 60) + 1) * BigInt::from(next(1 << 60) + 1),
                    BigInt::from(next(1 << 60) + 1) * BigInt::from(next(1 << 40) + 1),
                ),
                _ => fraction(i64::try_from(next(10) + 1).unwrap(), 4),
            };
            let legs: Vec<u64> = (0..next(3)).map(|_| next(8)).collect();
            edges.push(ItineraryEdge {
                from,
                to,
                id,
                hours,
                leg_ids: legs,
                water_step: next(3) == 0,
            });
        }
        let search = itinerary_search(0, &edges);
        let reference = reference_search(0, &edges);
        for state in 0..states {
            match (search.path(state), reference.get(&state)) {
                (Some(found), Some((hours, chain))) => {
                    assert_eq!(
                        (&found.hours, &found.edges),
                        (hours, chain),
                        "round {round}, state {state}"
                    );
                }
                (None, None) => {}
                _ => panic!(
                    "round {round}: state {state} is reached by one search and not the other"
                ),
            }
        }
        // The search into a state, and a frontier, agree with the complete forward search on the times of the states they settle.
        let into = itinerary_search_to(0, &edges);
        let frontier = fraction(i64::try_from(next(60)).unwrap(), 7);
        let near = itinerary_search_within(0, &edges, Some(&frontier));
        for state in 0..states {
            if let Some(path) = search.path(state)
                && path.hours <= frontier
            {
                let found = near.path(state).expect("settled at or under the frontier");
                assert_eq!((found.hours, found.edges), (path.hours, path.edges));
            }
            if let Some(path) = into.path(state) {
                // The way into the target from this state takes the time the forward search from this state takes.
                let forward = itinerary_search(state, &edges).path(0).expect("reached");
                assert_eq!(path.hours, forward.hours, "round {round}, state {state}");
            }
        }
    }
}

#[test]
fn itinerary_compares_exact_times_before_display_and_orders_equal_legs() {
    let edge = |to, id, hours, leg| ItineraryEdge {
        from: 0,
        to,
        id,
        hours,
        leg_ids: vec![leg],
        water_step: false,
    };
    let paths = itinerary_search(
        0,
        &[
            edge(1, 0, fraction(1001, 1000), 1),
            edge(1, 1, fraction(2000, 1999), 9),
            edge(2, 2, fraction(1, 1), 5),
            edge(2, 3, fraction(1, 1), 2),
        ],
    );
    assert_eq!(paths.path(1).unwrap().edges, [1]);
    assert_eq!(shown_hours(&paths.path(1).unwrap().hours), BigInt::from(2));
    assert_eq!(paths.path(2).unwrap().edges, [3]);
}

fn plain_edge(from: u64, to: u64, id: u64, hours: i64, legs: &[u64], water: bool) -> ItineraryEdge {
    ItineraryEdge {
        from,
        to,
        id,
        hours: fraction(hours, 1),
        leg_ids: legs.to_vec(),
        water_step: water,
    }
}

#[test]
fn the_search_into_a_state_breaks_equal_ways_in_the_order_they_are_travelled() {
    // Two ways from 0 to 3 of equal time and equal length, whose legs are [1, 9] and [2, 3] in the order travelled. The forward search
    // takes the first; a search from 3 over the edges turned round would compare [9, 1] with [3, 2] and take the second.
    let edges = [
        plain_edge(0, 1, 10, 1, &[1], false),
        plain_edge(1, 3, 11, 1, &[9], false),
        plain_edge(0, 2, 12, 1, &[2], false),
        plain_edge(2, 3, 13, 1, &[3], false),
    ];
    let forward = itinerary_search(0, &edges).path(3).unwrap();
    assert_eq!(
        (forward.legs.clone(), forward.edges.clone()),
        (vec![1, 9], vec![10, 11])
    );
    let into = itinerary_search_to(3, &edges).path(0).unwrap();
    assert_eq!(
        (into.legs, into.edges, into.hours),
        (forward.legs, forward.edges, forward.hours)
    );
}

#[test]
fn the_search_into_a_state_gives_each_state_the_time_and_the_legs_a_forward_search_from_it_gives() {
    // Small graphs with many ties (hours of 0 to 2, a few leg keys, some water steps), each state read against its own forward search:
    // the same exact time and the same legs in the order travelled (the edges between may differ among ways of equal time and legs).
    let mut seed = 0x2545_f491_u64;
    let mut roll = move |below: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % below
    };
    for _ in 0..60 {
        let nodes = 6 + roll(3);
        let mut edges = Vec::new();
        for id in 0..(nodes * 3) {
            let (from, to) = (roll(nodes), roll(nodes));
            if from == to {
                continue;
            }
            let legs: Vec<u64> = (0..roll(3)).map(|_| roll(12)).collect();
            // A transition that starts no leg and takes no time never ties two ways in the game.
            let hours = i64::try_from(roll(3)).unwrap() + i64::from(legs.is_empty());
            edges.push(plain_edge(from, to, id, hours, &legs, roll(2) == 0));
        }
        let target = roll(nodes);
        let into = itinerary_search_to(target, &edges);
        for start in 0..nodes {
            let forward = itinerary_search(start, &edges).path(target);
            let reverse = into.path(start);
            assert_eq!(
                forward.as_ref().map(|path| (&path.hours, &path.legs)),
                reverse.as_ref().map(|path| (&path.hours, &path.legs)),
                "from {start} to {target} over {edges:?}"
            );
        }
    }
}

#[test]
fn equal_time_water_ways_into_a_landing_have_the_forward_time_and_legs_and_the_reverse_tie_rule_is_fixed()
 {
    // One water step of two hours, or two of one hour each, into the same landing (the shape the application builds: water steps
    // start no leg, the landing starts one). A forward search keeps the direct step; the search into the landing has its own fixed
    // rule among such ways, and either way is two hours and the landing's leg. What it chooses is the same every time.
    let edges = [
        plain_edge(0, 2, 0, 2, &[], true),
        plain_edge(0, 1, 1, 1, &[], true),
        plain_edge(1, 2, 2, 1, &[], true),
        plain_edge(2, 3, 3, 0, &[7], false),
    ];
    let forward = itinerary_search(0, &edges).path(3).unwrap();
    assert_eq!(forward.edges, [0, 3]);
    let first = itinerary_search_to(3, &edges).path(0).unwrap();
    let again = itinerary_search_to(3, &edges).path(0).unwrap();
    assert_eq!((&first.hours, &first.legs), (&forward.hours, &forward.legs));
    assert_eq!(first.hours, fraction(2, 1));
    assert!(
        first.edges == [0, 3] || first.edges == [1, 2, 3],
        "{:?}",
        first.edges
    );
    assert_eq!(first.edges, again.edges, "the rule is fixed");
}
