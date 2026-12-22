//! CK-478: routes found fast, on every core, kept in one store.
//!
//! The cases read what the store holds and what the searches settled from the store's own contents and from the tally the network
//! keeps (never from timing). They run on the fixture network and on the shipped scenario.

use std::collections::BTreeMap;
use std::sync::Arc;

use ck_economy::{Modes, Party, Way, Ways};
use ck_sim::Canonical;
use ck_sim::exact_ratio::ExactRatio;
use ck_sim::travel::{TravelRules, WayState};

use super::{NetworkWays, Reach, SearchWatch, TradeNetwork};
use crate::game::travel::TransitionGraph;

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load(scenario_dir: &str) -> (ck_map::Scenario, TravelRules, BTreeMap<u64, WayState>) {
    let scenario = ck_map::load_scenario(root().join(scenario_dir)).unwrap();
    let rules = TravelRules::parse(
        &std::fs::read_to_string(root().join("assets/game/travel.toml")).unwrap(),
    )
    .unwrap();
    let states = super::starting_states(&scenario);
    (scenario, rules, states)
}

fn fixture() -> (ck_map::Scenario, TravelRules, BTreeMap<u64, WayState>) {
    load("crates/map/tests/network/scenarios/fixture")
}

fn shipped() -> (ck_map::Scenario, TravelRules, BTreeMap<u64, WayState>) {
    load("assets/scenarios/ireland-768")
}

/// The distance the cases that do not set one work with, in kilometres: far enough for every pair of the shipped scenario's cases.
const WIDE_KM: u64 = 250;

fn network(scenario: ck_map::Scenario, rules: TravelRules, reach_km: u64) -> Arc<TradeNetwork> {
    // The cases that use this read the store's distance and the quick first test one at a time: a top speed no limit's distance can fail to
    // cover keeps a look's first filter (CK-487 rule 4) out of the way. The cases of that filter work the distance out from the rules.
    let reach = Reach::fixed(u64::MAX / 4, 2000, Some(reach_km * 1000));
    Arc::new(TradeNetwork {
        scenario,
        rules,
        neighbours: BTreeMap::new(),
        radius_m: 2000,
        reach,
    })
}

fn ways_of(
    scenario: &ck_map::Scenario,
    rules: &TravelRules,
    states: &BTreeMap<u64, WayState>,
) -> (NetworkWays, SearchWatch) {
    ways_reaching(scenario, rules, states, WIDE_KM)
}

/// The routes of a network whose store's distance is `reach_km` kilometres.
fn ways_reaching(
    scenario: &ck_map::Scenario,
    rules: &TravelRules,
    states: &BTreeMap<u64, WayState>,
    reach_km: u64,
) -> (NetworkWays, SearchWatch) {
    let watch = SearchWatch::default();
    let mut ways = NetworkWays::new(
        network(scenario.clone(), rules.clone(), reach_km),
        Some(Arc::clone(&watch)),
    );
    ways.begin(states.clone()).unwrap();
    (ways, watch)
}

fn counts(watch: &SearchWatch) -> super::SearchCounts {
    watch.lock().unwrap().clone()
}

/// The exact hours of a path: the sum of the exact hours of its transitions, the terminal landing a search adds (a boat alone's) read from
/// that search's own transition data.
fn exact_hours(
    graph: &TransitionGraph,
    routes: &crate::game::travel::Routes,
    path: &ck_sim::travel::ItineraryPath,
) -> ExactRatio {
    let edges = graph.edges();
    let mut total = ExactRatio::ZERO;
    for id in &path.edges {
        if let Some(edge) = usize::try_from(*id).ok().and_then(|id| edges.get(id)) {
            total += &edge.hours;
        } else {
            total += routes
                .extra_hours(*id)
                .expect("a transition the graph does not hold is a landing the search added");
        }
    }
    total
}

/// Whether a path ends with a terminal landing the search added to the graph's transitions.
fn ends_with_a_landing(graph: &TransitionGraph, path: &ck_sim::travel::ItineraryPath) -> bool {
    path.edges
        .iter()
        .any(|id| usize::try_from(*id).is_ok_and(|id| id >= graph.edges().len()))
}

/// The route of every goal a search of whole seconds gives is, in exact hours at walking pace, no longer than the exact search's quickest
/// plus one second for each transition of the longer of the two; it follows that where the exact quickest is the only route within
/// that margin it is the route chosen. Returns the pairs checked and those where the two routes are not the same.
fn good_path(ways: &mut NetworkWays, kind_wanted: impl Fn(&Party) -> bool) -> (u64, u64, u64) {
    let (mut checked, mut differ, mut landings) = (0_u64, 0_u64, 0_u64);
    for (party, key) in ways
        .kinds()
        .into_iter()
        .filter(|(party, _)| kind_wanted(party))
    {
        let graph = ways.graph(&key, &party).unwrap();
        let places = ways.places.clone();
        for (name, node) in &places {
            let near = ways.neighbourhood(name).to_vec();
            let both_goals = NetworkWays::goals_of(&graph, *node, &near).unwrap();
            for backward in [false, true] {
                let goals = &both_goals[usize::from(backward)];
                if goals.is_empty() {
                    continue;
                }
                let (chosen, exact) = if backward {
                    (
                        TransitionGraph::reverse_seconds(&graph, *node, goals).unwrap(),
                        TransitionGraph::reverse(&graph, *node, None, &[]).unwrap(),
                    )
                } else {
                    (
                        TransitionGraph::forward_seconds(&graph, *node, goals).unwrap(),
                        TransitionGraph::forward(&graph, *node, None, &[]).unwrap(),
                    )
                };
                for goal in goals {
                    let (Some(ours), Some(theirs)) = (chosen.to(*goal), exact.to(*goal)) else {
                        panic!("{key:?} {name} -> {goal}: a goal with no route");
                    };
                    let margin = ExactRatio::new(
                        i64::try_from(ours.edges.len().max(theirs.edges.len()))
                            .unwrap()
                            .into(),
                        3600.into(),
                    );
                    let (long, short) = (
                        exact_hours(&graph, &chosen, ours),
                        exact_hours(&graph, &exact, theirs),
                    );
                    landings += u64::from(ends_with_a_landing(&graph, ours));
                    assert!(
                        long <= &short + margin,
                        "{key:?} {name} -> {goal} backward {backward}: the route chosen takes {long} h, the exact quickest {short} h"
                    );
                    checked += 1;
                    differ += u64::from(ours.edges != theirs.edges);
                }
            }
        }
    }
    (checked, differ, landings)
}

/// CK-478 rule 1, on the fixture network: for every home, kind and place, in both directions.
#[test]
fn the_route_chosen_on_whole_seconds_is_a_good_path_on_the_fixture_network() {
    let (scenario, rules, states) = fixture();
    let (mut ways, _) = ways_of(&scenario, &rules, &states);
    let (checked, _, _) = good_path(&mut ways, |_| true);
    assert!(checked > 20, "{checked} routes were compared");
}

/// The same on the shipped scenario for five homes spread over the island and every kind.
#[test]
fn app_long_the_route_chosen_on_whole_seconds_is_a_good_path_on_the_shipped_scenario() {
    let (scenario, rules, states) = shipped();
    let (mut ways, _) = ways_of(&scenario, &rules, &states);
    let all = ways.places.clone();
    let step = all.len() / 5;
    ways.places = (0..5).map(|index| all[index * step].clone()).collect();
    let (checked, differ, _) = good_path(&mut ways, |_| true);
    assert!(checked > 500, "{checked} routes were compared");
    assert!(differ <= checked, "{differ} of {checked} routes differ");
}

/// CK-478 rule 1, the routes of a boat alone, which end with a terminal landing a search adds to the graph's transitions: compared in exact
/// hours, the landing read from the search's own transition data, on every sixth place of the island.
#[test]
fn app_long_a_route_that_ends_with_a_terminal_landing_is_a_good_path_in_exact_hours() {
    let (scenario, rules, states) = shipped();
    let (mut ways, _) = ways_of(&scenario, &rules, &states);
    ways.places = ways.places.clone().into_iter().step_by(6).collect();
    let (checked, _, landings) = good_path(&mut ways, |party| party.boat_only);
    assert!(
        checked > 20,
        "{checked} routes of a boat alone were compared"
    );
    assert!(
        landings > 0,
        "{landings} of them end with a terminal landing"
    );
}

/// What the store holds of the usual routes, flattened to values: for each search (in key order) the route of every place.
/// One route of a snapshot: the node, the legs, the transitions and the hours.
type Row = (u64, Vec<u64>, Vec<u64>, ExactRatio);

fn snapshot(ways: &NetworkWays) -> Vec<(String, Vec<Row>)> {
    let nodes: Vec<u64> = ways.places.iter().map(|(_, node)| *node).collect();
    ways.store()
        .usual_keys()
        .into_iter()
        .map(|key| {
            let routes = ways.store().usual(&key).unwrap();
            let rows = nodes
                .iter()
                .filter_map(|node| {
                    routes.to(*node).map(|path| {
                        (
                            *node,
                            path.legs.clone(),
                            path.edges.clone(),
                            path.hours.clone(),
                        )
                    })
                })
                .collect();
            (format!("{key:?}"), rows)
        })
        .collect()
}

/// CK-478 rule 5: the store prepared with one thread and with eight holds the same routes in the same order, and so does a second
/// preparation.
#[test]
fn the_store_is_the_same_whatever_the_number_of_threads_and_on_a_second_preparation() {
    let (scenario, rules, states) = fixture();
    let prepared = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let (mut ways, _) = ways_of(&scenario, &rules, &states);
        pool.install(|| ways.prepare().unwrap());
        snapshot(&ways)
    };
    let one = prepared(1);
    assert!(!one.is_empty(), "the store holds searches");
    assert!(one.iter().any(|(_, rows)| !rows.is_empty()), "and routes");
    assert_eq!(one, prepared(8), "one thread and eight give the same store");
    assert_eq!(one, prepared(3), "and three");
    // A second preparation of the same game, and the same preparation worked again after a stretch changed and came back.
    let (mut ways, _) = ways_of(&scenario, &rules, &states);
    ways.prepare().unwrap();
    let first = snapshot(&ways);
    let mut worn = states.clone();
    for way in worn.values_mut() {
        way.condition = way.condition.saturating_sub(1);
    }
    ways.begin(worn).unwrap();
    assert_eq!(
        ways.store().searches(),
        0,
        "a changed state drops the usual routes"
    );
    ways.begin(states.clone()).unwrap();
    ways.prepare().unwrap();
    assert_eq!(
        first,
        snapshot(&ways),
        "a second preparation holds the same routes"
    );
    assert_eq!(first, one);
}

fn party(profile: &str) -> Party {
    Party {
        profile: profile.to_owned(),
        boat_only: false,
    }
}

/// Two places of the shipped island a day or two apart on foot, whose way has legs once trimmed.
fn a_pair() -> (&'static str, &'static str) {
    ("tara", "clonmacnoise")
}

/// CK-478 rule 3: a way asked twice is trimmed once, and what is trimmed is read from the store.
#[test]
fn a_way_asked_twice_is_trimmed_once() {
    let (scenario, rules, states) = shipped();
    let (mut ways, watch) = ways_of(&scenario, &rules, &states);
    let (home, other) = a_pair();
    let first = ways
        .journey(home, other, &party("cart"), Modes::LAND, Way::Out)
        .unwrap()
        .expect("a way");
    let (trims, trimmed) = (counts(&watch).clips, ways.store().trims());
    assert_eq!((trims, trimmed), (1, 1), "the first ask trims the route");
    let again = ways
        .journey(home, other, &party("cart"), Modes::LAND, Way::Out)
        .unwrap()
        .expect("a way");
    assert_eq!(again, first, "the second ask reads the same route");
    assert_eq!(counts(&watch).clips, 1, "and trims nothing");
    assert_eq!(ways.store().trims(), 1);
    assert_eq!(counts(&watch).journeys, 2, "both were ways asked for");
    // The way back is another way: trimmed on its own.
    let back = ways
        .journey(home, other, &party("cart"), Modes::LAND, Way::Back)
        .unwrap();
    assert!(back.is_some());
    assert_eq!(counts(&watch).clips, 2);
}

/// CK-478 rule 3, review 1: the way the chooser evaluates and then freezes is cut once. The real sequence is `journey` for every
/// candidate and `freeze` for the one chosen: the freeze makes the legs again, with their geometry, from the cut the evaluation made, and
/// its legs take the time of the evaluated way and end where it ends.
#[test]
fn a_way_that_is_evaluated_and_then_frozen_is_cut_once_and_is_the_same_way() {
    let (scenario, rules, states) = shipped();
    let (mut ways, watch) = ways_of(&scenario, &rules, &states);
    let (home, other) = a_pair();
    let cart = party("cart");
    for way in [Way::Out, Way::Back] {
        let before = counts(&watch).clips;
        let evaluated = ways
            .journey(home, other, &cart, Modes::LAND, way)
            .unwrap()
            .unwrap();
        assert_eq!(
            counts(&watch).clips,
            before + 1,
            "{way:?}: evaluating cuts the way"
        );
        let frozen = ways
            .freeze(home, other, &cart, Modes::LAND, way)
            .unwrap()
            .unwrap();
        assert_eq!(
            counts(&watch).clips,
            before + 1,
            "{way:?}: freezing cuts nothing again"
        );
        assert_eq!(
            frozen.arrival, evaluated.arrival,
            "{way:?}: it ends where it ends"
        );
        let shape = |journey: &ck_economy::Journey| {
            journey
                .legs
                .iter()
                .map(|leg| (leg.key, leg.mode, leg.hours(1000)))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            shape(&frozen),
            shape(&evaluated),
            "{way:?}: the same legs, the same times"
        );
        assert!(
            frozen.legs.iter().any(|leg| !leg.path.is_empty()),
            "{way:?}: and now with their geometry"
        );
    }
}

/// CK-478 review 1: a temporary route is held by the store's handle alone. Working one out for a pair no usual route was asked for
/// leaves nothing of it in the caches of the usual routes, so giving it up leaves nothing resident.
#[test]
fn a_temporary_route_leaves_nothing_in_the_caches_of_the_usual_routes() {
    let (scenario, rules, states) = shipped();
    let (mut ways, _) = ways_of(&scenario, &rules, &states);
    let (home, other) = a_pair();
    let handle = ways
        .temporary_route(home, other, &party("cart"), Modes::LAND)
        .unwrap()
        .expect("a temporary route");
    assert!(ways.clipped.is_empty(), "no clipped way kept for it");
    assert!(ways.cuts.is_empty(), "no cut kept for it");
    assert_eq!(ways.store().trims(), 0);
    assert_eq!(
        ways.store().searches(),
        0,
        "and no search of the usual routes"
    );
    assert!(ways.give_up(handle));
    assert!(ways.clipped.is_empty() && ways.cuts.is_empty());
}

/// CK-478 rule 3 and 6: a temporary route is added, read and deleted, and the usual routes are unchanged by it; it stays as it was
/// worked out through a working again of the usual routes, until its caller gives it up.
#[test]
fn a_temporary_route_is_the_callers_until_it_is_given_up() {
    let (scenario, rules, states) = shipped();
    let (mut ways, _) = ways_of(&scenario, &rules, &states);
    let (home, other) = a_pair();
    ways.journey(home, other, &party("cart"), Modes::LAND, Way::Out)
        .unwrap()
        .unwrap();
    let before = snapshot(&ways);
    assert!(!before.is_empty(), "the usual route's search is held");
    let handle = ways
        .temporary_route(home, other, &party("cart"), Modes::LAND)
        .unwrap()
        .expect("a temporary route between the two places");
    assert_eq!(ways.store().temporaries(), 1);
    let held = ways.temporary(handle).expect("it is read").clone();
    assert!(!held.legs.is_empty());
    assert_eq!(
        before,
        snapshot(&ways),
        "the usual routes are unchanged by it"
    );
    // It is the way a usual route gives between the same places (the same quickest way, trimmed alike).
    let usual = ways
        .journey(home, other, &party("cart"), Modes::LAND, Way::Out)
        .unwrap()
        .unwrap();
    assert_eq!(held.legs, usual.legs);
    // A stretch changes: the usual routes are dropped and worked again, and the temporary route is as it was.
    let mut worn = states.clone();
    for way in worn.values_mut().filter(|way| way.road) {
        way.condition = 300;
    }
    ways.begin(worn).unwrap();
    assert_eq!(ways.store().searches(), 0, "the usual routes are dropped");
    assert_eq!(ways.store().trims(), 0, "and the trims");
    assert_eq!(ways.store().temporaries(), 1, "the temporary one is not");
    assert_eq!(
        ways.temporary(handle),
        Some(&held),
        "and is as it was worked out"
    );
    // It is gone when given up, and not before.
    assert!(ways.give_up(handle));
    assert_eq!(ways.temporary(handle), None);
    assert!(!ways.give_up(handle), "there is nothing to give up twice");
    assert_eq!(ways.store().temporaries(), 0);
}

/// CK-478 rule 6: the store is prepared for every place, so a home no look has asked about is answered from it as it stands.
#[test]
fn a_place_with_no_trader_when_the_store_was_prepared_is_answered_from_the_store_as_it_stands() {
    let (scenario, rules, states) = fixture();
    let (mut ways, watch) = ways_of(&scenario, &rules, &states);
    ways.prepare().unwrap();
    let prepared = counts(&watch);
    assert!(prepared.forward > 0 && prepared.reverse > 0);
    assert_eq!(prepared.prepares, 1);
    // Every place of the scenario is a home in the store, whether or not a look has asked about it.
    let places: Vec<String> = ways.places.iter().map(|(name, _)| name.clone()).collect();
    let mut answered = 0;
    for home in &places {
        for other in ways.destinations(home, &party("cart")).unwrap() {
            match ways.journey(home, &other, &party("cart"), Modes::LAND, Way::Out) {
                Ok(Some(_)) => answered += 1,
                Ok(None) => {}
                // A way that never leaves the radius of its first place is a way, of no legs (the fixture's places are close).
                Err(problem) if problem == crate::game::expedition_route::WITHIN_RADIUS => {
                    answered += 1;
                }
                Err(problem) => panic!("{home} -> {other}: {problem}"),
            }
        }
    }
    assert!(
        answered > 0,
        "the places were given destinations and routes"
    );
    let after = counts(&watch);
    assert_eq!(
        (after.forward, after.reverse),
        (prepared.forward, prepared.reverse),
        "no search was made for a home asked about for the first time"
    );
}

/// CK-478 rule 4: a place just inside the distance is a destination and one just outside is not, for a look (the destinations and the
/// routes) and for the opening's nearness (the clipped hours of a way).
#[test]
fn a_place_just_inside_the_reach_is_a_destination_and_one_just_outside_is_not() {
    let (scenario, rules, states) = shipped();
    // The distances the game measures between places, from tara.
    let around = crate::game::setup::nearby_places(&scenario, 1_000_000);
    let from_tara = &around["tara"];
    let inside = from_tara
        .iter()
        .find(|place| place.distance_m > 30_000 && place.distance_m % 1000 != 0)
        .expect("a place a little over 30 km from tara, not a whole number of km");
    let km = u64::from(inside.distance_m).div_ceil(1000);
    // The same distance, one kilometre short, leaves it out.
    let (mut near, _) = ways_reaching(&scenario, &rules, &states, km);
    let (mut short, _) = ways_reaching(&scenario, &rules, &states, km - 1);
    let cart = party("cart");
    let in_reach = near.destinations("tara", &cart).unwrap();
    let out_of_reach = short.destinations("tara", &cart).unwrap();
    assert!(
        in_reach.contains(&inside.id),
        "{} is just inside {km} km",
        inside.id
    );
    assert!(
        !out_of_reach.contains(&inside.id),
        "and just outside {} km",
        km - 1
    );
    // The routes: a way to the place inside, none to the one outside, though the network joins them.
    assert!(
        near.journey("tara", &inside.id, &cart, Modes::LAND, Way::Out)
            .unwrap()
            .is_some()
    );
    assert!(
        short
            .journey("tara", &inside.id, &cart, Modes::LAND, Way::Out)
            .unwrap()
            .is_none()
    );
    // The opening's nearness reads the clipped hours of a way.
    assert!(
        near.clipped_hours("tara", &inside.id, &cart)
            .unwrap()
            .is_some()
    );
    assert!(
        short
            .clipped_hours("tara", &inside.id, &cart)
            .unwrap()
            .is_none()
    );
    // The same in both directions: the place sees tara just as tara sees it.
    assert!(
        near.destinations(&inside.id, &cart)
            .unwrap()
            .contains(&"tara".to_owned())
    );
    assert!(
        !short
            .destinations(&inside.id, &cart)
            .unwrap()
            .contains(&"tara".to_owned())
    );
}

/// Whether the route to a place passes through a node of the network farther than `reach_m` from `home` by the ground distance between
/// places: a route that leaves the circle of the neighbourhood and comes back to a place inside it.
fn leaves_the_circle(
    scenario: &ck_map::Scenario,
    graph: &TransitionGraph,
    home: u64,
    path: &ck_sim::travel::ItineraryPath,
    reach_m: u64,
) -> bool {
    let nodes = &scenario.network.as_ref().unwrap().nodes;
    let cell = |id: u64| {
        let node = nodes.iter().find(|node| node.id == id).unwrap();
        ck_map::Cell {
            x: node.cell[0],
            y: node.cell[1],
        }
    };
    let centre = cell(home);
    path.edges.iter().any(|id| {
        let Some(edge) = usize::try_from(*id)
            .ok()
            .and_then(|id| graph.edges().get(id))
        else {
            return false;
        };
        [edge.from, edge.to].into_iter().any(|state| {
            graph.node_of(state).is_some_and(|node| {
                crate::game::setup::ground_distance_m(centre, cell(node))
                    .is_some_and(|metres| metres > reach_m)
            })
        })
    })
}

/// CK-478 rule 4: the search of a home is not kept inside the circle. With a reach small enough to leave most of the island out, the
/// routes the store gives to the places inside are the ones a search of the whole network gives, and the search settled fewer states than
/// the whole network has.
#[test]
fn a_small_neighbourhood_gets_the_routes_a_search_of_the_whole_network_gives_and_settles_less() {
    let (scenario, rules, states) = shipped();
    let cart = party("currach");
    let key = ("currach".to_owned(), false, Modes::BOTH.usual_paces());
    let reaches = [25, 40, 60].map(|reach_km| {
        let (mut ways, _) = ways_reaching(&scenario, &rules, &states, reach_km);
        let graph = ways.graph(&key, &cart).unwrap();
        (ways, graph)
    });
    let (reference_ways, reference_graph) = &reaches[0];
    let (mut checked, mut fewer) = (0_u64, 0_u64);
    for (home, node) in &reference_ways.places {
        let node = *node;
        let mut everywhere = None;
        for (ways, graph) in &reaches {
            let [goals, _] = NetworkWays::goals_of(graph, node, ways.neighbourhood(home)).unwrap();
            if goals.is_empty() {
                continue;
            }
            let (limited, _) = NetworkWays::search_home(graph, node, &goals, false).unwrap();
            // The reach changes the local goals. The all-goals reference is the same at every reach.
            let everywhere = everywhere.get_or_insert_with(|| {
                let [every, _] =
                    NetworkWays::goals_of(reference_graph, node, &reference_ways.places).unwrap();
                TransitionGraph::forward_seconds(reference_graph, node, &every).unwrap()
            });
            assert!(
                limited.settled() <= everywhere.settled(),
                "{home}: {} states against {} for the whole network",
                limited.settled(),
                everywhere.settled()
            );
            fewer += u64::from(limited.settled() < everywhere.settled());
            for goal in &goals {
                let (ours, theirs) = (limited.to(*goal).unwrap(), everywhere.to(*goal).unwrap());
                assert_eq!(
                    (&ours.legs, &ours.edges, &ours.hours),
                    (&theirs.legs, &theirs.edges, &theirs.hours),
                    "{home} -> {goal}: the route of the whole network"
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 50, "{checked} routes were compared");
    assert!(
        fewer > 20,
        "the search settled fewer states than the whole network's for {fewer} homes"
    );
}

/// CK-478 rule 4: a place inside the distance whose quickest way runs outside the circle gets that way, the one a search of the whole
/// network gives. Found on the shipped network: pairs of places whose route passes a node of the map farther from home than the place
/// itself is (the reach is set to the place's own distance, rounded up to a kilometre), and for each the store's route, with the search
/// stopped when the goals of that neighbourhood are final, is the route of the whole network and still leaves the circle.
#[test]
fn a_place_inside_the_reach_whose_quickest_way_runs_outside_the_circle_gets_that_way() {
    let (scenario, rules, states) = shipped();
    let around = crate::game::setup::nearby_places(&scenario, 2_000_000);
    let (mut full, _) = ways_reaching(&scenario, &rules, &states, 2_000);
    let mut found = Vec::new();
    'search: for profile in ["cart", "currach", "barge"] {
        let key = (profile.to_owned(), false, Modes::BOTH.usual_paces());
        let graph = full.graph(&key, &party(profile)).unwrap();
        for (home, node) in full.places.clone() {
            let all = full.places.clone();
            let [goals, _] = NetworkWays::goals_of(&graph, node, &all).unwrap();
            let everywhere = TransitionGraph::forward_seconds(&graph, node, &goals).unwrap();
            for other in &around[&home] {
                let Some((_, other_node)) = all.iter().find(|(name, _)| *name == other.id) else {
                    continue;
                };
                let Some(path) = everywhere.to(*other_node) else {
                    continue;
                };
                let km = u64::from(other.distance_m).div_ceil(1000);
                if km < 3 {
                    continue;
                }
                if leaves_the_circle(&scenario, &graph, node, path, km * 1000) {
                    found.push((profile, home.clone(), other.id.clone(), km));
                    if found.len() >= 6 {
                        break 'search;
                    }
                }
            }
        }
    }
    assert!(
        !found.is_empty(),
        "no pair of the shipped network has a quickest way that runs farther from home than the place does"
    );
    for (profile, home, other, km) in found {
        let (mut ways, _) = ways_reaching(&scenario, &rules, &states, km);
        let key = (profile.to_owned(), false, Modes::BOTH.usual_paces());
        let graph = ways.graph(&key, &party(profile)).unwrap();
        let node = ways.node(&home).unwrap();
        let other_node = ways.node(&other).unwrap();
        let near = ways.neighbourhood(&home).to_vec();
        assert!(
            near.iter().any(|(name, _)| *name == other),
            "{other} is inside {km} km of {home}"
        );
        let [goals, _] = NetworkWays::goals_of(&graph, node, &near).unwrap();
        let (limited, _) = NetworkWays::search_home(&graph, node, &goals, false).unwrap();
        let all: Vec<(String, u64)> = ways.places.clone();
        let [every, _] = NetworkWays::goals_of(&graph, node, &all).unwrap();
        let everywhere = TransitionGraph::forward_seconds(&graph, node, &every).unwrap();
        let (ours, theirs) = (
            limited.to(other_node).expect("a route inside the reach"),
            everywhere.to(other_node).unwrap(),
        );
        assert_eq!(
            (&ours.legs, &ours.edges, &ours.hours),
            (&theirs.legs, &theirs.edges, &theirs.hours),
            "{profile} {home} -> {other}: the route of the whole network"
        );
        assert!(
            leaves_the_circle(&scenario, &graph, node, ours, km * 1000),
            "{profile} {home} -> {other}: the route leaves the circle of {km} km and comes back to {other}"
        );
    }
}

/// CK-478 rule 6: a chosen plan holds its own copy of its legs. The opening's trip of the peasant of Tara to Clonmacnoise on the shipped
/// network is an expedition that holds its legs in the economy's state, which is what a save writes: a working again of the usual routes
/// for changed stretches leaves it as it was, it comes back whole through a save and a load, and the next request for the same places is
/// given the route a network built on the new states gives.
#[test]
fn a_chosen_plan_keeps_its_own_legs_through_a_working_again_and_a_save_and_a_load() {
    let (scenario, rules, states) = shipped();
    let mut economy = ck_economy::fixtures::rules_with(&["hand_cart"]);
    economy.expedition.looks = true;
    economy
        .expedition
        .limit_hours
        .insert("peasant".to_owned(), 1000);
    let start = ck_sim::GameTime::from_date(ck_sim::Date {
        year: 768,
        month: 3,
        day: 10,
        hour: 6,
    })
    .unwrap()
    .hours();
    let mut state = ck_economy::fixtures::world(vec![
        ck_economy::fixtures::home_place(&economy, "tara", 1400, 4000),
        ck_economy::fixtures::dest_place(&economy, "clonmacnoise", 8000, 1500),
    ]);
    let handoff = ck_economy::fixtures::no_imports(&economy, &mut state);
    let (mut ways, _) = ways_of(&scenario, &rules, &states);
    ck_economy::run_opening(
        &economy,
        &mut state,
        &handoff,
        None,
        start,
        42,
        &mut ways,
        &mut (),
    )
    .unwrap();
    let trip = |state: &ck_economy::EconomyState| {
        state.places[0]
            .trade
            .expeditions
            .iter()
            .find(|expedition| expedition.trader == 0)
            .map(|expedition| expedition.plan.clone())
    };
    let plan = trip(&state).expect("the peasant's trip started at once");
    assert!(!plan.out.is_empty() && !plan.back.is_empty());
    // The roads wear and the usual routes are worked again before the next request.
    let mut worn = states.clone();
    for way in worn.values_mut().filter(|way| way.road) {
        way.condition = 300;
    }
    ways.begin(worn.clone()).unwrap();
    assert_eq!(
        trip(&state),
        Some(plan.clone()),
        "the plan keeps exactly its legs"
    );
    // Through a save and a load.
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let loaded = ck_economy::EconomyState::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
    assert_eq!(
        loaded.to_bytes().unwrap(),
        bytes,
        "the saved state comes back whole"
    );
    assert_eq!(trip(&loaded), Some(plan), "with the legs it chose");
    // The next request for the same places is the route of the new states: the one a network built on them gives.
    let cart = party("cart");
    let (mut fresh, _) = ways_of(&scenario, &rules, &worn);
    for way in [Way::Out, Way::Back] {
        assert_eq!(
            ways.freeze("tara", "clonmacnoise", &cart, Modes::LAND, way)
                .unwrap(),
            fresh
                .freeze("tara", "clonmacnoise", &cart, Modes::LAND, way)
                .unwrap(),
            "{way:?}: the route of the new states"
        );
    }
}

/// CK-478 rule 6, on the shipped scenario: when a stretch's level changes so that the usual route between two places is another one,
/// the next request is given the other route, and what was frozen from the old one is unchanged.
#[test]
fn after_the_roads_wear_the_next_request_between_two_places_is_the_new_route() {
    let (scenario, rules, states) = shipped();
    let mut worn = states.clone();
    for way in worn.values_mut().filter(|way| way.road) {
        way.condition = 300;
    }
    let (mut before, _) = ways_of(&scenario, &rules, &states);
    let (mut after, _) = ways_of(&scenario, &rules, &worn);
    let cart = party("cart");
    let mut found = None;
    'search: for home in ["tara", "clonmacnoise", "armagh"] {
        for place in before.destinations(home, &cart).unwrap() {
            let one = before
                .freeze(home, &place, &cart, Modes::LAND, Way::Out)
                .unwrap();
            let other = after
                .freeze(home, &place, &cart, Modes::LAND, Way::Out)
                .unwrap();
            if let (Some(one), Some(other)) = (one, other)
                && one.legs != other.legs
            {
                found = Some((home, place, one, other));
                break 'search;
            }
        }
    }
    let (home, place, chosen, new) = found.expect("a pair whose usual route the wear changes");
    // One network that has held the old route is given the new states: it gives the new route, and the copy it handed out is as it was.
    let (mut ways, _) = ways_of(&scenario, &rules, &states);
    let held = ways
        .freeze(home, &place, &cart, Modes::LAND, Way::Out)
        .unwrap()
        .unwrap();
    assert_eq!(held, chosen);
    ways.begin(worn).unwrap();
    let next = ways
        .freeze(home, &place, &cart, Modes::LAND, Way::Out)
        .unwrap()
        .unwrap();
    assert_eq!(next, new, "the next request is the route of the new states");
    assert_ne!(next.legs, held.legs);
    assert_eq!(
        held, chosen,
        "the route handed out is a copy and is as it was"
    );
}

/// Every kind of travel the rules can make is held in the store for every place: the kinds of the shipped profiles, as a party or as a
/// boat alone, on land, on water or on both, that have a mode to travel by.
#[test]
fn the_store_is_prepared_for_every_place_and_every_kind_the_rules_can_make() {
    let (scenario, rules, states) = fixture();
    let (mut ways, _) = ways_of(&scenario, &rules, &states);
    ways.prepare().unwrap();
    let kinds = ways.kinds();
    assert!(kinds.len() >= 3, "{} kinds", kinds.len());
    assert!(
        kinds.iter().any(|(party, _)| party.boat_only),
        "a boat alone is a kind"
    );
    assert_eq!(
        ways.store().searches(),
        ways.places.len() * kinds.len() * 2,
        "a search for each place, kind and direction"
    );
    // Preparing again makes no search that is held.
    let before = ways.store().searches();
    ways.prepare().unwrap();
    assert_eq!(ways.store().searches(), before);
}

/// CK-478 rule 4, the opening's nearness: a goods donor beyond the distance gives nothing, and one inside it gives what it gives with the
/// distance unlimited (the accepted opening's grant, read from the clipped hours of the way). Tara has no fish of its own; Clonmacnoise,
/// 95.4 km by the ground away, makes it.
/// The opening of a two-place world, Tara asking and Clonmacnoise a fishery, with no limit on the trips: the fish Tara's pop is given
/// and the report's tally of them, over `ways`.
fn fish_given_to_tara_by_clonmacnoise(ways: &mut NetworkWays) -> (u64, (u64, u64)) {
    let mut economy = ck_economy::fixtures::rules_with(&[]);
    economy.expedition.looks = true;
    for limit in economy.expedition.limit_hours.values_mut() {
        *limit = 1000;
    }
    fish_given(ways, &economy, "tara", "clonmacnoise")
}

/// The opening of a two-place world over `ways` and `economy`: `home` asks for fish and `donor` is a fishery. The fish the home's pop is
/// given and the report's tally of them.
fn fish_given(
    ways: &mut dyn Ways,
    economy: &ck_economy::Rules,
    home: &str,
    donor: &str,
) -> (u64, (u64, u64)) {
    let mut home_place = ck_economy::fixtures::place(economy, 3);
    home.clone_into(&mut home_place.id);
    let mut donor_place = ck_economy::fixtures::place(economy, 3);
    donor.clone_into(&mut donor_place.id);
    ck_economy::fixtures::fishery(economy, &mut donor_place);
    for place in [&mut home_place, &mut donor_place] {
        ck_economy::fixtures::settle_the_rest(economy, place, &["white_fish", "oats"]);
    }
    let mut state = ck_economy::fixtures::world(vec![home_place, donor_place]);
    let fish = ck_economy::fixtures::good(economy, "white_fish");
    state.places[1].pops[0].stock[fish] = 10000;
    let mut handoff = ck_economy::fixtures::no_imports(economy, &mut state);
    handoff.places[1].gross_produced[fish] = 10000;
    handoff.places[1].export_surplus[fish] = 10000;
    let start = ck_sim::GameTime::from_date(ck_sim::Date {
        year: 768,
        month: 3,
        day: 10,
        hour: 6,
    })
    .unwrap()
    .hours();
    let report = ck_economy::run_opening(
        economy,
        &mut state,
        &handoff,
        None,
        start,
        42,
        ways,
        &mut (),
    )
    .unwrap();
    let fish = ck_economy::fixtures::good(economy, "white_fish");
    (state.places[0].pops[0].stock[fish], report.goods[fish])
}

/// A network's ways with no quick first test, as the accepted opening reads them: the reference the screened opening is compared with.
struct NoScreen<'a>(&'a mut NetworkWays);

impl Ways for NoScreen<'_> {
    fn neighbours(&self, a: &str, b: &str) -> bool {
        self.0.neighbours(a, b)
    }
    fn destinations(&mut self, home: &str, party: &Party) -> Result<Vec<String>, String> {
        self.0.destinations(home, party)
    }
    fn journey(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<ck_economy::Journey>, String> {
        self.0.journey(home, other, party, modes, way)
    }
    fn freeze(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<ck_economy::Journey>, String> {
        self.0.freeze(home, other, party, modes, way)
    }
    fn clipped_hours(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
    ) -> Result<Option<ExactRatio>, String> {
        self.0.clipped_hours(home, other, party)
    }
    fn island(&self, place: &str) -> bool {
        self.0.island(place)
    }
}

#[test]
fn a_goods_donor_beyond_the_reach_gives_nothing_and_one_inside_it_gives_as_the_opening_gives() {
    let (scenario, rules, states) = shipped();
    let around = crate::game::setup::nearby_places(&scenario, 1_000_000);
    let metres = u64::from(
        around["tara"]
            .iter()
            .find(|place| place.id == "clonmacnoise")
            .expect("clonmacnoise")
            .distance_m,
    );
    assert!(metres % 1000 != 0);
    let opened = |reach_km: u64| {
        let (mut ways, _) = ways_reaching(&scenario, &rules, &states, reach_km);
        fish_given_to_tara_by_clonmacnoise(&mut ways)
    };
    let unlimited = opened(1000);
    assert!(
        unlimited.0 > 0,
        "with no limit the donor gives fish: {unlimited:?}"
    );
    let inside = opened(metres.div_ceil(1000));
    assert_eq!(
        inside, unlimited,
        "inside the distance it gives as it gives with none"
    );
    let outside = opened(metres / 1000);
    assert_eq!(outside.0, 0, "beyond the distance it gives nothing");
    assert_eq!(outside.1, (0, 0));
}

/// Evidence for the owner's `reach_km` (CK-478 numbers; run on request in a release build): how many pairs of places lie beyond the
/// shipped reach whose trimmed round trip at the fastest paces would fit a shipped limit (48 h for a peasant or labourer, 144 h for a
/// monk or noble), and the shortest such round trip. **Every pair beyond the reach is trimmed**, for every kind of travel the rules can
/// make (each profile, as a party or as a boat alone, on land, on water or on both), out and back: a plan's two ways may be of different
/// kinds, so a party's best round trip is its quickest way out of any of its kinds plus its quickest way back of any of them, and the pair's
/// is the quickest over the parties. The clipped legs are timed at the fastest paces (land 1 300, water 1 000 per mille); no pair is
/// skipped on a bound.
#[test]
#[ignore = "evidence: every pair beyond the reach trimmed for every kind, in a release build"]
fn evidence_pairs_beyond_the_reach_whose_trimmed_round_trip_fits_a_shipped_limit() {
    let (scenario, rules, states) = shipped();
    let shipped_reach = WIDE_KM;
    let (mut ways, _) = ways_reaching(&scenario, &rules, &states, 2_000);
    ways.prepare().unwrap();
    let around = crate::game::setup::nearby_places(&scenario, 2_000_000);
    let fastest = ck_economy::Paces {
        land: 1300,
        water: 1000,
    };
    let kinds = ways.kinds();
    let (mut beyond, mut with_a_route, mut fit_48, mut fit_144) = (0_u64, 0_u64, 0_u64, 0_u64);
    let mut shortest: Option<(ExactRatio, String)> = None;
    for (home, _) in ways.places.clone() {
        for other in &around[&home] {
            if other.distance_m <= u32::try_from(shipped_reach * 1000).unwrap() {
                continue;
            }
            beyond += 1;
            // The quickest way out and the quickest way back of each party, over its kinds.
            let mut best: BTreeMap<(String, bool), [Option<ExactRatio>; 2]> = BTreeMap::new();
            for (party, key) in &kinds {
                let modes = Modes {
                    land: key.2.land != 0,
                    water: key.2.water != 0,
                };
                for (way, slot) in [(Way::Out, 0), (Way::Back, 1)] {
                    let Ok(Some(journey)) = ways.journey(&home, &other.id, party, modes, way)
                    else {
                        continue;
                    };
                    let hours = journey.hours(fastest);
                    let entry = best
                        .entry((party.profile.clone(), party.boat_only))
                        .or_default();
                    if entry[slot].as_ref().is_none_or(|least| hours < *least) {
                        entry[slot] = Some(hours);
                    }
                }
            }
            let mut quickest: Option<ExactRatio> = None;
            for [out, back] in best.into_values() {
                if let (Some(out), Some(back)) = (out, back) {
                    let trip = out + back;
                    if quickest.as_ref().is_none_or(|least| trip < *least) {
                        quickest = Some(trip);
                    }
                }
            }
            if let Some(trip) = quickest {
                with_a_route += 1;
                fit_48 += u64::from(trip <= ExactRatio::from(48));
                fit_144 += u64::from(trip <= ExactRatio::from(144));
                if shortest.as_ref().is_none_or(|(least, _)| trip < *least) {
                    shortest = Some((trip, format!("{home} -> {}", other.id)));
                }
            }
        }
    }
    println!(
        "EVIDENCE reach {shipped_reach} km: {beyond} ordered pairs beyond it, {with_a_route} with a way out and back for some party, all trimmed; \
         {fit_48} fit 48 h, {fit_144} fit 144 h; shortest trimmed round trip at the fastest paces: {:?}",
        shortest.map(|(hours, pair)| (hours.to_integer().to_string(), pair)),
    );
}

/// Evidence for the owner's `screen_margin_hours` (CK-478 numbers; run on request in a release build). Over the usual routes of the shipped
/// scenario inside the reach, for the cart, the currach and the barge as parties (each over its kinds of travel, every way trimmed): the most
/// that a trim takes off a round trip's stored time, in hours at pace 1000, and between which places; and, for each shipped limit (48 h
/// for a peasant or labourer, 144 h for a monk or noble) and each margin of 6 and of 0, how many places the quick first test leaves out of a
/// party's look whose trimmed round trip at the fastest paces (land 1 300, water 1 000) fits the limit.
#[test]
#[ignore = "evidence: every pair inside the reach trimmed for three parties, in a release build"]
#[expect(
    clippy::too_many_lines,
    reason = "One evidence run: every pair trimmed, then the two tallies read from it."
)]
fn evidence_what_a_trim_takes_off_a_round_trip_and_the_places_the_quick_test_leaves_out() {
    let (scenario, rules, states) = shipped();
    let (mut ways, _) = ways_of(&scenario, &rules, &states);
    ways.prepare().unwrap();
    let fastest = ck_economy::Paces {
        land: 1300,
        water: 1000,
    };
    let walking = ck_economy::Paces::uniform(1000);
    let parties: Vec<Party> = ["cart", "currach", "barge"].map(party).to_vec();
    let kinds = ways.kinds();
    // Most taken off: (seconds, home, other, kind); and the left-out counts by (margin, limit): triples and distinct ordered pairs.
    let mut most: Option<(ExactRatio, String)> = None;
    let mut pairs_seen = 0_u64;
    let mut triples: BTreeMap<(u64, u64), u64> = BTreeMap::new();
    let mut places: BTreeMap<(u64, u64), std::collections::BTreeSet<(String, String)>> =
        BTreeMap::new();
    for (home, _) in ways.places.clone() {
        for (other, node) in ways.neighbourhood(&home).to_vec() {
            if other == home {
                continue;
            }
            pairs_seen += 1;
            for party in &parties {
                // The party's kinds: the stored seconds out and back, and the trimmed hours at each pace, kind by kind.
                let mut stored = [None::<u128>; 2];
                let mut trimmed: [Option<ExactRatio>; 2] = [None, None];
                for (kind_party, key) in &kinds {
                    if kind_party != party {
                        continue;
                    }
                    let modes = Modes {
                        land: key.2.land != 0,
                        water: key.2.water != 0,
                    };
                    let mut at_walking: [Option<ExactRatio>; 2] = [None, None];
                    let mut kind_stored = [None::<u128>; 2];
                    for (way, slot) in [(Way::Out, 0), (Way::Back, 1)] {
                        let routes = ways.routes_of(&home, key, party, slot == 1).unwrap();
                        kind_stored[slot] = routes.seconds(node);
                        if let Ok(Some(journey)) = ways.journey(&home, &other, party, modes, way) {
                            at_walking[slot] = Some(journey.hours(walking));
                            let fast = journey.hours(fastest);
                            if trimmed[slot].as_ref().is_none_or(|least| fast < *least) {
                                trimmed[slot] = Some(fast);
                            }
                        }
                    }
                    for slot in 0..2 {
                        if let Some(seconds) = kind_stored[slot]
                            && stored[slot].is_none_or(|least| seconds < least)
                        {
                            stored[slot] = Some(seconds);
                        }
                    }
                    if let (Some(a), Some(b), Some(x), Some(y)) = (
                        kind_stored[0],
                        kind_stored[1],
                        &at_walking[0],
                        &at_walking[1],
                    ) {
                        let off = ExactRatio::from_unsigned(a + b, 3600) - x - y;
                        if most.as_ref().is_none_or(|(greatest, _)| off > *greatest) {
                            most = Some((off, format!("{home} -> {other} by {key:?}")));
                        }
                    }
                }
                let (Some(out), Some(back), Some(fast_out), Some(fast_back)) =
                    (stored[0], stored[1], &trimmed[0], &trimmed[1])
                else {
                    continue;
                };
                let round_trip = fast_out + fast_back;
                for limit in [48_u64, 144] {
                    if round_trip > ExactRatio::from(limit) {
                        continue;
                    }
                    for margin in [6_u64, 0] {
                        let allowed = u128::from(limit + margin) * 3600 * 1300;
                        if (out + back) * 1000 > allowed {
                            *triples.entry((margin, limit)).or_default() += 1;
                            places
                                .entry((margin, limit))
                                .or_default()
                                .insert((home.clone(), other.clone()));
                        }
                    }
                }
            }
        }
    }
    println!(
        "EVIDENCE margin: {pairs_seen} ordered pairs inside {} km; the most a trim takes off a round trip's stored hours at pace 1000: {:?}",
        WIDE_KM,
        most.map(|(hours, pair)| (format!("{:.3}", num_traits_f64(&hours)), pair)),
    );
    for margin in [6_u64, 0] {
        for limit in [48_u64, 144] {
            println!(
                "EVIDENCE margin {margin} h, limit {limit} h: {} party looks and {} ordered places left out whose trimmed round trip at the fastest paces fits",
                triples.get(&(margin, limit)).copied().unwrap_or(0),
                places
                    .get(&(margin, limit))
                    .map_or(0, std::collections::BTreeSet::len),
            );
        }
    }
}

/// Hours as a decimal for a line of evidence.
fn num_traits_f64(hours: &ExactRatio) -> f64 {
    let thousandths = (hours * ExactRatio::from(1000)).round().to_integer();
    f64::from(i32::try_from(thousandths).unwrap_or(i32::MAX)) / 1000.0
}

// ---- CK-478 rule 8: the quick first test ----

/// The least stored whole seconds of a party's usual routes between two places, out and back, read from the searches of each of the party's
/// kinds one by one (independently of the adapter's own reading).
fn stored_round_trip(
    ways: &mut NetworkWays,
    home: &str,
    other: &str,
    party: &Party,
) -> (u128, u128) {
    let node = ways.node(other).unwrap();
    let kinds: Vec<_> = ways
        .kinds()
        .into_iter()
        .filter(|(kind_party, _)| kind_party == party)
        .collect();
    assert!(!kinds.is_empty(), "{party:?} has kinds of travel");
    let least = |ways: &mut NetworkWays, backward: bool| {
        kinds
            .iter()
            .filter_map(|(_, key)| {
                ways.routes_of(home, key, party, backward)
                    .unwrap()
                    .seconds(node)
            })
            .min()
            .expect("a route for some kind")
    };
    (least(ways, false), least(ways, true))
}

/// `shipped()` with the margin of the quick first test set.
fn with_margin(
    (scenario, mut rules, states): (ck_map::Scenario, TravelRules, BTreeMap<u64, WayState>),
    margin: u64,
) -> (ck_map::Scenario, TravelRules, BTreeMap<u64, WayState>) {
    rules.screen_margin_hours = margin;
    (scenario, rules, states)
}

/// CK-478 rule 8, a look: a place whose stored round trip is just within `(limit + margin) x 3600 x U / 1000` seconds is given and one just
/// over it is not, for a `U` of 1 000 and one above it; the places given are not more than the places the network joins both ways; and
/// they are the same on one thread and on eight.
#[test]
fn the_quick_first_test_of_a_look_gives_a_place_just_within_the_limit_and_not_one_just_over_it() {
    let (scenario, rules, states) = shipped();
    let cart = party("cart");
    let (home, other) = ("tara", "clonmacnoise");
    let (mut plain, _) = ways_of(&scenario, &rules, &states);
    let (out, back) = stored_round_trip(&mut plain, home, other, &cart);
    let trip = out + back;
    assert!(
        trip >= 3 * 3600,
        "{trip} s is over three hours: room for a margin"
    );
    let all = plain.destinations(home, &cart).unwrap();
    for fastest in [
        ck_economy::Paces {
            land: 1000,
            water: 1000,
        },
        ck_economy::Paces {
            land: 1300,
            water: 1000,
        },
    ] {
        let u = u128::from(fastest.land.max(fastest.water));
        let limit = 1_u64;
        // The least whole number of hours at which the stored round trip fits: `trip x 1000 <= hours x 3600 x U`.
        let needed = u64::try_from((trip * 1000).div_ceil(3600 * u)).unwrap();
        for (margin, given) in [(needed - limit, true), (needed - limit - 1, false)] {
            let (scenario, rules, states) =
                with_margin((scenario.clone(), rules.clone(), states.clone()), margin);
            let (mut ways, _) = ways_of(&scenario, &rules, &states);
            let kept = ways
                .candidates(home, &cart, fastest, limit)
                .unwrap()
                .expect("the network has the quick test");
            assert_eq!(
                kept.contains(&other.to_owned()),
                given,
                "U {u}: a round trip of {trip} s against {} h with a margin of {margin} h",
                limit + margin
            );
            assert!(kept.iter().all(|place| all.contains(place)));
        }
    }
    // The same places on one thread and on eight (the store prepared on that many threads).
    let given = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let (mut ways, _) = ways_of(&scenario, &rules, &states);
        pool.install(|| ways.prepare().unwrap());
        ways.candidates(
            home,
            &cart,
            ck_economy::Paces {
                land: 1300,
                water: 1000,
            },
            48,
        )
        .unwrap()
        .unwrap()
    };
    let one = given(1);
    assert!(!one.is_empty());
    assert_eq!(one, given(8), "one thread and eight give the same places");
}

/// CK-478 rule 8: no way is trimmed for a place the test leaves out, for a look and for the opening's nearness, read from the store's
/// own contents and the network's tally: the store holds no trim, and none was made.
#[test]
fn no_way_is_trimmed_for_a_place_the_quick_first_test_leaves_out() {
    let (scenario, rules, states) = with_margin(shipped(), 0);
    let cart = party("cart");
    let (mut ways, watch) = ways_of(&scenario, &rules, &states);
    let fastest = ck_economy::Paces {
        land: 1300,
        water: 1000,
    };
    let all = ways.destinations("tara", &cart).unwrap();
    let kept = ways.candidates("tara", &cart, fastest, 1).unwrap().unwrap();
    assert!(
        kept.len() < all.len() && all.len() > 20,
        "a limit of an hour leaves most of {} places out, not {}",
        all.len(),
        kept.len()
    );
    // The opening's nearness: a threshold of one hour leaves the places far from Tara out.
    let one_hour = ExactRatio::ONE;
    let mut left_out = 0;
    for place in &all {
        left_out += u64::from(ways.farther_than("tara", place, &cart, &one_hour).unwrap());
    }
    assert!(left_out > 10, "{left_out} ways left out");
    assert_eq!(ways.store().trims(), 0, "the store holds no trim");
    assert_eq!(counts(&watch).clips, 0, "and none was made");
    assert_eq!(counts(&watch).journeys, 0, "no way was even asked for");
}

/// CK-478 rule 8: a place the test keeps whose trimmed round trip is over the limit is still given by the quick test, and is refused by the
/// look's own test, which reads the trimmed hours (here the hours it would read, over the limit).
#[test]
fn a_place_the_quick_first_test_keeps_whose_trimmed_round_trip_is_over_the_limit_is_left_to_the_looks_own_test()
 {
    let (scenario, rules, states) = shipped();
    let cart = party("cart");
    let (mut ways, _) = ways_of(&scenario, &rules, &states);
    let fastest = ck_economy::Paces {
        land: 1300,
        water: 1000,
    };
    let (home, other) = ("tara", "clonmacnoise");
    let trimmed = |ways: &mut NetworkWays| {
        let modes = Modes::LAND;
        let out = ways
            .journey(home, other, &cart, modes, Way::Out)
            .unwrap()
            .unwrap();
        let back = ways
            .journey(home, other, &cart, modes, Way::Back)
            .unwrap()
            .unwrap();
        out.hours(fastest) + back.hours(fastest)
    };
    let hours = trimmed(&mut ways);
    // The least whole limit under it.
    let limit = u64::try_from(
        (&hours - ExactRatio::from_signed(1, 1_000_000))
            .ceil()
            .to_integer()
            - 1,
    )
    .unwrap();
    assert!(
        ExactRatio::from(limit) < hours,
        "the trimmed trip is over {limit} h"
    );
    let kept = ways
        .candidates(home, &cart, fastest, limit)
        .unwrap()
        .unwrap();
    assert!(
        kept.contains(&other.to_owned()),
        "the quick test keeps {other} for a limit of {limit} h, its trimmed round trip being {hours} h"
    );
}

/// CK-478 rule 8, the opening's cut-off in whole seconds: with `F x 3600` = 16,200.5 and a margin of 6 it is 16,201 + 21,600 = 37,801
/// seconds; and on a pair of the shipped network, a way of exactly the cut-off's seconds is kept and read, one second more is left out and
/// not trimmed.
#[test]
fn the_openings_cut_off_is_in_whole_seconds_and_a_way_of_exactly_that_many_is_kept() {
    let hours = ExactRatio::from_signed(32_401, 7_200);
    assert_eq!(
        hours.clone() * ExactRatio::from(3600),
        ExactRatio::from_signed(32_401, 2)
    );
    assert_eq!(super::nearness_cutoff_seconds(&hours, 6), Some(37_801));
    assert_eq!(
        super::nearness_cutoff_seconds(&ExactRatio::from(5), 0),
        Some(18_000),
        "a whole number of hours is its own seconds"
    );
    let (scenario, rules, states) = with_margin(shipped(), 0);
    let cart = party("cart");
    let (mut ways, watch) = ways_of(&scenario, &rules, &states);
    let (home, other) = ("tara", "clonmacnoise");
    let (seconds, _) = stored_round_trip(&mut ways, home, other, &cart);
    // The time whose cut-off is `cut` seconds with a margin of nothing: `F x 3600 = cut - 1/2`.
    let cut_at = |cut: u128| ExactRatio::from_signed(2 * i128::try_from(cut).unwrap() - 1, 7_200);
    assert_eq!(
        super::nearness_cutoff_seconds(&cut_at(seconds), 0),
        Some(seconds)
    );
    assert!(
        !ways
            .farther_than(home, other, &cart, &cut_at(seconds))
            .unwrap(),
        "a way of {seconds} s is kept at a cut-off of {seconds} s"
    );
    assert!(
        ways.farther_than(home, other, &cart, &cut_at(seconds - 1))
            .unwrap(),
        "and left out at one second less"
    );
    assert_eq!(ways.store().trims(), 0);
    assert_eq!(counts(&watch).clips, 0, "and nothing was trimmed to say so");
    // The way kept is read as the accepted opening reads it.
    assert!(ways.clipped_hours(home, other, &cart).unwrap().is_some());
}

/// Each party's stored seconds out to a place, quickest first.
type PartyTimes = Vec<(Party, u128)>;

/// The producer the cart, the currach and the barge reach in the most different times from a home of the shipped network: the home, the
/// place and each party's stored seconds out, quickest first.
fn pair_the_parties_reach_in_different_times(
    ways: &mut NetworkWays,
) -> (String, String, PartyTimes) {
    ways.prepare().unwrap();
    let parties: Vec<Party> = ["cart", "currach", "barge"].map(party).to_vec();
    let mut best: Option<(u128, String, String, PartyTimes)> = None;
    for (home, _) in ways.places.clone() {
        for (other, node) in ways.neighbourhood(&home).to_vec() {
            let mut by_party: PartyTimes = Vec::new();
            for party in &parties {
                let least = ways
                    .kinds()
                    .into_iter()
                    .filter(|(kind_party, _)| kind_party == party)
                    .filter_map(|(_, key)| {
                        ways.routes_of(&home, &key, party, false)
                            .unwrap()
                            .seconds(node)
                    })
                    .min();
                if let Some(least) = least {
                    by_party.push((party.clone(), least));
                }
            }
            by_party.sort_by_key(|(_, seconds)| *seconds);
            let (Some(nearest), Some(farthest)) = (by_party.first(), by_party.last()) else {
                continue;
            };
            let spread = farthest.1 - nearest.1;
            if nearest.1 > 1 && best.as_ref().is_none_or(|(most, ..)| spread > *most) {
                best = Some((spread, home.clone(), other.clone(), by_party));
            }
        }
    }
    let (spread, home, other, by_party) =
        best.expect("a producer the parties reach in different times on the shipped network");
    assert!(spread > 0, "{home} -> {other}: {by_party:?}");
    (home, other, by_party)
}

/// CK-478 rule 8, each party by itself: a producer whose way for one party is over the cut-off and for another is within it is left out
/// for the first and kept for the second; and one every party's way to which is over it is left out for each. The pair is found on the
/// shipped network: a producer the cart, the currach and the barge reach in different times.
#[test]
fn the_openings_cut_off_leaves_one_partys_way_out_and_keeps_anothers() {
    let (scenario, rules, states) = with_margin(shipped(), 0);
    let (mut ways, _) = ways_of(&scenario, &rules, &states);
    let (home, other, by_party) = pair_the_parties_reach_in_different_times(&mut ways);
    let nearest = by_party[0].1;
    let cut_at = |cut: u128| ExactRatio::from_signed(2 * i128::try_from(cut).unwrap() - 1, 7_200);
    for (party, seconds) in &by_party {
        // A cut-off at the nearest party's seconds keeps its way and leaves out every party whose way takes more.
        assert_eq!(
            ways.farther_than(&home, &other, party, &cut_at(nearest))
                .unwrap(),
            *seconds > nearest,
            "{home} -> {other} for {party:?}: {seconds} s against {nearest} s"
        );
        // A cut-off a second under every party's way leaves every party out.
        assert!(
            ways.farther_than(&home, &other, party, &cut_at(nearest - 1))
                .unwrap(),
            "{party:?}"
        );
    }
}

/// CK-478 rule 8 at its caller, the opening (review 2): a funded opening of a producer whose way is within the cut-off for the nearest party
/// and over it for the others gives what the opening gives with no quick test (the nearest party is read, the others left out); and the
/// same producer with a cut-off under every party's way gives nothing, where the opening with no quick test gives a share.
#[test]
fn the_opening_reads_a_producer_by_the_parties_within_its_cut_off_and_gives_nothing_when_every_party_is_over_it()
 {
    let (scenario, rules, states) = with_margin(shipped(), 0);
    let (mut finder, _) = ways_of(&scenario, &rules, &states);
    let (home, donor, by_party) = pair_the_parties_reach_in_different_times(&mut finder);
    let (nearest, farthest) = (by_party[0].1, by_party[by_party.len() - 1].1);
    assert!(
        farthest - nearest >= 120,
        "{home} -> {donor}: the parties' times are two minutes apart at the least: {by_party:?}"
    );
    // The opening's threshold `F` is `999 x limit / reach_pm` hours, a limit of 1 000 hours and a `reach_pm` that puts the cut-off (a margin
    // of nothing) at the given seconds.
    let economy = |cut: u128| {
        let mut economy = ck_economy::fixtures::rules_with(&["currach", "simple_barge"]);
        economy.expedition.looks = true;
        for limit in economy.expedition.limit_hours.values_mut() {
            *limit = 1000;
        }
        // At a clipped way just under the cut-off, a whole shipment must survive rounding.
        economy.expedition.opening.share_pm = [1000, 1000];
        economy.expedition.opening.goods_days = economy.expedition.opening.target_days * 10;
        economy.expedition.opening.reach_pm =
            u64::try_from((999 * 1000 * 3600_u128).div_ceil(cut)).unwrap();
        economy
    };
    let opened = |cut: u128, screened: bool| {
        let (mut ways, _) = ways_of(&scenario, &rules, &states);
        let economy = economy(cut);
        if screened {
            fish_given(&mut ways, &economy, &home, &donor)
        } else {
            fish_given(&mut NoScreen(&mut ways), &economy, &home, &donor)
        }
    };
    // The cut-off between the nearest party's time and the next party's: the nearest is within it, every other over it.
    let next = by_party
        .iter()
        .map(|(_, seconds)| *seconds)
        .find(|seconds| *seconds > nearest)
        .unwrap();
    let between = u128::midpoint(nearest, next);
    let reference = opened(between, false);
    assert!(
        reference.0 > 0,
        "with no quick test the producer gives fish: {reference:?}"
    );
    assert_eq!(
        opened(between, true),
        reference,
        "the nearest party is read and the others left out: the producer gives what it gives with no quick test"
    );
    // A cut-off one second under every party's way: the quick test leaves every party out, though the trimmed way (shorter by what lies within
    // the two visiting radii) is within the threshold and would be given a share; the producer gives nothing, a rule of the game.
    let below = nearest - 1;
    assert!(
        opened(below, false).0 > 0,
        "the reference gives a share at that threshold too"
    );
    assert_eq!(
        opened(below, true).0,
        0,
        "every party over the cut-off: nothing is given"
    );
}

/// CK-478 rule 8, the way out alone: a producer the network joins to the home on the way out and not back is worked for the way out and
/// read as any other (the opening gives goods as it gives them where the network joins both ways), and a look is not given it as a
/// destination. The network joins every pair both ways, so the case cuts every way into Tara from the graphs of the searches.
#[test]
fn a_producer_joined_on_the_way_out_and_not_back_gives_goods_in_the_opening_and_is_no_destination_of_a_look()
 {
    let (scenario, rules, states) = shipped();
    let (mut joined, _) = ways_of(&scenario, &rules, &states);
    let both_ways = fish_given_to_tara_by_clonmacnoise(&mut joined);
    assert!(both_ways.0 > 0, "the donor gives fish: {both_ways:?}");
    let (mut ways, _) = ways_of(&scenario, &rules, &states);
    let tara = ways.node("tara").unwrap();
    for (party, key) in ways.kinds() {
        let graph = ways.graph(&key, &party).unwrap();
        let cut = graph.cut_into(tara);
        ways.graphs.insert(key, Arc::new(cut));
    }
    let cart = party("cart");
    assert!(
        ways.destinations("tara", &cart).unwrap().is_empty(),
        "no place is joined to Tara both ways"
    );
    assert_eq!(
        ways.candidates(
            "tara",
            &cart,
            ck_economy::Paces {
                land: 1300,
                water: 1000
            },
            1000
        )
        .unwrap(),
        Some(Vec::new()),
        "so a look is given none"
    );
    assert!(
        ways.journey("tara", "clonmacnoise", &cart, Modes::LAND, Way::Out)
            .unwrap()
            .is_some(),
        "but the way out is worked and read"
    );
    assert!(
        ways.journey("tara", "clonmacnoise", &cart, Modes::LAND, Way::Back)
            .unwrap()
            .is_none(),
        "and there is no way back"
    );
    assert_eq!(
        fish_given_to_tara_by_clonmacnoise(&mut ways),
        both_ways,
        "the opening gives the goods it gives where the network joins both ways: the nearness reads the way out alone"
    );
    // CK-487: the same producer beyond the store's distance gives nothing, a way out alone or not.
    let around = crate::game::setup::nearby_places(&scenario, 1_000_000);
    let metres = around["tara"]
        .iter()
        .find(|place| place.id == "clonmacnoise")
        .expect("clonmacnoise")
        .distance_m;
    let (mut beyond, _) = ways_reaching(&scenario, &rules, &states, u64::from(metres / 1000));
    let tara = beyond.node("tara").unwrap();
    for (party, key) in beyond.kinds() {
        let graph = beyond.graph(&key, &party).unwrap();
        let cut = graph.cut_into(tara);
        beyond.graphs.insert(key, Arc::new(cut));
    }
    assert_eq!(
        fish_given_to_tara_by_clonmacnoise(&mut beyond).0,
        0,
        "beyond the store's distance the producer gives nothing"
    );
}

/// Review 2: `TravelRules::parse` admits a transfer of six thousand million thousand-hours, which the exact search can hold as an exact fraction.
/// The whole seconds it is chosen on saturate instead of panicking, the graph of the exact reader is built, and the store prepares for it.
#[test]
fn a_transfer_too_long_for_a_u64_of_seconds_builds_the_graph_and_prepares_the_store() {
    let (scenario, mut rules, states) = fixture();
    rules.transfer_thousandths = 6_000_000_000_000_000_000;
    let (mut ways, _) = ways_of(&scenario, &rules, &states);
    ways.prepare().unwrap();
    assert!(ways.store().searches() > 0, "the routes were worked");
    // The exact reader builds the same graph and finds its routes.
    let mut too_long = false;
    for (party, key) in ways.kinds() {
        let graph = ways.graph(&key, &party).unwrap();
        too_long |= graph.edges().iter().any(|edge| {
            &edge.hours * ExactRatio::from(3600) > ExactRatio::from_integer(u64::MAX.into())
        });
        for (_, node) in ways.places.clone() {
            TransitionGraph::forward(&graph, node, None, &[]).unwrap();
        }
    }
    assert!(
        too_long,
        "some transition of the fixture takes over a u64 of seconds: the transfer"
    );
}

/// Review 2: a route with no crossing, wholly inside the visiting radius of its first place (the shipped cart way from Ardagh to Tethbae's
/// seat) has no way to trim. The opening reads it as a way of no time, an expedition refuses it, and the clipper is asked about it once: what
/// came of it is kept until the stretches change (read from the store's contents and the tally of cuts asked, which counts a cut that
/// failed too). A route with a crossing is never that (CK-489): the barge way from Loch Léin to Inisfallen is a way of its own legs.
#[test]
fn a_way_wholly_inside_the_first_radius_is_asked_of_the_clipper_once_and_kept() {
    let (scenario, rules, states) = shipped();
    let (mut ways, watch) = ways_of(&scenario, &rules, &states);
    let cart = party("cart");
    let (home, other) = ("ardagh", "tethbae_seat");
    let within = crate::game::expedition_route::WITHIN_RADIUS;
    let first = ways.clipped_hours(home, other, &cart).unwrap();
    assert_eq!(
        first,
        Some(ExactRatio::ZERO),
        "the opening reads a way of no time"
    );
    assert_eq!(counts(&watch).cut_calls, 1, "the clipper was asked");
    assert_eq!(ways.store().trims(), 1, "and what came of it is kept");
    // Asked again, for the opening and for an expedition: the same answers, and the clipper is not asked again.
    assert_eq!(ways.clipped_hours(home, other, &cart).unwrap(), first);
    assert_eq!(
        ways.journey(home, other, &cart, Modes::LAND, Way::Out)
            .unwrap_err(),
        within,
        "an expedition's refusal is kept as it was"
    );
    assert_eq!(
        ways.journey(home, other, &cart, Modes::LAND, Way::Out)
            .unwrap_err(),
        within
    );
    // The opening's way is by the party's usual paces on every mode; the expedition's by land: each is its own question, asked once.
    assert!(
        counts(&watch).cut_calls <= 2,
        "{} cuts for two kinds of question, each asked more than once",
        counts(&watch).cut_calls
    );
    let before = counts(&watch).cut_calls;
    for _ in 0..3 {
        ways.clipped_hours(home, other, &cart).unwrap();
        ways.journey(home, other, &cart, Modes::LAND, Way::Out)
            .unwrap_err();
    }
    assert_eq!(counts(&watch).cut_calls, before, "no further cut");
    // A way that is not wholly inside, a place beyond the neighbourhood and a place the network does not join stay what they were.
    assert!(
        ways.journey(
            "tara",
            "clonmacnoise",
            &party("cart"),
            Modes::LAND,
            Way::Out
        )
        .unwrap()
        .is_some()
    );
    // The stretches changing drops what was kept: the clipper is asked again.
    let before = counts(&watch).cut_calls;
    let mut worn = states.clone();
    for way in worn.values_mut() {
        way.condition = way.condition.saturating_sub(1);
    }
    ways.begin(worn).unwrap();
    assert_eq!(ways.store().trims(), 0);
    ways.clipped_hours(home, other, &cart).unwrap();
    assert_eq!(counts(&watch).cut_calls, before + 1);
    // CK-489: the shipped barge way across Loch Léin to Inisfallen, within the radius of both ends, crosses water: it is a way of its
    // own legs, with hours, and an expedition is given it.
    let barge = party("barge");
    let hours = ways
        .clipped_hours("locha_lein", "inisfallen", &barge)
        .unwrap()
        .expect("a way");
    assert!(hours > ExactRatio::ZERO, "{hours} h");
    assert!(
        ways.journey("locha_lein", "inisfallen", &barge, Modes::WATER, Way::Out)
            .unwrap()
            .is_some_and(|journey| journey.legs.iter().any(|leg| leg.key[0] == 3))
    );
}

/// CK-489 rule 5: a way with a crossing is a way of its own legs. Two places whose radii overlap across water (`b` and `isle` of the fixture,
/// with the shipped delays): the opening's nearness reads the hours of the crossing, and an expedition is given the way. On the base the
/// opening read it as a way of no time. With a tide that is open every hour (a wait of 0) the way across a tidal connector of no length is the connector alone: no
/// hours, and still a way, not the refusal of a way that never leaves the radius.
#[test]
fn a_way_with_a_crossing_is_read_by_its_legs_and_is_no_way_of_no_time() {
    let (scenario, rules, states) = fixture();
    let (mut ways, _) = ways_of(&scenario, &rules, &states);
    let barge = party("barge");
    let hours = ways
        .clipped_hours("b", "isle", &barge)
        .unwrap()
        .expect("a way");
    assert_eq!(
        hours,
        ExactRatio::from_signed(13_310_339, 3_000_000),
        "the boarding, the strait, the landing and the walk, not a way of no time"
    );
    let journey = ways
        .journey("b", "isle", &barge, Modes::BOTH, Way::Out)
        .unwrap()
        .expect("an expedition is given the way");
    assert_eq!(journey.legs.len(), 4);
    // A level that opens every hour, a wait of 0: the way across a connector of no length is the connector alone.
    let dry = tide_support::at_level(&rules, 1000);
    let (mut ways, _) = ways_of(&scenario, &dry, &states);
    let cart = party("cart");
    assert_eq!(
        ways.clipped_hours("b", "tide", &cart).unwrap(),
        Some(ExactRatio::ZERO),
        "the opening reads no hours"
    );
    let journey = ways
        .journey("b", "tide", &cart, Modes::LAND, Way::Out)
        .unwrap()
        .expect("an expedition is given it, not refused as a way that never leaves the radius");
    assert_eq!(journey.legs.len(), 1);
    assert_eq!(
        journey.hours(ck_economy::Paces::uniform(1000)),
        ExactRatio::ZERO,
        "and crosses at once"
    );
}

/// Review 3: the quick first test reads the stored seconds uncapped. With a transfer that puts the stored round trip of a pair over a `u64` of
/// seconds, the pair is given to a look when `limit + margin` hours of the fastest pace cover it, to the hour, and left out one hour less.
#[test]
fn the_quick_first_test_reads_a_stored_round_trip_over_a_u64_of_seconds_to_the_hour() {
    let (scenario, mut rules, states) = fixture();
    rules.transfer_thousandths = 6_000_000_000_000_000_000;
    let boat = party("barge");
    let (mut ways, _) = ways_of(&scenario, &rules, &states);
    ways.prepare().unwrap();
    let mut found = None;
    'search: for (home, _) in ways.places.clone() {
        for (other, _) in ways.neighbourhood(&home).to_vec() {
            if let (Some(out), Some(back)) = (
                ways.stored_seconds(&home, &other, &boat, false).unwrap(),
                ways.stored_seconds(&home, &other, &boat, true).unwrap(),
            ) && out + back > u128::from(u64::MAX)
                && ways.destinations(&home, &boat).unwrap().contains(&other)
            {
                found = Some((home.clone(), other, out + back));
                break 'search;
            }
        }
    }
    let (home, other, trip) =
        found.expect("a pair whose stored round trip is over a u64 of seconds");
    let fastest = ck_economy::Paces {
        land: 1000,
        water: 1000,
    };
    let limit = 1_u64;
    let needed = u64::try_from(trip.div_ceil(3600)).unwrap();
    for (margin, given) in [(needed - limit, true), (needed - limit - 1, false)] {
        let (scenario, rules, states) =
            with_margin((scenario.clone(), rules.clone(), states.clone()), margin);
        let (mut ways, _) = ways_of(&scenario, &rules, &states);
        let kept = ways
            .candidates(&home, &boat, fastest, limit)
            .unwrap()
            .unwrap();
        assert_eq!(
            kept.contains(&other),
            given,
            "{home} -> {other}: {trip} s against {} h",
            limit + margin
        );
    }
}

// ---- CK-487: the neighbourhood's distance, worked out from the travel limits ----

/// The shipped travel rules with every speed cut to a hundredth (at least 1), so that a limit of some hours reaches a few kilometres and the
/// fixture's places, under four kilometres apart, lie on either side of it.
fn slow(rules: &TravelRules) -> TravelRules {
    let mut slow = rules.clone();
    for profile in slow.profiles.values_mut() {
        let scale = |speed: u64| (speed / 100).max(1);
        profile.path = profile.path.map(|speeds| speeds.map(scale));
        profile.road = profile.road.map(|speeds| speeds.map(scale));
        profile.river = profile.river.map(scale);
        profile.lough = profile.lough.map(scale);
        profile.sea = profile.sea.map(scale);
    }
    slow
}

/// The routes of the fixture over rules whose neighbourhood distance is worked out from `economy` as the game works it out.
fn ways_for(
    scenario: &ck_map::Scenario,
    travel: &TravelRules,
    economy: &ck_economy::Rules,
    states: &BTreeMap<u64, WayState>,
) -> (NetworkWays, SearchWatch) {
    let watch = SearchWatch::default();
    let network = Arc::new(TradeNetwork {
        scenario: scenario.clone(),
        rules: travel.clone(),
        neighbours: BTreeMap::new(),
        radius_m: 2000,
        reach: Reach::of(travel, economy),
    });
    let mut ways = NetworkWays::new(network, Some(Arc::clone(&watch)));
    ways.begin(states.clone()).unwrap();
    (ways, watch)
}

fn names(near: &[(String, u64)]) -> Vec<&str> {
    let mut names: Vec<&str> = near.iter().map(|(name, _)| name.as_str()).collect();
    names.sort_unstable();
    names
}

/// The distances of a legal huge limit (CK-487 review 1): a limit that passes the rules' validation, as large as a TOML integer can be, must
/// not panic in a checked build or wrap in an unchecked one (the rules' validation asks only that a limit is positive). The product with 999 (`18 465 209 282 992 545 x 999` is above `u64::MAX`) and the
/// doubled radius are worked in wide numbers, and the distance is brought back to 64 bits once, saturating.
#[test]
fn a_huge_legal_limit_gives_a_saturated_distance_and_no_overflow() {
    let (_, rules, _) = fixture();
    let mut economy = ck_economy::fixtures::shipped();
    let reviewed = 18_465_209_282_992_545_u64;
    assert!(
        u128::from(reviewed) * 999 > u128::from(u64::MAX),
        "the review's example overflows 64 bits"
    );
    for limit in [reviewed, u64::MAX / 2, u64::MAX] {
        economy.expedition.limit_hours.clear();
        economy
            .expedition
            .limit_hours
            .insert("peasant".to_owned(), limit);
        let reach = Reach::of(&rules, &economy);
        assert_eq!(reach.limit_m(limit), u64::MAX, "{limit}: saturated");
        assert_eq!(
            reach.store_m(),
            Some(u64::MAX),
            "{limit}: the store's distance"
        );
    }
    // A radius as large as a 64-bit number is doubled in wide numbers, not before the saturating addition.
    economy.expedition.visit_radius_m = u64::MAX;
    economy
        .expedition
        .limit_hours
        .insert("peasant".to_owned(), 1);
    let reach = Reach::of(&rules, &economy);
    assert_eq!(reach.limit_m(1), u64::MAX);
    assert_eq!(reach.store_m(), Some(u64::MAX));
    // The shipped distances are unchanged.
    let shipped = Reach::of(&rules, &ck_economy::fixtures::shipped());
    assert_eq!(shipped.limit_m(48), 72_640);
    assert_eq!(shipped.store_m(), Some(209_920));
}

/// Rule 2, 3 and 5 on the shipped rules: the top speed is a road of the top level at the fastest land pace (2 200 x 1 300 / 1 000), the
/// distance of a limit is out and back at it between the two visiting radii, and the store's is the greatest of the limits' and the
/// opening's.
#[test]
fn the_distances_are_worked_out_from_the_shipped_limits_and_speeds() {
    let (_, rules, _) = fixture();
    let economy = ck_economy::fixtures::shipped();
    let reach = Reach::of(&rules, &economy);
    assert_eq!(reach.top_speed_mh, 2_860);
    assert_eq!(
        reach.limit_m(48),
        72_640,
        "ceil(48 x 2 860 / 2) + 2 x 2 000"
    );
    assert_eq!(reach.limit_m(144), 209_920);
    let opening = &economy.expedition.opening;
    // The opening's: a producer whose way out takes at most `999 x limit / reach_pm` hours at pace 1 000, whose top speed is 2 200.
    let nearness = (999_u64 * 144 * 2_200).div_ceil(opening.reach_pm) + 2 * 2_000;
    assert_eq!(
        reach.store_m(),
        Some(reach.limit_m(144).max(nearness)),
        "the store's distance"
    );
    assert_eq!(reach.store_m(), Some(209_920));
    // Rules with no limit have no distance.
    let mut none = economy.clone();
    none.expedition.limit_hours.clear();
    assert_eq!(Reach::of(&rules, &none).store_m(), None);
    // The top speed follows the speeds and the paces of the rules: a river faster than a road is the top, and water has its own pace.
    let mut quick = rules.clone();
    quick.profiles.get_mut("currach").unwrap().river = Some(4_000);
    assert_eq!(quick.top_speed_mh(1_300, 1_000), 4_000);
    assert_eq!(quick.top_speed_mh(1_300, 2_000), 8_000);
    assert_eq!(
        quick.top_speed_mh(1_001, 1_000),
        4_000,
        "rounded up: 2 202.2 is under it"
    );
    assert_eq!(rules.top_speed_mh(1_001, 1), 2_203, "rounded up: 2 202.2");
}

/// Rules that give the key `reach_km` are refused, naming it (rule 1).
#[test]
fn rules_that_set_the_neighbourhoods_distance_are_refused() {
    let shipped = std::fs::read_to_string(root().join("assets/game/travel.toml")).unwrap();
    assert!(TravelRules::parse(&shipped).is_ok());
    assert!(
        !shipped.contains("reach_km"),
        "the shipped rules do not set it"
    );
    let problem = TravelRules::parse(&format!("reach_km = 250\n{shipped}")).unwrap_err();
    assert!(problem.contains("reach_km"), "{problem}");
}

/// Rules 4, 5, 6 and 7, on the fixture with two kinds of pop of different limits (peasant 1 hour, clergy 2): the store holds the places
/// inside the longer limit's distance of a home; a look of the longer limit is given what lies inside that distance and one of the
/// shorter limit what lies inside its own, a place one metre inside a limit's distance is given and one a metre outside is not; no way is
/// trimmed for a place the distance leaves out; and a limit raised gives the place just outside, with nothing else changed.
#[test]
fn a_look_is_given_the_places_inside_its_limits_distance_and_the_store_holds_those_inside_the_longest()
 {
    let (scenario, rules, states) = fixture();
    // The quick first test is out of the way (a margin far over every way here): the distance is what is under test.
    let mut travel = rules;
    travel.screen_margin_hours = 10_000;
    let economy = |radius: u64, peasant: u64, clergy: u64| {
        let mut economy = ck_economy::fixtures::rules_with(&["covered_wagon", "currach"]);
        economy.expedition.visit_radius_m = radius;
        economy.expedition.limit_hours.clear();
        economy
            .expedition
            .limit_hours
            .insert("peasant".to_owned(), peasant);
        economy
            .expedition
            .limit_hours
            .insert("clergy".to_owned(), clergy);
        economy
    };
    let fastest = ck_economy::Paces {
        land: 1300,
        water: 1000,
    };
    let currach = party("currach");
    // The ground distances from `a`: c and e 949 m, d 1 424, tide 2 848, isle 2 849, shore 3 323, b 3 797. With a visiting radius of 1 metre
    // a limit of 1 hour reaches 1 432 m and one of 2 hours 2 862 m (the top speed is 2 860).
    let (mut ways, watch) = ways_for(&scenario, &travel, &economy(1, 1, 2), &states);
    assert_eq!(ways.network.reach.limit_m(1), 1_432);
    assert_eq!(ways.network.reach.limit_m(2), 2_862);
    assert_eq!(ways.network.reach.store_m(), Some(2_862));
    assert_eq!(
        names(ways.neighbourhood("a")),
        ["c", "d", "e", "isle", "tide"],
        "the store holds what lies inside the longest limit's distance, shore and b are beyond it"
    );
    let given = |ways: &mut NetworkWays, limit| {
        let mut places = ways
            .candidates("a", &currach, fastest, limit)
            .unwrap()
            .expect("a screen");
        places.sort();
        places
    };
    assert_eq!(
        given(&mut ways, 1),
        ["c", "d", "e"],
        "a look of 1 hour is given what lies inside 1 432 m (d, at 1 424, is just inside)"
    );
    assert_eq!(
        given(&mut ways, 2),
        ["c", "d", "e", "isle", "tide"],
        "a look of 2 hours is given what lies inside 2 862 m (isle, at 2 849)"
    );
    assert_eq!(
        counts(&watch).clips,
        0,
        "no way is trimmed for the first filter"
    );
    assert_eq!(ways.store().trims(), 0);
    // A metre either side: a radius of 709 m makes a limit of 1 hour reach 2 848 m, the tide's own distance, and isle (2 849) is a metre outside.
    let (mut ways, _) = ways_for(&scenario, &travel, &economy(709, 1, 1), &states);
    assert_eq!(ways.network.reach.limit_m(1), 2_848);
    assert_eq!(
        given(&mut ways, 1),
        ["c", "d", "e", "tide"],
        "the tide, exactly at the distance, is given and isle, a metre beyond it, is not"
    );
    // It follows the rules: the limit raised, with nothing else changed, gives the place just outside.
    let (mut ways, _) = ways_for(&scenario, &travel, &economy(709, 2, 2), &states);
    assert_eq!(
        given(&mut ways, 2),
        ["b", "c", "d", "e", "isle", "shore", "tide"],
        "isle, shore and b are inside the raised limit's distance (4 278 m)"
    );
}

/// The opening's fleets (rule 5, rule 7): a noble's barge is given when a barge alone reaches another place **within the store's distance**
/// of its home and comes back. On the fixture the barge alone reaches only `e` from `a` (949 m): with the distance a little under it the
/// noble of `a`, on the mainland, is given its cart and no boat, and with a limit raised so that `e` is inside it, the barge.
#[test]
fn a_noble_is_given_a_barge_only_when_a_place_a_barge_alone_reaches_is_inside_the_store_distance() {
    let (scenario, rules, states) = fixture();
    let travel = slow(&rules);
    let fleet = |limit: u64| {
        let mut economy = ck_economy::fixtures::rules();
        economy.expedition.looks = true;
        economy.expedition.visit_radius_m = 300;
        economy.expedition.limit_hours.clear();
        economy
            .expedition
            .limit_hours
            .insert("noble".to_owned(), limit);
        let (mut ways, _) = ways_for(&scenario, &travel, &economy, &states);
        let mut home = ck_economy::fixtures::place(&economy, 3);
        "a".clone_into(&mut home.id);
        home.pops[0].kind = "noble".to_owned();
        let mut state = ck_economy::fixtures::world(vec![home]);
        let handoff = ck_economy::fixtures::no_imports(&economy, &mut state);
        let start = ck_sim::GameTime::from_date(ck_sim::Date {
            year: 768,
            month: 3,
            day: 10,
            hour: 6,
        })
        .unwrap()
        .hours();
        ck_economy::run_opening(
            &economy,
            &mut state,
            &handoff,
            None,
            start,
            42,
            &mut ways,
            &mut (),
        )
        .unwrap();
        let store = ways.network.reach.store_m().unwrap();
        let fleet: Vec<String> = state.places[0]
            .trade
            .vehicles
            .iter()
            .filter(|vehicle| vehicle.pop == 0)
            .map(|vehicle| economy.vehicles[vehicle.kind as usize].id.clone())
            .collect();
        (store, fleet)
    };
    // The top speed of the slowed rules is 29 m an hour (2 200 x 1 300 / 1 000 / 100, rounded up): the distance of a limit of 1 hour is
    // 15 + 600 = 615 m, under `e`'s 949; of 40 hours 580 + 600 = 1 180 m.
    let (store, short) = fleet(1);
    assert!(store < 949, "e is beyond the store's distance: {store} m");
    assert_eq!(
        short,
        ["ox_cart"],
        "a barge alone reaches no place inside it: no boat on the mainland"
    );
    let (store, long) = fleet(40);
    assert!(store >= 949, "e is inside the store's distance: {store} m");
    assert_eq!(long, ["ox_cart", "simple_barge"], "the barge");
}

/// Rules with no limit (rule 5): no distance, empty neighbourhoods, an empty store and nothing refused; no look and no opening goods ask
/// for a limit that is not there, and the fleets find no barge landing.
#[test]
fn rules_with_no_travel_limit_have_empty_neighbourhoods_and_an_empty_store() {
    let (scenario, rules, states) = fixture();
    let mut economy = ck_economy::fixtures::rules();
    economy.expedition.looks = true;
    economy.expedition.limit_hours.clear();
    let (mut ways, _) = ways_for(&scenario, &rules, &economy, &states);
    assert_eq!(ways.network.reach.store_m(), None);
    ways.prepare().unwrap();
    for key in ways.store().usual_keys() {
        assert_eq!(
            ways.store().usual(&key).unwrap().settled(),
            0,
            "{key:?}: no usual route is worked"
        );
    }
    let cart = party("cart");
    let barge = party("barge");
    for (home, _) in ways.places.clone() {
        assert!(ways.neighbourhood(&home).is_empty(), "{home}");
        for party in [&cart, &barge] {
            assert!(
                ways.destinations(&home, party).unwrap().is_empty(),
                "{home}"
            );
        }
        assert_eq!(
            ways.candidates(&home, &cart, ck_economy::Paces::uniform(1000), 48)
                .unwrap(),
            Some(Vec::new())
        );
    }
    // The opening runs, gives no goods by nearness, and its noble of `a` (from which a barge alone would reach `e`) is given no barge.
    assert_eq!(fish_given(&mut ways, &economy, "b", "shore").0, 0);
    let mut home = ck_economy::fixtures::place(&economy, 3);
    "a".clone_into(&mut home.id);
    home.pops[0].kind = "noble".to_owned();
    let mut state = ck_economy::fixtures::world(vec![home]);
    let handoff = ck_economy::fixtures::no_imports(&economy, &mut state);
    let start = ck_sim::GameTime::from_date(ck_sim::Date {
        year: 768,
        month: 3,
        day: 10,
        hour: 6,
    })
    .unwrap()
    .hours();
    ck_economy::run_opening(
        &economy,
        &mut state,
        &handoff,
        None,
        start,
        42,
        &mut ways,
        &mut (),
    )
    .unwrap();
    let fleet: Vec<&str> = state.places[0]
        .trade
        .vehicles
        .iter()
        .filter(|vehicle| vehicle.pop == 0)
        .map(|vehicle| economy.vehicles[vehicle.kind as usize].id.as_str())
        .collect();
    assert_eq!(
        fleet,
        ["ox_cart"],
        "no barge landing: no boat on the mainland"
    );
}

// ---- CK-493: the tide in planning ----

use crate::game::tide_support;

/// What the store says of the fixture's way between `a` and the tidal place at a level of the tide: the stored seconds out and back, and
/// the clipped way's hours out.
fn tidal_trip(
    scenario: &ck_map::Scenario,
    rules: &TravelRules,
    states: &BTreeMap<u64, WayState>,
    level: i64,
) -> (Option<u128>, Option<u128>, Option<ExactRatio>) {
    let rules = tide_support::at_level(rules, level);
    let cart = party("cart");
    let (mut ways, _) = ways_of(scenario, &rules, states);
    ways.prepare().unwrap();
    (
        ways.stored_seconds("a", "tide", &cart, false).unwrap(),
        ways.stored_seconds("a", "tide", &cart, true).unwrap(),
        ways.clipped_hours("a", "tide", &cart).unwrap(),
    )
}

/// CK-493 rule 6: every plan reads a tidal stretch as its walking time plus the worst wait the tide gives over the sample from the
/// scenario's start, which is counted here from the heights: the measured way, the store's whole seconds each way (so twice for a round
/// trip) and the clipped way's hours.
#[test]
fn a_route_over_a_tidal_stretch_holds_its_walking_time_and_the_worst_wait_each_way() {
    let (scenario, rules, states) = fixture();
    let (open_out, open_back, open_clipped) = tidal_trip(&scenario, &rules, &states, 1000);
    let (open_out, open_back, open_clipped) = (
        open_out.expect("a way out"),
        open_back.expect("a way back"),
        open_clipped.expect("a clipped way"),
    );
    let mut waits = Vec::new();
    for level in [0, -300] {
        let at = tide_support::at_level(&rules, level);
        let wait = tide_support::counted_worst_wait(&scenario, &at).expect("it opens");
        waits.push(wait);
        let measured = crate::game::travel::measure_ways(&scenario, &at).unwrap();
        let tidal: Vec<_> = measured
            .iter()
            .filter(|way| way.tidal_length_m.is_some())
            .collect();
        assert!(!tidal.is_empty());
        assert!(
            tidal
                .iter()
                .all(|way| way.land_passable && way.tidal_wait_hours == wait),
            "the measured stretch holds the counted worst wait"
        );
        let (out, back, clipped) = tidal_trip(&scenario, &rules, &states, level);
        let seconds = u128::from(wait) * 3600;
        assert_eq!(out, Some(open_out + seconds), "out, level {level}");
        assert_eq!(back, Some(open_back + seconds), "back, level {level}");
        assert_eq!(
            out.unwrap() + back.unwrap(),
            open_out + open_back + 2 * seconds,
            "a round trip counts the worst wait twice"
        );
        assert_eq!(
            clipped,
            Some(&open_clipped + ExactRatio::from(wait)),
            "the trimmed way's hours, level {level}"
        );
    }
    assert!(
        waits.iter().all(|wait| *wait > 0) && waits[0] != waits[1],
        "two different waits: {waits:?}"
    );
}

/// CK-493 rule 6: a place whose round trip fits the limit only with a shorter wait is not chosen.
#[test]
fn a_place_whose_round_trip_fits_the_limit_only_with_a_shorter_wait_is_not_given() {
    let (scenario, mut rules, states) = fixture();
    rules.screen_margin_hours = 0;
    let cart = party("cart");
    let fastest = ck_economy::Paces {
        land: 1000,
        water: 1000,
    };
    let (out, back, _) = tidal_trip(&scenario, &rules, &states, 1000);
    let trip = out.unwrap() + back.unwrap();
    // The smallest whole limit the round trip with no wait fits.
    let limit = u64::try_from(trip.div_ceil(3600)).unwrap().max(1);
    let wait = tide_support::counted_worst_wait(&scenario, &tide_support::at_level(&rules, 0))
        .expect("it opens");
    assert!(wait > 0);
    for (level, given) in [(1000, true), (0, false)] {
        let rules = tide_support::at_level(&rules, level);
        let (mut ways, _) = ways_of(&scenario, &rules, &states);
        let kept = ways
            .candidates("a", &cart, fastest, limit)
            .unwrap()
            .unwrap();
        assert_eq!(kept.contains(&"tide".to_owned()), given, "level {level}");
    }
}

/// CK-493 rule 6, a strand shut in every hour of the sample (the fixture at a level of -1000): the store holds no route over it in either
/// direction, the tidal place is no destination and has none, the opening's nearness gives it nothing, and the rules and the store load
/// and prepare without error.
#[test]
fn a_strand_that_never_opens_gives_no_route_no_destination_and_no_nearness() {
    let (scenario, rules, states) = fixture();
    let shut = tide_support::at_level(&rules, -1000);
    assert_eq!(
        tide_support::counted_worst_wait(&scenario, &shut),
        None,
        "shut in every hour of the sample"
    );
    let measured = crate::game::travel::measure_ways(&scenario, &shut).unwrap();
    assert!(
        measured
            .iter()
            .filter(|way| way.tidal_length_m.is_some())
            .all(|way| !way.land_passable),
        "the stretch cannot be crossed in planning"
    );
    let cart = party("cart");
    let (mut ways, _) = ways_of(&scenario, &shut, &states);
    ways.prepare().unwrap();
    for (from, to) in [("a", "tide"), ("b", "tide"), ("tide", "a"), ("tide", "b")] {
        for backward in [false, true] {
            assert_eq!(
                ways.stored_seconds(from, to, &cart, backward).unwrap(),
                None,
                "{from} to {to}, backward {backward}"
            );
        }
        assert!(
            ways.journey(from, to, &cart, Modes::LAND, Way::Out)
                .unwrap()
                .is_none()
        );
    }
    assert!(
        !ways
            .destinations("a", &cart)
            .unwrap()
            .contains(&"tide".to_owned()),
        "the tidal place is no destination"
    );
    assert!(
        ways.destinations("tide", &cart).unwrap().is_empty(),
        "and has none"
    );
    let near = ExactRatio::from(1000);
    assert!(
        !ways.farther_than("a", "tide", &cart, &near).unwrap(),
        "the opening's nearness is given nothing: it has no way out to leave out"
    );
    // The routes between the other places stand as they were.
    let (mut open, _) = ways_of(&scenario, &rules, &states);
    open.prepare().unwrap();
    for (from, to) in [("a", "b"), ("b", "c"), ("c", "e")] {
        assert_eq!(
            ways.stored_seconds(from, to, &cart, false).unwrap(),
            open.stored_seconds(from, to, &cart, false).unwrap(),
            "{from} to {to}"
        );
    }
}

/// A copy of the shipped `assets/game` under a root of its own (`<root>/game`), for the cases that change a rules file.
fn assets_copy(dir: &std::path::Path) -> std::path::PathBuf {
    fn copy(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    let target = dir.join("assets");
    copy(&root().join("assets/game"), &target.join("game"));
    target
}

/// CK-493 rule 3: the weather rules' table is the game's own. With another table in the asset root's `game/weather.toml` (every entry
/// zero, which the weather rules accept), the planning's worst wait of the fixture's strand and the economy rules' tide, which a party
/// waits on, are both computed over it: the same tide, and not the shipped table's.
#[test]
fn planning_and_movement_compute_the_tide_over_the_asset_roots_weather_table() {
    let (scenario_for_rules, _, _) = fixture();
    let dir = crate::testing::Dir::new();
    let assets = assets_copy(&dir.0);
    let weather = std::fs::read_to_string(assets.join("game/weather.toml")).unwrap();
    let start = weather.find("cosine = [").unwrap() + "cosine = [".len();
    let end = start + weather[start..].find(']').unwrap();
    let zeros = vec!["0"; 3600].join(",\n");
    std::fs::write(
        assets.join("game/weather.toml"),
        format!("{}\n{zeros}\n{}", &weather[..start], &weather[end..]),
    )
    .unwrap();
    // Planning: the travel rules as the game loads them.
    let travel = crate::game::setup::load_travel_rules(&assets, &scenario_for_rules).unwrap();
    // Movement: the economy rules as the game loads them (the normal, trade-off start).
    let economy = crate::game::economy::load_rules(&assets).unwrap().unwrap();
    assert_eq!(economy.tide, Some(travel.tide()), "one table for both");
    let (scenario, shipped, _) = fixture();
    let shipped_wait = tide_support::counted_worst_wait(&scenario, &shipped);
    assert!(shipped_wait.is_some_and(|wait| wait > 0));
    // Every height is zero over the zero table, so the strand is open at the middle level: no wait at all.
    assert_eq!(
        tide_support::counted_worst_wait(&scenario, &travel),
        Some(0)
    );
    let measured = crate::game::travel::measure_ways(&scenario, &travel).unwrap();
    assert!(
        measured
            .iter()
            .filter(|way| way.tidal_length_m.is_some())
            .all(|way| way.land_passable && way.tidal_wait_hours == 0),
        "the planning's worst wait is the asset root's table's"
    );
    // And a gate check reads the same table: the party's tide at any hour is open.
    let tide = economy.tide.unwrap();
    let place = tide.place(548_475, -84_512);
    assert!((0..200).all(|hour| tide.is_open(&place, hour)));
}

/// CK-493 rule 7 on the game's normal load: the removed key in the shipped `travel.toml` is refused by name though the shipped trade is
/// off (no look reads the travel rules), and so is a file with the key and no `[tide]` table.
#[test]
fn the_games_normal_load_refuses_the_removed_key_by_name_with_trade_off() {
    let (scenario_for_rules, _, _) = fixture();
    let dir = crate::testing::Dir::new();
    let assets = assets_copy(&dir.0);
    let travel = std::fs::read_to_string(assets.join("game/travel.toml")).unwrap();
    let with_key = travel.replace(
        "transfer_thousandths = 2000",
        "transfer_thousandths = 2000\ntide_thousandths = 6000",
    );
    std::fs::write(assets.join("game/travel.toml"), &with_key).unwrap();
    let error = crate::game::economy::load_rules(&assets).unwrap_err();
    assert!(error.contains("tide_thousandths"), "{error}");
    let legacy = with_key.split("\n[tide]").next().unwrap().to_owned();
    let profiles = travel.split("\n[ground]").nth(1).unwrap();
    std::fs::write(
        assets.join("game/travel.toml"),
        format!("{legacy}\n[ground]{profiles}"),
    )
    .unwrap();
    let error = crate::game::economy::load_rules(&assets).unwrap_err();
    assert!(error.contains("tide_thousandths"), "{error}");
    assert!(
        crate::game::setup::load_travel_rules(&assets, &scenario_for_rules)
            .unwrap_err()
            .contains("tide_thousandths")
    );
}

/// CK-493 rule 3: a game with no tide (no weather rules to compute it over) plays a scenario with no tidal stretch, and refuses one that has
/// one rather than open every strand.
#[test]
fn a_scenario_with_a_tidal_stretch_is_refused_by_a_game_with_no_tide() {
    let (scenario, _, _) = fixture();
    let dir = crate::testing::Dir::new();
    let assets = assets_copy(&dir.0);
    let mut rules = crate::game::economy::load_rules(&assets).unwrap().unwrap();
    assert!(
        crate::game::setup::require_the_tide_for_tidal_stretches(&scenario, Some(&rules)).is_ok()
    );
    rules.tide = None;
    let error = crate::game::setup::require_the_tide_for_tidal_stretches(&scenario, Some(&rules))
        .unwrap_err();
    assert!(error.contains("tidal stretch"), "{error}");
    // A scenario with no tidal stretch needs no tide, and no economy rules need none either.
    let mut flat = scenario.clone();
    flat.network
        .as_mut()
        .unwrap()
        .stretches
        .retain(|stretch| !stretch.tidal);
    assert!(crate::game::setup::require_the_tide_for_tidal_stretches(&flat, Some(&rules)).is_ok());
    assert!(crate::game::setup::require_the_tide_for_tidal_stretches(&scenario, None).is_ok());
}

/// CK-493 rule 3, the route setup of a game with trade looks on and no weather rules: a network with no tidal stretch plans without a
/// tide (its travel rules validated all the same), and a tidal one is refused, since it has no table to compute its tide over.
#[test]
fn route_setup_with_looks_on_and_no_weather_rules_serves_a_flat_network_and_refuses_a_tidal_one() {
    let (tidal, _, _) = fixture();
    let dir = crate::testing::Dir::new();
    let assets = assets_copy(&dir.0);
    std::fs::remove_file(assets.join("game/weather.toml")).unwrap();
    let mut rules = crate::game::economy::load_rules(&assets).unwrap().unwrap();
    assert!(rules.tide.is_none(), "no weather rules, no tide");
    rules.expedition.looks = true;
    let mut flat = tidal.clone();
    flat.network
        .as_mut()
        .unwrap()
        .stretches
        .retain(|stretch| !stretch.tidal);
    let neighbours = BTreeMap::new();
    let made = crate::game::setup::trade_routes(&flat, &assets, Some(&rules), &neighbours).unwrap();
    assert!(made.is_some(), "a network with no tidal stretch is served");
    let refused = crate::game::setup::trade_routes(&tidal, &assets, Some(&rules), &neighbours)
        .err()
        .expect("a tidal network has no table to compute its tide over");
    assert!(refused.contains("tidal stretch"), "{refused}");
    // A flat network never opens the weather rules: a file that would fail to parse is not read by its route setup, and a tidal network
    // that needs the table reports the file.
    std::fs::write(assets.join("game/weather.toml"), "this is { not toml").unwrap();
    assert!(
        crate::game::setup::trade_routes(&flat, &assets, Some(&rules), &neighbours)
            .unwrap()
            .is_some(),
        "a malformed weather file is not read for a flat network"
    );
    let malformed = crate::game::setup::trade_routes(&tidal, &assets, Some(&rules), &neighbours)
        .err()
        .expect("a tidal network reads the weather rules");
    assert!(malformed.contains("weather.toml"), "{malformed}");
    std::fs::remove_file(assets.join("game/weather.toml")).unwrap();
    // The travel file is validated in both cases: the removed key is refused with no weather rules too.
    let travel = std::fs::read_to_string(assets.join("game/travel.toml")).unwrap();
    std::fs::write(
        assets.join("game/travel.toml"),
        travel.replace(
            "transfer_thousandths = 2000",
            "transfer_thousandths = 2000\ntide_thousandths = 6000",
        ),
    )
    .unwrap();
    let error = crate::game::setup::trade_routes(&flat, &assets, Some(&rules), &neighbours)
        .err()
        .expect("the removed key is refused");
    assert!(error.contains("tide_thousandths"), "{error}");
}

#[test]
fn concurrent_journey_answers_and_store_match_serial_journeys_in_reverse_order() {
    use super::Trim;

    let (scenario, rules, states) = fixture();
    let (mut serial, _) = ways_of(&scenario, &rules, &states);
    let (mut concurrent, _) = ways_of(&scenario, &rules, &states);
    let party = Party {
        profile: "cart".into(),
        boat_only: false,
    };
    let (from, _) = serial.places().first().unwrap();
    let home = from.clone();
    let destinations = serial.destinations(&home, &party).unwrap();
    assert!(destinations.len() >= 2);
    let questions: Vec<_> = destinations
        .iter()
        .filter(|other| **other != home)
        .flat_map(|other| [Way::Out, Way::Back].map(|way| (other, way)))
        .collect();
    assert!(questions.len() >= 4);
    let expected: Vec<_> = questions
        .iter()
        .map(|(other, way)| serial.journey(&home, other, &party, Modes::LAND, *way))
        .collect();
    assert!(expected.iter().any(|answer| matches!(answer, Ok(Some(_)))));
    {
        let query = concurrent.concurrent_journey().unwrap();
        for ((other, way), expected) in questions.iter().zip(&expected).rev() {
            assert_eq!(&query(&home, other, &party, Modes::LAND, *way), expected);
        }
    }
    let serial = serial.store();
    let concurrent = concurrent.store();
    let keys = serial.usual_keys();
    assert_eq!(keys, concurrent.usual_keys());
    for key in keys {
        let original = serial.usual(&key).unwrap();
        let after = concurrent.usual(&key).unwrap();
        for node in &scenario.network.as_ref().unwrap().nodes {
            assert_eq!(original.seconds(node.id), after.seconds(node.id));
            assert_eq!(
                original.to(node.id).map(|path| original.stable_edges(path)),
                after.to(node.id).map(|path| after.stable_edges(path))
            );
        }
    }
    assert_eq!(serial.trims(), questions.len());
    assert_eq!(concurrent.trims(), serial.trims());
    assert_eq!(serial.temporaries(), concurrent.temporaries());
    for (other, way) in questions {
        let key = (
            home.clone(),
            other.clone(),
            (
                party.profile.clone(),
                party.boat_only,
                Modes::LAND.usual_paces(),
            ),
            way == Way::Out,
            false,
        );
        match (serial.trimmed(&key), concurrent.trimmed(&key)) {
            (Some(Trim::Route(original)), Some(Trim::Route(after))) => assert_eq!(original, after),
            (Some(Trim::NoRoute), Some(Trim::NoRoute))
            | (Some(Trim::WithinRadius), Some(Trim::WithinRadius)) => {}
            (original, after) => {
                panic!("the stored routes for {key:?} differ: {original:?}, {after:?}")
            }
        }
    }
}

#[path = "trade_ways_reach_tests.rs"]
mod reach_tests;
