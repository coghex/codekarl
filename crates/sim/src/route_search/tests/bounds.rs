//! Very large rounded times, ford limits and wide-search parity.

use super::*;

/// Reviews 2 and 3: the order of the rounded times is the order the routes have beyond a `u64` of seconds. A delay the rules admit that
/// is over a `u64` of seconds (a tide of six thousand million thousand-hours) is its own number of seconds; two alternatives that differ
/// by an hour of it are not tied and the shorter is chosen (a tie would have let the leg keys choose the longer); two stretches each within
/// a `u64` whose sum is over it are not taken for short ones or tied with a longer pair; and only a time beyond a `u128` saturates, with no
/// panic. The accepted exact search takes the same routes in every case.
#[test]
fn the_order_of_the_rounded_times_holds_beyond_a_u64_of_seconds() {
    let huge = ExactRatio::from_integer(BigInt::from(6_000_000_000_000_000_i64) * 1000);
    assert_eq!(whole_seconds(&huge), 21_600_000_000_000_000_000_000);
    let beyond = ExactRatio::from_integer(BigInt::from(10).pow(40));
    assert_eq!(
        whole_seconds(&beyond),
        Secs::MAX,
        "only a u128 is saturated"
    );
    // Two single-leg alternatives, each over a u64 of seconds, an hour apart: the shorter has the later leg key and still wins.
    let alternatives = vec![
        edge(0, 1, 0, (6_000_000_000_000_001, 1), &[1], false),
        edge(0, 1, 1, (6_000_000_000_000_000, 1), &[2], false),
    ];
    let graph = SecondsGraph::new(&alternatives);
    let found = itinerary_search_seconds(0, &alternatives, &graph, &[Goal::at(1)]);
    assert_eq!(found.path(1).unwrap().edges, vec![1], "forward");
    assert_eq!(found.seconds(1), Some(6_000_000_000_000_000 * 3600));
    let reverse = itinerary_search_to_seconds(1, &alternatives, &graph, &[], &[], &[0]);
    assert_eq!(reverse.path(0).unwrap().edges, vec![1], "reverse");
    let index = EdgeIndex::new(&alternatives);
    let exact = itinerary_search_indexed(0, &alternatives, &index, None);
    assert_eq!(exact.path(1).unwrap().edges, vec![1], "the exact search");
    // Two pairs of stretches, each stretch within a u64 of seconds (3 x 10^15 hours is 1.08 x 10^19 seconds) and each pair's sum over
    // it: the pair that is an hour shorter wins though its leg keys are the later ones.
    let stretch = 3_000_000_000_000_000_i64;
    let pairs = vec![
        edge(0, 1, 0, (stretch, 1), &[5], false),
        edge(1, 3, 1, (stretch, 1), &[6], false),
        edge(0, 2, 2, (stretch + 1, 1), &[1], false),
        edge(2, 3, 3, (stretch + 1, 1), &[2], false),
    ];
    let seconds_each = u128::try_from(stretch).unwrap() * 3600;
    assert!(
        seconds_each < u128::from(u64::MAX) && 2 * seconds_each > u128::from(u64::MAX),
        "each stretch fits a u64 of seconds and a pair's sum does not"
    );
    let graph = SecondsGraph::new(&pairs);
    let found = itinerary_search_seconds(0, &pairs, &graph, &[Goal::at(3)]);
    assert_eq!(found.path(3).unwrap().edges, vec![0, 1], "forward");
    assert_eq!(
        found.seconds(3),
        Some(2 * u128::try_from(stretch).unwrap() * 3600)
    );
    let reverse = itinerary_search_to_seconds(3, &pairs, &graph, &[], &[], &[0]);
    assert_eq!(reverse.path(0).unwrap().edges, vec![0, 1], "reverse");
    let index = EdgeIndex::new(&pairs);
    let exact = itinerary_search_indexed(0, &pairs, &index, None);
    assert_eq!(exact.path(3).unwrap().edges, vec![0, 1], "the exact search");
}

/// The hours of a land leg of no length with `fords` fords of the widest width at the highest rate the rules parse
/// (`ford_per_metre_thousandths` and a width in tenths of a metre, both `i64::MAX`), as `land_leg_hours` adds them.
fn widest_fords(fords: i64) -> ExactRatio {
    let widest = BigInt::from(i64::MAX);
    ExactRatio::new(
        BigInt::from(fords) * (&widest * &widest / BigInt::from(10)),
        BigInt::from(1000),
    )
}

/// Review 4: a ford's width times the rate is a delay of its own, and twelve of the widest at the highest rate are over a `u128` of
/// seconds (3.7 x 10^38). A graph with such an edge does not fit: it says so, and the searches of the game take the exact search, which
/// orders by exact hours. Two parallel edges of twelve and thirteen such fords tie in any capped time and the leg keys would choose the
/// longer; the accepted exact search takes the twelve.
#[test]
fn a_graph_whose_seconds_do_not_fit_a_u128_says_so_and_the_exact_order_is_the_accepted_one() {
    let (thirteen, twelve) = (widest_fords(13), widest_fords(12));
    assert!(
        exact_seconds(&twelve) > BigInt::from(Secs::MAX),
        "twelve fords alone are over a u128"
    );
    let parallel = vec![
        ItineraryEdge {
            from: 0,
            to: 1,
            id: 0,
            hours: thirteen,
            leg_ids: vec![1],
            water_step: false,
        },
        ItineraryEdge {
            from: 0,
            to: 1,
            id: 1,
            hours: twelve,
            leg_ids: vec![2],
            water_step: false,
        },
    ];
    let graph = SecondsGraph::new(&parallel);
    assert!(!graph.fits(), "the graph does not fit");
    let index = EdgeIndex::new(&parallel);
    let exact = itinerary_search_indexed(0, &parallel, &index, None);
    assert_eq!(
        exact.path(1).unwrap().edges,
        vec![1],
        "the exact search takes the twelve fords"
    );
    // Many edges each within a u128 whose sum is over it do not fit either; extras named to the graph count.
    let each = ExactRatio::from_integer(BigInt::from(Secs::MAX / 3) / BigInt::from(3600));
    let chain: Vec<ItineraryEdge> = (0..4)
        .map(|at| edge(at, at + 1, at, (0, 1), &[at], false))
        .map(|mut edge| {
            edge.hours = each.clone();
            edge
        })
        .collect();
    assert!(
        !SecondsGraph::new(&chain).fits(),
        "four edges of a third of a u128 sum over it"
    );
    let mut small = SecondsGraph::new(&chain[..2]);
    assert!(small.fits());
    small.reserve([&each, &each]);
    assert!(!small.fits(), "the extra transitions named count");
}

/// Review 4, with the rules' own weights: the rate the rules parse (a TOML integer, at most `i64::MAX`) and a ford width as wide, put through
/// `land_leg_hours` for twelve and thirteen fords, are over a `u128` of seconds each and the graph of the two parallel edges does not fit.
#[test]
fn the_land_leg_hours_of_the_widest_fords_at_the_highest_rate_do_not_fit() {
    use crate::travel::{LandMeasure, TravelRules, land_leg_hours};
    let rules = TravelRules {
        screen_margin_hours: 0,
        climb_thousandths: 20,
        ground: BTreeMap::new(),
        wade_thousandths: 0,
        ford_thousandths: 0,
        ford_per_metre_thousandths: u64::try_from(i64::MAX).unwrap(),
        transfer_thousandths: 0,
        tide: crate::tide::TideRules {
            twice_daily_gain_thousandths: 0,
            open_thousandths: 0,
            components: Vec::new(),
        },
        cosine: None,
        profiles: BTreeMap::new(),
    };
    let measure = LandMeasure::from_steps(&[], 20);
    let hours = |fords: usize| {
        land_leg_hours(
            &measure,
            0,
            &ExactRatio::from(1000),
            1000,
            0,
            &vec![u64::try_from(i64::MAX).unwrap(); fords],
            &rules,
        )
    };
    let parallel = vec![
        edge_of(0, 1, 0, hours(13), 1),
        edge_of(0, 1, 1, hours(12), 2),
    ];
    assert!(
        exact_seconds(&parallel[1].hours) > BigInt::from(Secs::MAX),
        "twelve fords are over a u128 of seconds"
    );
    assert!(!SecondsGraph::new(&parallel).fits());
    let index = EdgeIndex::new(&parallel);
    assert_eq!(
        itinerary_search_indexed(0, &parallel, &index, None)
            .path(1)
            .unwrap()
            .edges,
        vec![1]
    );
}

fn edge_of(from: u64, to: u64, id: u64, hours: ExactRatio, leg: u64) -> ItineraryEdge {
    ItineraryEdge {
        from,
        to,
        id,
        hours,
        leg_ids: vec![leg],
        water_step: false,
    }
}

/// Review 5: the wide search (integers of any size) takes the same route as the `u128` search, with the same rounded edge weights, tie
/// order and seconds, wherever both hold; it also holds the graph the `u128` cannot.
#[test]
fn the_wide_search_takes_the_same_route_and_seconds_as_the_u128_search_where_both_hold() {
    let stretch = 3_000_000_000_000_000_i64;
    let graphs: Vec<Vec<ItineraryEdge>> = vec![
        vec![
            edge(0, 1, 0, (6_000_000_000_000_001, 1), &[1], false),
            edge(0, 1, 1, (6_000_000_000_000_000, 1), &[2], false),
        ],
        vec![
            edge(0, 1, 0, (stretch, 1), &[5], false),
            edge(1, 3, 1, (stretch, 1), &[6], false),
            edge(0, 2, 2, (stretch + 1, 1), &[1], false),
            edge(2, 3, 3, (stretch + 1, 1), &[2], false),
        ],
        vec![
            edge(0, 1, 0, (7, 2), &[1], true),
            edge(1, 2, 1, (1, 3), &[2], true),
            edge(0, 2, 2, (23, 6), &[3], false),
            edge(2, 3, 3, (5, 7), &[4], false),
        ],
    ];
    for edges in &graphs {
        let narrow = SecondsGraph::new(edges);
        let wide = SecondsGraph::<BigInt>::build(edges);
        let last = edges.iter().map(|edge| edge.to).max().unwrap();
        let (a, b) = (
            itinerary_search_seconds(0, edges, &narrow, &[Goal::at(last)]),
            itinerary_search_seconds(0, edges, &wide, &[Goal::at(last)]),
        );
        let (pa, pb) = (a.path(last).unwrap(), b.path(last).unwrap());
        assert_eq!((pa.edges, pa.legs, pa.hours), (pb.edges, pb.legs, pb.hours));
        assert_eq!(
            BigInt::from(a.seconds(last).unwrap()),
            b.seconds(last).unwrap()
        );
        let (ra, rb) = (
            itinerary_search_to_seconds(last, edges, &narrow, &[], &[], &[0]),
            itinerary_search_to_seconds(last, edges, &wide, &[], &[], &[0]),
        );
        let (pa, pb) = (ra.path(0).unwrap(), rb.path(0).unwrap());
        assert_eq!((pa.edges, pa.legs, pa.hours), (pb.edges, pb.legs, pb.hours));
    }
    // And the graph a u128 cannot hold: the twelve fords win, as the exact search has them.
    let parallel = vec![
        edge_of(0, 1, 0, widest_fords(13), 1),
        edge_of(0, 1, 1, widest_fords(12), 2),
    ];
    let wide = SecondsGraph::<BigInt>::build(&parallel);
    let found = itinerary_search_seconds(0, &parallel, &wide, &[Goal::at(1)]);
    assert_eq!(found.path(1).unwrap().edges, vec![1]);
    assert!(found.seconds(1).unwrap() > BigInt::from(Secs::MAX));
}
