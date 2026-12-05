//! CK-489: a trader has arrived at a place only when within its visiting radius on land joined to it. The cases read the ways the
//! journey builder cuts (their legs, hours and arrival point) on the fixture network, whose places are all within a radius of each other
//! across water and tide, and on the shipped scenario. The ways of routes with no crossing are compared with a record taken on the
//! accepted base (`expedition_route_crossing_base.txt`).

use std::collections::BTreeMap;

use ck_sim::travel::{TravelRules, WayState};

use super::super::tide_support;
use super::*;

const BASE: &str = include_str!("expedition_route_crossing_base.txt");

const KINDS: [&str; 3] = ["cart", "barge", "currach"];

/// The homes of the shipped record, spread over the island (a coast, the south, the middle, the north, an island).
const HOMES: [&str; 5] = ["tara", "cork", "clonmacnoise", "armagh", "killeany"];

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load(directory: &str) -> (ck_map::Scenario, TravelRules, BTreeMap<u64, WayState>) {
    let scenario = ck_map::load_scenario(root().join(directory)).unwrap();
    let rules = TravelRules::parse(
        &std::fs::read_to_string(root().join("assets/game/travel.toml")).unwrap(),
    )
    .unwrap();
    let states = crate::game::trade_ways::starting_states(&scenario);
    (scenario, rules, states)
}

fn fixture() -> (ck_map::Scenario, TravelRules, BTreeMap<u64, WayState>) {
    load("crates/map/tests/network/scenarios/fixture")
}

const FIXTURE_PLACES: [&str; 8] = ["a", "b", "c", "d", "e", "isle", "shore", "tide"];

fn node(scenario: &ck_map::Scenario, name: &str) -> u64 {
    scenario
        .network
        .as_ref()
        .unwrap()
        .place_node(name)
        .unwrap()
        .id
}

fn hours_of(journey: &Journey) -> BigRational {
    journey
        .legs
        .iter()
        .fold(whole(0), |sum, leg| sum + leg.hours(1000))
}

/// The way from one place to another at the shipped radius, for a kind of party, cut as the game cuts it.
fn way_between(
    (scenario, rules, states): &(ck_map::Scenario, TravelRules, BTreeMap<u64, WayState>),
    kind: &str,
    from: &str,
    to: &str,
) -> Journey {
    let base = &rules.profiles[kind];
    let builder = JourneyBuilder::new(scenario, rules, base, base, states, 2000).unwrap();
    builder
        .way(node(scenario, from), node(scenario, to))
        .unwrap_or_else(|problem| panic!("{kind} {from} to {to}: {problem}"))
}

fn kinds_of(journey: &Journey) -> Vec<[u64; 3]> {
    journey
        .legs
        .iter()
        .map(|leg| [leg.key[0], leg.key[1], leg.key[2]])
        .collect()
}

/// The centre of a place and its visiting radius, in fixed-point units, as the cut reads them.
fn disc(scenario: &ck_map::Scenario, name: &str, radius_m: u64) -> (Point, BigRational) {
    let n = scenario.network.as_ref().unwrap();
    let cell = n.place_node(name).unwrap().cell;
    let side = n.cell_side_mm[usize::try_from(cell[1]).unwrap()];
    (
        centre(scenario, cell),
        ratio(
            i64::try_from(radius_m * 1000).unwrap() * CELL_UNITS,
            i64::try_from(side).unwrap(),
        ),
    )
}

fn within(scenario: &ck_map::Scenario, point: [i64; 2], name: &str) -> bool {
    let (centre, radius) = disc(scenario, name, 2000);
    distance_squared(&(whole(point[0]), whole(point[1])), &centre) <= &radius * &radius
}

fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |digest, byte| {
        (digest ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// One way as a line of the record: its legs, hours and arrival, and a digest of every leg's terms, delays and frozen path.
fn describe(outcome: &Result<Journey, String>) -> String {
    match outcome {
        Ok(journey) => format!(
            "legs {} hours {} arrival {:?} digest {:016x}",
            journey.legs.len(),
            hours_of(journey),
            journey.arrival,
            fnv(&format!("{:?}{:?}", journey.legs, journey.arrival))
        ),
        Err(problem) => format!("error {problem}"),
    }
}

/// Every way of a set of homes to a set of places, for each kind of party, at the shipped radius: `(label, crossing, line)` where the label
/// names the kind, the home and the place, and `crossing` says whether the route that was cut has a crossing (read from the route, whole).
fn record(
    world: &(ck_map::Scenario, TravelRules, BTreeMap<u64, WayState>),
    homes: &[(String, Vec<String>)],
) -> Vec<(String, bool, String)> {
    let (scenario, rules, states) = world;
    let mut rows = Vec::new();
    for kind in KINDS {
        let base = &rules.profiles[kind];
        let builder = JourneyBuilder::new(scenario, rules, base, base, states, 2000).unwrap();
        for (home, places) in homes {
            let from = node(scenario, home);
            let routes = builder.planner.routes_from(scenario, states, from).unwrap();
            for place in places {
                let to = node(scenario, place);
                let Some(trip) = routes.itinerary(scenario, builder.planner.ways(), to, rules)
                else {
                    continue;
                };
                let crossing = trip.iter().any(|leg| crossing_span(leg).is_some());
                let outcome = builder.way_in(&routes, from, to, false, true);
                rows.push((
                    format!("{kind} {home}>{place}"),
                    crossing,
                    describe(&outcome),
                ));
            }
        }
    }
    rows
}

fn fixture_homes() -> Vec<(String, Vec<String>)> {
    FIXTURE_PLACES
        .iter()
        .map(|home| {
            (
                (*home).to_owned(),
                FIXTURE_PLACES
                    .iter()
                    .filter(|place| *place != home)
                    .map(|place| (*place).to_owned())
                    .collect(),
            )
        })
        .collect()
}

fn shipped_homes(scenario: &ck_map::Scenario) -> Vec<(String, Vec<String>)> {
    let around = crate::game::setup::nearby_places(scenario, 40_000);
    HOMES
        .iter()
        .map(|home| {
            (
                (*home).to_owned(),
                around[*home]
                    .iter()
                    .filter(|place| {
                        scenario
                            .network
                            .as_ref()
                            .unwrap()
                            .place_node(&place.id)
                            .is_some()
                    })
                    .map(|place| place.id.clone())
                    .collect(),
            )
        })
        .collect()
}

/// The lines of the record for a scenario, as the file holds them: `scenario label crossing|-: line`.
fn lines(name: &str, rows: &[(String, bool, String)]) -> Vec<String> {
    rows.iter()
        .map(|(label, crossing, line)| {
            format!(
                "{name} {label} {}: {line}",
                if *crossing { "crossing" } else { "-" }
            )
        })
        .collect()
}

/// The points of the whole route (cut at no radius) where it crosses, and every point of it up to the last crossing: a water way, a strait
/// and a tidal stretch lie along all their path, the delay of a boarding or a landing at one point.
fn crossing_points(
    world: &(ck_map::Scenario, TravelRules, BTreeMap<u64, WayState>),
    kind: &str,
    from: &str,
    to: &str,
) -> (Vec<[i64; 2]>, Vec<[i64; 2]>) {
    let (scenario, rules, states) = world;
    let base = &rules.profiles[kind];
    let builder = JourneyBuilder::new(scenario, rules, base, base, states, 0).unwrap();
    let (a, b) = (node(scenario, from), node(scenario, to));
    let routes = builder.planner.routes_from(scenario, states, a).unwrap();
    let trip = routes
        .itinerary(scenario, builder.planner.ways(), b, rules)
        .unwrap();
    let whole_way = builder.way_in(&routes, a, b, false, true).unwrap();
    assert_eq!(
        whole_way.legs.len(),
        trip.len(),
        "the whole route, leg for leg"
    );
    let last = trip
        .iter()
        .rposition(|leg| crossing_span(leg).is_some())
        .expect("a crossing");
    let (mut crossings, mut before) = (Vec::new(), Vec::new());
    for (index, (leg, kept)) in trip.iter().zip(&whole_way.legs).enumerate().take(last + 1) {
        let path = &kept.path;
        let delay_at = |boarding: bool| {
            if boarding {
                path.last().copied()
            } else {
                path.first().copied()
            }
        };
        let (own, through): (Vec<[i64; 2]>, Vec<[i64; 2]>) = match &leg.kind {
            TripKind::Land { .. } => (Vec::new(), path.clone()),
            TripKind::Transfer { boarding, .. } => {
                let point: Vec<[i64; 2]> = delay_at(*boarding).into_iter().collect();
                // The approach of a boarding is walked before its delay; a landing's is walked after, which is past the crossing.
                let through = if index == last && !*boarding {
                    point.clone()
                } else {
                    path.clone()
                };
                (point, through)
            }
            _ => (path.clone(), path.clone()),
        };
        crossings.extend(own);
        before.extend(through);
    }
    (crossings, before)
}

/// Whether a crossing of the route to `to` lies wholly outside the visiting radius of both places, and the route does not come within the
/// radius of `to` before its last crossing: the case the cut leaves as it was.
fn crossing_in_the_middle(
    world: &(ck_map::Scenario, TravelRules, BTreeMap<u64, WayState>),
    kind: &str,
    from: &str,
    to: &str,
) -> bool {
    let (crossings, before) = crossing_points(world, kind, from, to);
    let scenario = &world.0;
    crossings
        .iter()
        .all(|point| !within(scenario, *point, from) && !within(scenario, *point, to))
        && before.iter().all(|point| !within(scenario, *point, to))
}

/// Asserts every line of the record taken on the base, of the routes with no crossing and of one scenario, to be the line now cut.
/// Returns how many.
fn compare_no_crossing(scenario: &str, now: &[String]) -> usize {
    let marker = |line: &str| line.split(": ").next().unwrap().ends_with(" crossing");
    let before: BTreeMap<&str, &str> = BASE
        .lines()
        .filter(|line| line.starts_with(scenario) && !marker(line))
        .map(|line| line.split_once(": ").unwrap())
        .collect();
    let mut compared = 0;
    for line in now.iter().filter(|line| !marker(line)) {
        let (label, rest) = line.split_once(": ").unwrap();
        let recorded = before
            .get(label)
            .unwrap_or_else(|| panic!("{label}: not in the record of the base"));
        assert_eq!(rest, *recorded, "{label}: the way is the accepted one");
        compared += 1;
    }
    assert_eq!(compared, before.len(), "every way of the record is cut now");
    compared
}

/// No crossing: the way is the accepted one, leg for leg and hour for hour, for every home, place and kind of the fixture.
#[test]
fn a_route_with_no_crossing_is_cut_as_it_was_on_the_fixture() {
    let rows = lines("fixture", &record(&fixture(), &fixture_homes()));
    let compared = compare_no_crossing("fixture ", &rows);
    assert!(compared >= 40, "{compared} ways with no crossing");
}

/// The same for five homes spread over the shipped island and every place within 40 km of each.
#[test]
fn app_long_a_route_with_no_crossing_is_cut_as_it_was_on_the_shipped_scenario() {
    let world = load("assets/scenarios/ireland-768");
    let rows = lines("shipped", &record(&world, &shipped_homes(&world.0)));
    let compared = compare_no_crossing("shipped ", &rows);
    assert!(compared >= 60, "{compared} ways with no crossing");
}

/// A crossing in the middle of a route, more than a radius from both places, on a route that does not come within the destination's radius
/// before it: the way is the accepted one. Any other crossing of the shipped record lies in a radius and is a way changed.
#[test]
fn app_long_a_crossing_in_the_middle_of_a_route_leaves_its_way_as_it_was() {
    let world = load("assets/scenarios/ireland-768");
    let rows = record(&world, &shipped_homes(&world.0));
    let (mut middle, mut changed) = (0, 0);
    for (label, crossing, line) in &rows {
        if !*crossing {
            continue;
        }
        let (kind, pair) = label.split_once(' ').unwrap();
        let (home, place) = pair.split_once('>').unwrap();
        let recorded = BASE
            .lines()
            .find_map(|base| base.strip_prefix(&format!("shipped {label} crossing: ")))
            .unwrap_or_else(|| panic!("{label}: not in the record of the base"));
        if crossing_in_the_middle(&world, kind, home, place) {
            assert_eq!(line, recorded, "{label}: a crossing in the middle");
            middle += 1;
        } else {
            assert_ne!(line, recorded, "{label}: a crossing in a radius");
            changed += 1;
        }
    }
    assert!(middle >= 4, "{middle} ways with a crossing in the middle");
    assert!(changed >= 10, "{changed} ways with a crossing in a radius");
}

/// An island destination: the mainland shore of `isle` lies within its radius, and the way to it from `e` is boarded, crossed and landed.
/// On the base the way ended on the mainland shore with none of them (no leg, no hours, arriving at [735275223, 491143168]).
#[test]
fn a_way_to_an_island_place_ends_on_the_island_after_the_landing() {
    let world = fixture();
    let out = way_between(&world, "currach", "e", "isle");
    assert_eq!(kinds_of(&out), [[2, 6, 1], [3, 6, 8], [2, 8, 0]]);
    let hours: Vec<BigRational> = out.legs.iter().map(|leg| leg.hours(1000)).collect();
    assert_eq!(
        hours,
        [whole(2), ratio(4_750_117, 2_000_000), whole(2)],
        "the boarding delay, the water way and the landing delay"
    );
    assert_eq!(hours_of(&out), ratio(12_750_117, 2_000_000));
    assert_eq!(out.arrival, [735_395_840, 491_110_400]);
    assert!(within(&world.0, out.arrival, "isle"), "on the island");
    assert_eq!(
        out.legs.last().and_then(|leg| leg.path.last()),
        Some(&out.arrival),
        "where the landing is"
    );
    // The expedition starts back from the island: it is moved to where its way back starts, on the island too, and that way holds the
    // boarding, the water way and the landing.
    let back = way_between(&world, "currach", "isle", "e");
    assert_eq!(kinds_of(&back), [[2, 8, 1], [3, 8, 6], [2, 6, 0]]);
    assert_eq!(hours_of(&back), ratio(12_750_117, 2_000_000));
    let starts = back.legs[0].path[0];
    assert!(
        within(&world.0, starts, "isle"),
        "on the island: {starts:?}"
    );
    assert_eq!(starts, out.arrival, "where its way out ended");
    // A destination by water of no length (a lough step) is the same: boarding, water, landing.
    let lough = way_between(&world, "barge", "d", "isle");
    assert_eq!(kinds_of(&lough), [[2, 4, 1], [3, 4, 9], [2, 9, 0]]);
    assert_eq!(hours_of(&lough), whole(4));
}

/// An island home (the same fixture, the way back): the way starts at the boarding, whose delay is counted, although the route has not yet
/// gone a radius from the home's centre (on the base it had no leg).
#[test]
fn a_way_from_an_island_place_starts_at_the_boarding() {
    let world = fixture();
    let out = way_between(&world, "barge", "isle", "b");
    assert_eq!(
        kinds_of(&out),
        [[2, u64::MAX, 1], [4, 0, 0], [2, u64::MAX, 0], [0, 0, 1]],
        "the boarding, the strait, the landing and the walk on"
    );
    assert_eq!(out.legs[0].hours(1000), whole(2), "the boarding delay");
    assert!(out.legs[0].terms.is_empty(), "a delay alone");
    assert!(
        within(&world.0, out.legs[0].path[0], "isle"),
        "the way starts within the radius of the home's centre"
    );
    assert_eq!(hours_of(&out), ratio(6_655_171, 1_500_000));
}

/// A tidal place: the way to it ends after the tidal stretch and holds the whole tide wait; the way out of it starts with the tidal
/// stretch and holds the whole wait (on the base neither had a leg).
#[test]
fn a_way_to_and_from_a_tidal_place_holds_the_tide_wait_whole() {
    let world = fixture();
    let (scenario, rules, states) = world;
    let mut waits = Vec::new();
    for level in [0, -300] {
        let rules = tide_support::at_level(&rules, level);
        let world = (scenario.clone(), rules.clone(), states.clone());
        let counted = tide_support::counted_worst_wait(&scenario, &rules).expect("it opens");
        waits.push(counted);
        let wait = whole(i64::try_from(counted).unwrap());
        let out = way_between(&world, "cart", "a", "tide");
        assert_eq!(kinds_of(&out), [[0, 7, 0], [0, 8, 0], [1, 11, 0]]);
        assert_eq!(out.legs[2].hours(1000), wait, "the whole tide wait");
        assert_eq!(out.arrival, [735_428_608, 490_946_560]);
        let back = way_between(&world, "cart", "tide", "a");
        assert_eq!(kinds_of(&back), [[1, 11, 1], [0, 8, 1], [0, 7, 1]]);
        assert_eq!(back.legs[0].hours(1000), wait, "the whole tide wait");
    }
    assert!(
        waits.iter().all(|wait| *wait > 0) && waits[0] != waits[1],
        "two different waits: {waits:?}"
    );
}

/// A tidal connector of no length (as the shipped map's two), with the shipped wait: at the destination's cut the way ends after the
/// connector, its last leg, which holds the whole wait; at the home's cut the way starts with it, its first leg. With a wait of 0 it is
/// still a leg of the way in both, the way's hours are those of its other legs, and where the way is the connector alone it takes no time.
#[test]
fn a_tidal_connector_of_no_length_is_on_the_way_at_both_cuts_whatever_its_wait() {
    let (scenario, rules, states) = fixture();
    let mut ways = Vec::new();
    // The shipped level, and a level that opens every hour (a wait of 0).
    for level in [0, 1000] {
        let rules = tide_support::at_level(&rules, level);
        let world = (scenario.clone(), rules.clone(), states.clone());
        let to = way_between(&world, "cart", "a", "tide");
        let from = way_between(&world, "cart", "tide", "a");
        let alone = way_between(&world, "cart", "b", "tide");
        let wait = whole(
            i64::try_from(tide_support::counted_worst_wait(&scenario, &rules).unwrap()).unwrap(),
        );
        assert_eq!(to.legs.last().map(|leg| leg.key), Some([1, 11, 0, 0]));
        assert_eq!(
            to.legs.last().map(|leg| leg.hours(1000)),
            Some(wait.clone())
        );
        assert_eq!(from.legs.first().map(|leg| leg.key), Some([1, 11, 1, 0]));
        assert_eq!(
            from.legs.first().map(|leg| leg.hours(1000)),
            Some(wait.clone())
        );
        assert_eq!(kinds_of(&alone), [[1, 11, 0]], "the connector alone");
        assert_eq!(hours_of(&alone), wait);
        ways.push((to, from, alone));
    }
    let ((shipped_to, shipped_from, _), (none_to, none_from, none_alone)) = (&ways[0], &ways[1]);
    assert_eq!(
        kinds_of(none_to),
        kinds_of(shipped_to),
        "still a leg of the way"
    );
    assert_eq!(kinds_of(none_from), kinds_of(shipped_from));
    let shipped_wait = whole(
        i64::try_from(
            tide_support::counted_worst_wait(&scenario, &tide_support::at_level(&rules, 0))
                .unwrap(),
        )
        .unwrap(),
    );
    assert!(shipped_wait > whole(0));
    assert_eq!(
        hours_of(none_to),
        hours_of(shipped_to) - shipped_wait,
        "the hours are those of the other legs"
    );
    assert_eq!(
        hours_of(none_alone),
        whole(0),
        "the connector alone takes no time"
    );
    assert_eq!(none_alone.legs.len(), 1);
}

/// A crossing at a cut is kept whole with its delays, and a way's legs time it at any pace as before: the boarding and landing delays do
/// not scale with the pace.
#[test]
fn the_delays_of_a_crossing_at_a_cut_are_counted_in_full_at_any_pace() {
    let world = fixture();
    let out = way_between(&world, "currach", "e", "isle");
    for pace in [250, 1000, 2000] {
        assert_eq!(out.legs[0].hours(pace), whole(2));
        assert_eq!(out.legs[2].hours(pace), whole(2));
    }
    assert!(out.legs[1].hours(2000) < out.legs[1].hours(1000));
}
