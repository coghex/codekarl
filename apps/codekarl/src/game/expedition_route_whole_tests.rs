//! CK-494: a way trimmed in whole numbers is the exact clipper's way, with the one difference the rounding of its works and delays.
//!
//! Each case trims the same route twice, by the whole-number trimmer (`way_cut`) and by the exact clipper (`way_cut_exact`), with the same
//! tables, and compares: the legs in order with the same keys, modes, delays and tide gates, the same terms' speeds, the same cuts to the
//! same whole millimetre, the same frozen paths and the same arrival point; each work and each delay within half a millionth of the exact
//! value.

use std::collections::BTreeMap;

use ck_sim::travel::{TravelRules, WayState};

use super::super::stretch_tables::StretchTables;
use super::super::travel::TravelPlanner;
use super::*;

const KINDS: [&str; 3] = ["cart", "barge", "currach"];

const HOMES: [&str; 5] = ["tara", "cork", "clonmacnoise", "armagh", "killeany"];

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

type World = (ck_map::Scenario, TravelRules, BTreeMap<u64, WayState>);

fn load(directory: &str) -> World {
    let scenario = ck_map::load_scenario(root().join(directory)).unwrap();
    let rules = TravelRules::parse(
        &std::fs::read_to_string(root().join("assets/game/travel.toml")).unwrap(),
    )
    .unwrap();
    let states = crate::game::trade_ways::starting_states(&scenario);
    (scenario, rules, states)
}

fn node(scenario: &ck_map::Scenario, name: &str) -> u64 {
    scenario
        .network
        .as_ref()
        .unwrap()
        .place_node(name)
        .unwrap()
        .id
}

/// Half a millionth.
fn half_millionth() -> BigRational {
    ratio(1, 2_000_000)
}

fn within_half_millionth(whole: &BigRational, exact: &BigRational) -> bool {
    let difference = if whole > exact {
        whole - exact
    } else {
        exact - whole
    };
    difference <= half_millionth()
}

/// The most a leg's hours at a pace can differ between the whole-number way and the exact one (rule 3): half a millionth of an hour for
/// each delay it holds, and for each term half a millionth of the work's unit over the term's speed at that pace.
fn difference_bound(leg: &Leg, pace: u32) -> BigRational {
    let mut bound = half_millionth();
    for term in &leg.terms {
        let probe = Leg {
            terms: vec![Term {
                work: half_millionth(),
                speed: term.speed.clone(),
            }],
            fixed: ratio(0, 1),
            ..leg.clone()
        };
        bound += probe.hours(pace);
    }
    bound
}

fn hours_at(way: &Journey, pace: u32) -> BigRational {
    way.legs
        .iter()
        .fold(ratio(0, 1), |sum, leg| sum + leg.hours(pace))
}

/// The paces the hours are compared at: the least a load can give, a slow one, walking pace and the fastest.
const PACES: [u32; 4] = [1, 250, 1000, 3000];

/// What the comparison of one way found: whether the whole-number way differs from the exact one in some work or delay, which only the
/// whole-number trimmer's rounding does.
fn same_way(
    label: &str,
    whole_way: &Result<(Journey, Cut), String>,
    exact_way: &Result<(Journey, Cut), String>,
) -> bool {
    let (Ok((whole_way, whole_cut)), Ok((exact_way, exact_cut))) = (whole_way, exact_way) else {
        assert_eq!(
            whole_way.as_ref().err(),
            exact_way.as_ref().err(),
            "{label}: both fail or neither"
        );
        return false;
    };
    assert_eq!(whole_way.arrival, exact_way.arrival, "{label}: arrival");
    assert_eq!(
        (whole_cut.start.leg, &whole_cut.start.along),
        (exact_cut.start.leg, &exact_cut.start.along),
        "{label}: the cut at the start"
    );
    assert_eq!(
        (whole_cut.end.leg, &whole_cut.end.along),
        (exact_cut.end.leg, &exact_cut.end.along),
        "{label}: the cut at the end"
    );
    assert_eq!(
        whole_way.legs.len(),
        exact_way.legs.len(),
        "{label}: the legs"
    );
    let mut rounded = false;
    for (index, (a, b)) in whole_way.legs.iter().zip(&exact_way.legs).enumerate() {
        let at = format!("{label} leg {index}");
        assert_eq!(
            (a.mode, a.delays, a.key, a.tide, &a.path, &a.along),
            (b.mode, b.delays, b.key, b.tide, &b.path, &b.along),
            "{at}"
        );
        assert_eq!(a.terms.len(), b.terms.len(), "{at}: terms");
        for (x, y) in a.terms.iter().zip(&b.terms) {
            assert_eq!(x.speed, y.speed, "{at}: speed");
            assert!(within_half_millionth(&x.work, &y.work), "{at}: work");
            rounded |= x.work != y.work;
        }
        assert!(within_half_millionth(&a.fixed, &b.fixed), "{at}: delay");
        rounded |= a.fixed != b.fixed;
        for pace in PACES {
            let (hours_a, hours_b) = (a.hours(pace), b.hours(pace));
            let difference = if hours_a > hours_b {
                &hours_a - &hours_b
            } else {
                &hours_b - &hours_a
            };
            assert!(
                difference <= difference_bound(b, pace),
                "{at}: hours at pace {pace} differ by {difference}"
            );
        }
    }
    rounded
}

/// Trims every way of `homes` to `places` for every kind both ways and compares them. Returns the ways compared and how many differed in
/// some work or delay by rounding.
fn compare(world: &World, homes: &[(String, Vec<String>)]) -> (u32, u32) {
    compare_at(world, homes, 2000)
}

/// [`compare`] at a visiting radius.
fn compare_at(world: &World, homes: &[(String, Vec<String>)], radius_m: u64) -> (u32, u32) {
    let (scenario, rules, states) = world;
    let tables = StretchTables::default();
    let (mut compared, mut rounded) = (0, 0);
    for kind in KINDS {
        let base = &rules.profiles[kind];
        let planner = TravelPlanner::new(scenario, base, rules).unwrap();
        let builder = JourneyBuilder::with_planner(
            scenario,
            rules,
            base,
            &planner,
            states,
            radius_m,
            Some(&tables),
        );
        for (home, places) in homes {
            let from = node(scenario, home);
            let routes = planner.routes_from(scenario, states, from).unwrap();
            for place in places {
                let to = node(scenario, place);
                if routes
                    .itinerary(scenario, planner.ways(), to, rules)
                    .is_none()
                {
                    continue;
                }
                for geometry in [false, true] {
                    let whole_way = builder.way_cut(&routes, from, to, false, geometry, None);
                    let exact_way = builder.way_cut_exact(&routes, from, to, false, geometry, None);
                    let label = format!("{kind} {home}>{place} geometry {geometry}");
                    rounded += u32::from(same_way(&label, &whole_way, &exact_way));
                    compared += 1;
                }
            }
        }
    }
    (compared, rounded)
}

#[test]
fn the_fixture_network_trimmed_in_whole_numbers_is_the_exact_clippers_way_with_rounded_works() {
    let world = load("crates/map/tests/network/scenarios/fixture");
    let places = ["a", "b", "c", "d", "e", "isle", "shore", "tide"];
    let homes: Vec<(String, Vec<String>)> = places
        .iter()
        .map(|home| {
            (
                (*home).to_owned(),
                places
                    .iter()
                    .filter(|place| place != &home)
                    .map(|place| (*place).to_owned())
                    .collect(),
            )
        })
        .collect();
    // The fixture's lengths are whole millimetres and its works come out whole millionths, so its ways are equal to the exact ones in
    // every quantity; the shipped scenario's are not.
    let (compared, _) = compare(&world, &homes);
    assert!(compared >= 100, "{compared} ways compared");
}

#[test]
fn app_long_the_shipped_scenario_trimmed_in_whole_numbers_is_the_exact_clippers_way_with_rounded_works()
 {
    let world = load("assets/scenarios/ireland-768");
    let around = crate::game::setup::nearby_places(&world.0, 40_000);
    let homes: Vec<(String, Vec<String>)> = HOMES
        .iter()
        .map(|home| {
            (
                (*home).to_owned(),
                around[*home]
                    .iter()
                    .filter(|place| {
                        world
                            .0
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
        .collect();
    let (compared, rounded) = compare(&world, &homes);
    assert!(compared >= 200, "{compared} ways compared");
    assert!(
        rounded > compared / 2,
        "most ways were made in whole numbers: {rounded} of {compared}"
    );
}

/// Every decision of the trim is the exact one wherever the radius puts a cut: a sweep of visiting radii, from a few metres to several
/// kilometres, puts the cuts of the fixture's ways at places that graze a radius, that fall exactly on one and that fall at the end of a
/// leg and the start of the next; at each the whole-number way is the exact clipper's, leg for leg and cut for cut.
#[test]
fn the_cuts_are_the_exact_clippers_at_every_radius_of_a_sweep() {
    let (scenario, rules, states) = load("crates/map/tests/network/scenarios/fixture");
    let places = ["a", "b", "c", "d", "e", "isle", "shore", "tide"];
    let tables = StretchTables::default();
    let mut compared = 0_u32;
    for radius_m in [
        1, 2, 3, 5, 8, 13, 21, 34, 55, 89, 144, 233, 377, 610, 987, 1000, 1001, 1597, 1999, 2000,
        2001, 2584, 3000, 4181, 6765,
    ] {
        for kind in KINDS {
            let base = &rules.profiles[kind];
            let planner = TravelPlanner::new(&scenario, base, &rules).unwrap();
            let builder = JourneyBuilder::with_planner(
                &scenario,
                &rules,
                base,
                &planner,
                &states,
                radius_m,
                Some(&tables),
            );
            for home in places {
                let from = node(&scenario, home);
                let routes = planner.routes_from(&scenario, &states, from).unwrap();
                for place in places.iter().filter(|place| **place != home) {
                    let to = node(&scenario, place);
                    if routes
                        .itinerary(&scenario, planner.ways(), to, &rules)
                        .is_none()
                    {
                        continue;
                    }
                    let whole_way = builder.way_cut(&routes, from, to, false, true, None);
                    let exact_way = builder.way_cut_exact(&routes, from, to, false, true, None);
                    same_way(
                        &format!("{radius_m} m {kind} {home}>{place}"),
                        &whole_way,
                        &exact_way,
                    );
                    compared += 1;
                }
            }
        }
    }
    assert!(compared >= 1500, "{compared} ways compared");
}

/// The same on the shipped scenario for two homes and visiting radii that put cuts all along the routes.
#[test]
fn app_long_the_shipped_cuts_are_the_exact_clippers_at_radii_of_a_sweep() {
    let (scenario, rules, states) = load("assets/scenarios/ireland-768");
    let around = crate::game::setup::nearby_places(&scenario, 25_000);
    let tables = StretchTables::default();
    let mut compared = 0_u32;
    for radius_m in [500, 1000, 1500, 2000, 2500, 3333] {
        for kind in ["cart", "currach"] {
            let base = &rules.profiles[kind];
            let planner = TravelPlanner::new(&scenario, base, &rules).unwrap();
            let builder = JourneyBuilder::with_planner(
                &scenario,
                &rules,
                base,
                &planner,
                &states,
                radius_m,
                Some(&tables),
            );
            for home in ["tara", "killeany"] {
                let from = node(&scenario, home);
                let routes = planner.routes_from(&scenario, &states, from).unwrap();
                for place in around[home].iter().filter(|place| {
                    scenario
                        .network
                        .as_ref()
                        .unwrap()
                        .place_node(&place.id)
                        .is_some()
                }) {
                    let to = node(&scenario, &place.id);
                    if routes
                        .itinerary(&scenario, planner.ways(), to, &rules)
                        .is_none()
                    {
                        continue;
                    }
                    let whole_way = builder.way_cut(&routes, from, to, false, true, None);
                    let exact_way = builder.way_cut_exact(&routes, from, to, false, true, None);
                    same_way(
                        &format!("{radius_m} m {kind} {home}>{}", place.id),
                        &whole_way,
                        &exact_way,
                    );
                    compared += 1;
                }
            }
        }
    }
    assert!(compared >= 60, "{compared} ways compared");
}

/// A round trip over the fixture: the two ways together, as the travel limit reads them, differ from the exact trims' by no more than the
/// sum of the two ways' differences, at the least pace a load can have and at others.
#[test]
fn the_hours_of_a_round_trip_are_within_the_sum_of_the_two_ways_differences() {
    let (scenario, rules, states) = load("crates/map/tests/network/scenarios/fixture");
    let places = ["a", "b", "c", "d", "e", "isle", "shore"];
    let tables = StretchTables::default();
    let mut compared = 0_u32;
    for kind in KINDS {
        let base = &rules.profiles[kind];
        let planner = TravelPlanner::new(&scenario, base, &rules).unwrap();
        let builder = JourneyBuilder::with_planner(
            &scenario,
            &rules,
            base,
            &planner,
            &states,
            2000,
            Some(&tables),
        );
        for home in places {
            for place in places.iter().filter(|place| **place != home) {
                let (from, to) = (node(&scenario, home), node(&scenario, place));
                let trips = [(from, to), (to, from)].map(|(a, b)| {
                    let routes = planner.routes_from(&scenario, &states, a).unwrap();
                    (
                        builder.way_cut(&routes, a, b, false, false, None),
                        builder.way_cut_exact(&routes, a, b, false, false, None),
                    )
                });
                let [(out_whole, out_exact), (back_whole, back_exact)] = trips;
                let (
                    Ok((out_whole, _)),
                    Ok((out_exact, _)),
                    Ok((back_whole, _)),
                    Ok((back_exact, _)),
                ) = (out_whole, out_exact, back_whole, back_exact)
                else {
                    continue;
                };
                for pace in PACES {
                    let whole_hours = hours_at(&out_whole, pace) + hours_at(&back_whole, pace);
                    let exact_hours = hours_at(&out_exact, pace) + hours_at(&back_exact, pace);
                    let difference = if whole_hours > exact_hours {
                        &whole_hours - &exact_hours
                    } else {
                        &exact_hours - &whole_hours
                    };
                    let bound = out_exact
                        .legs
                        .iter()
                        .chain(&back_exact.legs)
                        .fold(ratio(0, 1), |sum, leg| sum + difference_bound(leg, pace));
                    assert!(
                        difference <= bound,
                        "{kind} {home}<>{place} at pace {pace}: {difference} over {bound}"
                    );
                }
                compared += 1;
            }
        }
    }
    assert!(compared >= 30, "{compared} round trips compared");
}

/// Cell sides that are not alike, so that the steps of the fixture's water and land are of odd numbers of micrometres: the diagonal step
/// between a lake cell and a sea cell, which is travelled half at each speed, is then of an odd length whose half is not a whole
/// micrometre. The whole-number trim is still the exact clipper's way, with each work within half a millionth of the exact value.
#[test]
fn ways_over_steps_of_odd_lengths_are_within_half_a_millionth_of_the_exact_works() {
    let (mut scenario, rules, states) = load("crates/map/tests/network/scenarios/fixture");
    for (row, side) in scenario
        .network
        .as_mut()
        .unwrap()
        .cell_side_mm
        .iter_mut()
        .enumerate()
    {
        *side += u64::try_from(row % 3).unwrap();
    }
    let world = (scenario, rules, states);
    let places = ["a", "b", "c", "d", "e", "isle", "shore", "tide"];
    let homes: Vec<(String, Vec<String>)> = places
        .iter()
        .map(|home| {
            (
                (*home).to_owned(),
                places
                    .iter()
                    .filter(|place| place != &home)
                    .map(|place| (*place).to_owned())
                    .collect(),
            )
        })
        .collect();
    // A small radius, so that the first and the last leg of a way are partial, and their works are the part of an odd length kept.
    let (compared, _) = compare_at(&world, &homes, 400);
    assert!(compared >= 100, "{compared} ways compared");
}

/// A route the exact clipper can make but whose work does not fit machine whole numbers is made by it, not refused: a tidal stretch of a
/// thousand million kilometres (a stretch's length is any positive number of metres), trimmed with the cut given, is the exact clipper's
/// way, work for work.
#[test]
fn a_work_that_overflows_machine_numbers_is_made_by_the_exact_clipper_not_refused() {
    let (mut scenario, rules, states) = load("crates/map/tests/network/scenarios/fixture");
    for stretch in &mut scenario.network.as_mut().unwrap().stretches {
        if stretch.tidal {
            stretch.length_m = 1_000_000_000_000;
        }
    }
    let tables = StretchTables::default();
    let base = &rules.profiles["cart"];
    let planner = TravelPlanner::new(&scenario, base, &rules).unwrap();
    let builder = JourneyBuilder::with_planner(
        &scenario,
        &rules,
        base,
        &planner,
        &states,
        2000,
        Some(&tables),
    );
    let (from, to) = (node(&scenario, "a"), node(&scenario, "tide"));
    let routes = planner.routes_from(&scenario, &states, from).unwrap();
    let trip = routes
        .itinerary(&scenario, planner.ways(), to, &rules)
        .expect("a route");
    assert!(
        trip.iter()
            .any(|leg| matches!(leg.kind, TripKind::Tidal { .. })),
        "the route crosses the tidal stretch"
    );
    // The whole route, from its first point to its last: a cut that needs no scan.
    let last = trip.len() - 1;
    let cut = Cut {
        start: Along {
            leg: 0,
            along: whole(0),
        },
        end: Along {
            leg: last,
            along: trip[last].length_mm.clone(),
        },
    };
    let trimmer = whole_clip::WholeTrimmer {
        scenario: &scenario,
        ways: planner.ways(),
        rules: &rules,
        base,
        states: &states,
        radius_m: 2000,
        tables: &tables,
    };
    assert!(
        trimmer
            .way_cut(&routes, &trip, from, to, true, Some(&cut))
            .unwrap()
            .is_none(),
        "the whole numbers decline a number that does not fit them"
    );
    let whole_way = builder.way_cut(&routes, from, to, false, true, Some(&cut));
    let exact_way = builder.way_cut_exact(&routes, from, to, false, true, Some(&cut));
    assert_eq!(
        whole_way, exact_way,
        "the dispatch is the exact clipper's way and cut"
    );
    assert!(
        whole_way.is_ok(),
        "the exact clipper makes the way: {:?}",
        whole_way.as_ref().err()
    );
    same_way(
        "a tidal stretch of a thousand million kilometres",
        &whole_way,
        &exact_way,
    );
    let (Ok((made, _)), Ok((exact, _))) = (&whole_way, &exact_way) else {
        unreachable!()
    };
    assert_eq!(
        made.legs, exact.legs,
        "the exact clipper's own legs, exactly"
    );
}

/// A landing's approach over land of no length: the transfer is at the node, as `Routes::position` places it, and not at the shore it
/// would have started from (the fixture's landings have a shore a cell away from their node). Both clippers give the same way and the same
/// arrival point whichever transfer ends it.
#[test]
fn a_transfer_of_no_length_is_at_the_node_in_both_clippers() {
    let (mut scenario, rules, states) = load("crates/map/tests/network/scenarios/fixture");
    for landing in &mut scenario.network.as_mut().unwrap().landings {
        landing.approach_m = 0;
    }
    let places = ["a", "b", "c", "d", "e", "isle", "shore", "tide"];
    let world = (scenario, rules, states);
    let homes: Vec<(String, Vec<String>)> = places
        .iter()
        .map(|home| {
            (
                (*home).to_owned(),
                places
                    .iter()
                    .filter(|place| place != &home)
                    .map(|place| (*place).to_owned())
                    .collect(),
            )
        })
        .collect();
    for radius_m in [2000, 800] {
        let (compared, _) = compare_at(&world, &homes, radius_m);
        assert!(compared >= 100, "{compared} ways compared at {radius_m} m");
    }
}

/// The decision to skip a leg that cannot come within the radius is the exact clipper's, wherever the gap lies against the reach: over cell
/// sides, approaches and radii that put the last leg's start within a map unit of its reach, every way is the same in both clippers.
#[test]
fn the_skip_of_a_leg_that_cannot_reach_the_circle_is_the_exact_clippers_at_its_edge() {
    let (scenario, rules, states) = load("crates/map/tests/network/scenarios/fixture");
    let places = ["a", "b", "c", "d", "e", "isle", "shore", "tide"];
    let homes: Vec<(String, Vec<String>)> = places
        .iter()
        .map(|home| {
            (
                (*home).to_owned(),
                places
                    .iter()
                    .filter(|place| place != &home)
                    .map(|place| (*place).to_owned())
                    .collect(),
            )
        })
        .collect();
    let mut compared = 0;
    for side in [1_000_000_u64, 1_000_010, 1_000_011, 999_999] {
        for approach in [1_u64, 600, 1500] {
            let mut varied = scenario.clone();
            let network = varied.network.as_mut().unwrap();
            for row in &mut network.cell_side_mm {
                *row = side;
            }
            for landing in &mut network.landings {
                landing.approach_m = approach;
            }
            let world = (varied, rules.clone(), states.clone());
            for radius_m in [400, 700, 1000, 2000] {
                compared += compare_at(&world, &homes, radius_m).0;
            }
        }
    }
    assert!(compared >= 1000, "{compared} ways compared");
}

/// A constructed itinerary and network for a contact between two samples: one land stretch of a single diagonal step from the cell (5, 5)
/// to the cell (6, 6), the home at its first cell and a third place at (5, 6), which lies 0.7071 of a cell from the middle of the step and
/// a cell from both its ends. The home's row has sides of 1,000,000 mm, so that its radius (100 m) is a tenth of a cell and is left near
/// the start of the step; the third place's row has sides of 141,343 mm, so that its radius is 0.70750 of a cell, a hair over the
/// distance of the step's middle from the place. Neither end of the step is within that radius, and the samples (every 100,000 mm) that lie
/// either side of the middle are not either: the path comes within it only between two samples.
fn contact_world() -> StepWorld {
    step_world([5, 6], 141_343)
}

/// The world of a land step from the cell (5, 5) to the cell (6, 6): the destination at the cell `away_cell`, the rows' sides 1,000,000
/// mm and `row_six_side` mm.
type StepWorld = (
    ck_map::Scenario,
    TravelRules,
    BTreeMap<u64, WayState>,
    u64,
    u64,
    usize,
);

fn step_world(away_cell: [i32; 2], row_six_side: u64) -> StepWorld {
    let (mut scenario, rules, states) = load("crates/map/tests/network/scenarios/fixture");
    let network = scenario.network.as_mut().unwrap();
    network.cell_side_mm[5] = 1_000_000;
    network.cell_side_mm[6] = row_six_side;
    let stretch_id = network
        .stretches
        .iter()
        .find(|stretch| !stretch.tidal)
        .unwrap()
        .id;
    network
        .stretches
        .iter_mut()
        .find(|stretch| stretch.id == stretch_id)
        .unwrap()
        .cells = vec![[5, 5], [6, 6]];
    let places: Vec<u64> = network
        .nodes
        .iter()
        .filter(|node| node.kind == ck_map::LandNodeKind::Place)
        .map(|node| node.id)
        .take(2)
        .collect();
    let (home, away) = (places[0], places[1]);
    for (id, cell) in [(home, [5, 5]), (away, away_cell)] {
        network
            .nodes
            .iter_mut()
            .find(|node| node.id == id)
            .unwrap()
            .cell = cell;
    }
    (
        scenario,
        rules,
        states,
        home,
        away,
        usize::try_from(stretch_id).unwrap(),
    )
}

fn step_trip(
    scenario: &ck_map::Scenario,
    planner: &TravelPlanner,
    stretch_id: usize,
    extra: BigRational,
) -> Vec<TripLeg> {
    let index = planner
        .ways()
        .iter()
        .position(|way| way.id == u64::try_from(stretch_id).unwrap())
        .unwrap();
    let length = crate::game::travel::land_step_length(scenario, [5, 5], [6, 6]).unwrap() + extra;
    vec![TripLeg {
        kind: TripKind::Land {
            way: index,
            backward: false,
        },
        length_mm: length,
        hours: ratio(0, 1),
    }]
}

/// CK-494 rule 4, a contact between two samples: the whole-number scan leaves the way to the exact clipper (the exact clipper finds the
/// contact at the nearest point of the piece and cuts it at the least whole millimetre inside the circle), and the way the exact clipper makes
/// is the one the geometry gives: the cut is the least whole millimetre at which the path is within the radius, checked here against the
/// geometry in exact arithmetic.
#[test]
fn a_contact_between_two_samples_is_left_to_the_exact_clipper_and_cut_at_the_least_millimetre_inside()
 {
    let (scenario, rules, states, home, away, stretch_id) = contact_world();
    let tables = StretchTables::default();
    let base = &rules.profiles["cart"];
    let planner = TravelPlanner::new(&scenario, base, &rules).unwrap();
    let routes = planner.routes_from(&scenario, &states, home).unwrap();
    let trip = step_trip(&scenario, &planner, stretch_id, ratio(0, 1));
    let builder = JourneyBuilder::with_planner(
        &scenario,
        &rules,
        base,
        &planner,
        &states,
        100,
        Some(&tables),
    );
    let trimmer = whole_clip::WholeTrimmer {
        scenario: &scenario,
        ways: planner.ways(),
        rules: &rules,
        base,
        states: &states,
        radius_m: 100,
        tables: &tables,
    };
    assert!(
        trimmer
            .way_cut(&routes, &trip, home, away, true, None)
            .unwrap()
            .is_none(),
        "the whole-number scan leaves a contact between two samples to the exact clipper"
    );
    let (way, cut) = builder
        .exact_way_cut(&routes, &trip, home, away, true, None)
        .unwrap();
    // The geometry, exactly: the path is the straight step from (5, 5) to (6, 6) (in cell units of 32,768), the third place is at
    // (5, 6), the radius is 100 m over a side of 141,343 mm.
    let (a, c) = (centre(&scenario, [5, 5]), centre(&scenario, [5, 6]));
    let length = trip[0].length_mm.clone();
    let radius = ratio(100_000 * CELL_UNITS, 141_343);
    let inside = |millimetres: i64| {
        let t = ratio(millimetres, 1) / &length;
        let point = (&a.0 + &t * whole(CELL_UNITS), &a.1 + &t * whole(CELL_UNITS));
        let (dx, dy) = (&point.0 - &c.0, &point.1 - &c.1);
        &dx * &dx + &dy * &dy <= &radius * &radius
    };
    let cut_at = i64::try_from(cut.end.along.to_integer()).unwrap();
    assert_eq!(cut.end.leg, 0);
    assert!(cut.end.along.is_integer(), "a whole millimetre");
    assert!(
        inside(cut_at) && !inside(cut_at - 1),
        "the least whole millimetre inside the radius: {cut_at}"
    );
    assert_eq!(way.legs.len(), 1);
    // The dispatch gives that way and that cut: the final exact journey and cut.
    let (dispatched_way, dispatched_cut) = builder
        .way_cut_of(&routes, &trip, home, away, true, None)
        .unwrap();
    assert_eq!(dispatched_way, way, "the exact clipper's way");
    assert_eq!(dispatched_cut, cut, "the exact clipper's cut");
}

/// CK-494 rule 4, a cut between millimetres: a piece of path of 100,000 mm over 32,768 map units has a map unit at 3.0517578125 mm
/// (3,125 / 1,024 mm), where a cut that touches a circle at one map unit along it would be made. A cut that is not whole millimetres is not
/// held by the whole numbers (the control, a whole millimetre, is), and the dispatch gives the exact clipper's way, with that cut, its
/// arrival point, its works and its leg.
#[test]
fn a_cut_between_millimetres_is_the_exact_clippers_way_with_that_cut() {
    let (scenario, rules, states, home, away, stretch_id) = step_world([6, 6], 1_000_000);
    let tables = StretchTables::default();
    let base = &rules.profiles["cart"];
    let planner = TravelPlanner::new(&scenario, base, &rules).unwrap();
    let routes = planner.routes_from(&scenario, &states, home).unwrap();
    let builder = JourneyBuilder::with_planner(
        &scenario,
        &rules,
        base,
        &planner,
        &states,
        100,
        Some(&tables),
    );
    let trimmer = whole_clip::WholeTrimmer {
        scenario: &scenario,
        ways: planner.ways(),
        rules: &rules,
        base,
        states: &states,
        radius_m: 100,
        tables: &tables,
    };
    let trip = step_trip(&scenario, &planner, stretch_id, ratio(0, 1));
    let along = |millimetres: BigRational| Cut {
        start: Along {
            leg: 0,
            along: whole(0),
        },
        end: Along {
            leg: 0,
            along: millimetres,
        },
    };
    // The control: a whole millimetre is held by the whole numbers, and the dispatch gives their way.
    let control = along(whole(4));
    let held = trimmer
        .way_cut(&routes, &trip, home, away, true, Some(&control))
        .unwrap()
        .expect("a whole millimetre is held");
    assert_eq!(
        builder
            .way_cut_of(&routes, &trip, home, away, true, Some(&control))
            .unwrap(),
        held
    );
    // 3.0517578125 mm: the exact clipper's.
    let between = along(ratio(3125, 1024));
    assert!(
        trimmer
            .way_cut(&routes, &trip, home, away, true, Some(&between))
            .unwrap()
            .is_none(),
        "a cut between millimetres is the exact clipper's"
    );
    let exact = builder
        .exact_way_cut(&routes, &trip, home, away, true, Some(&between))
        .unwrap();
    assert_eq!(
        builder
            .way_cut_of(&routes, &trip, home, away, true, Some(&between))
            .unwrap(),
        exact,
        "the exact clipper's way and cut"
    );
    let (way, cut) = exact;
    assert_eq!(cut, between, "with that cut");
    assert_eq!(way.legs.len(), 1, "its leg");
    let origin = centre(&scenario, [5, 5]);
    // The arrival: the first of the cut's points in whole map units (a map unit along the step in each axis, 3.05 mm of 1,414,213 mm).
    assert_eq!(
        way.arrival,
        [
            i64::try_from(origin.0.to_integer()).unwrap(),
            i64::try_from(origin.1.to_integer()).unwrap()
        ],
        "its arrival point, rounded from where the cut falls"
    );
    assert!(
        way.legs[0].terms.iter().all(|term| term.work > ratio(0, 1)),
        "its works"
    );
}

/// CK-494 rule 4, a length that is not whole micrometres: on a step with no contact between samples (the destination at the step's end),
/// the itinerary of a whole-micrometre length is trimmed in whole numbers (the control), and the same itinerary with a leg half a
/// micrometre longer is not held by them: the dispatch gives the exact clipper's way and cut.
#[test]
fn an_itinerary_of_a_length_that_is_not_whole_micrometres_is_left_to_the_exact_clipper() {
    let (scenario, rules, states, home, away, stretch_id) = step_world([6, 6], 1_000_000);
    let tables = StretchTables::default();
    let base = &rules.profiles["cart"];
    let planner = TravelPlanner::new(&scenario, base, &rules).unwrap();
    let routes = planner.routes_from(&scenario, &states, home).unwrap();
    let builder = JourneyBuilder::with_planner(
        &scenario,
        &rules,
        base,
        &planner,
        &states,
        100,
        Some(&tables),
    );
    let trimmer = whole_clip::WholeTrimmer {
        scenario: &scenario,
        ways: planner.ways(),
        rules: &rules,
        base,
        states: &states,
        radius_m: 100,
        tables: &tables,
    };
    // The control: whole micrometres, and the whole numbers hold it; the dispatch gives their way.
    let control = step_trip(&scenario, &planner, stretch_id, ratio(0, 1));
    let held = trimmer
        .way_cut(&routes, &control, home, away, true, None)
        .unwrap()
        .expect("the whole numbers hold a leg of whole micrometres");
    assert_eq!(
        builder
            .way_cut_of(&routes, &control, home, away, true, None)
            .unwrap(),
        held,
        "the whole-number trimmer's way"
    );
    // Half a micrometre longer: the whole numbers decline and the dispatch is the exact clipper's.
    let longer = step_trip(&scenario, &planner, stretch_id, ratio(1, 2000));
    assert!(
        trimmer
            .way_cut(&routes, &longer, home, away, true, None)
            .unwrap()
            .is_none(),
        "a length that is not whole micrometres is the exact clipper's"
    );
    let exact = builder
        .exact_way_cut(&routes, &longer, home, away, true, None)
        .unwrap();
    assert_eq!(
        builder
            .way_cut_of(&routes, &longer, home, away, true, None)
            .unwrap(),
        exact,
        "the exact clipper's way and cut"
    );
}

/// Where the ways the two clippers make at a boundary are recorded: the economy's tests of the meals and of the tide read them, and cannot
/// make a way themselves. A `way` line says which way it is (the name, the clipper, the scenario, the pace of a party on foot it is
/// searched and walked at, the whole number of hours it lies either side of, the nodes it runs between and the cut), and a `leg` line
/// follows for each of its legs.
const BOUNDARY_WAYS: &str = "../../crates/economy/src/clipped_boundary_ways.txt";

/// The cut of a way: from the leg and the millimetre along it where it starts to those where it ends.
type Cuts = (usize, i64, usize, i64);

/// A route of the network: its ends, its itinerary and the searches it was found by.
type Route = (u64, u64, Vec<TripLeg>, std::rc::Rc<Routes>);

/// What the hours of a way count: all its legs, or all but the last (the approach to a tidal crossing, which is the last leg).
#[derive(Clone, Copy)]
enum Count {
    All,
    ButLast,
}

fn hours_counted(way: &Journey, pace: u32, count: Count) -> BigRational {
    let legs = match count {
        Count::All => &way.legs[..],
        Count::ButLast => &way.legs[..way.legs.len().saturating_sub(1)],
    };
    legs.iter()
        .fold(ratio(0, 1), |sum, leg| sum + leg.hours(pace))
}

/// A speed as a word.
fn speed_word(speed: &Speed) -> String {
    match speed {
        Speed::Plain(plain) => format!("plain:{plain}"),
        Speed::Road {
            path,
            road,
            condition,
        } => format!("road:{path},{road},{condition}"),
    }
}

/// A leg as a line of the record: everything the economy reads of it, and its key.
fn leg_line(leg: &Leg) -> String {
    let terms: Vec<String> = leg
        .terms
        .iter()
        .map(|term| {
            format!(
                "{}/{}@{}",
                term.work.numer(),
                term.work.denom(),
                speed_word(&term.speed)
            )
        })
        .collect();
    format!(
        "leg mode {:?} fixed {}/{} delays {:?} key {},{},{},{} tide {} terms {}",
        leg.mode,
        leg.fixed.numer(),
        leg.fixed.denom(),
        leg.delays,
        leg.key[0],
        leg.key[1],
        leg.key[2],
        leg.key[3],
        leg.tide
            .map_or("-".to_owned(), |gate| format!("{},{}", gate[0], gate[1])),
        if terms.is_empty() {
            "-".to_owned()
        } else {
            terms.join(";")
        }
    )
}

/// The way `from` to `to` of a scenario's route, cut as `cuts` says, by the whole-number trimmer and by the exact clipper.
fn made_cut(builder: &JourneyBuilder<'_>, route: &Route, cuts: Cuts) -> (Journey, Journey) {
    let (from, to, _, routes) = route;
    let cut = Cut {
        start: Along {
            leg: cuts.0,
            along: whole(cuts.1),
        },
        end: Along {
            leg: cuts.2,
            along: whole(cuts.3),
        },
    };
    (
        builder
            .way_cut(routes, *from, *to, false, false, Some(&cut))
            .unwrap()
            .0,
        builder
            .way_cut_exact(routes, *from, *to, false, false, Some(&cut))
            .unwrap()
            .0,
    )
}

/// Whether the hours of the exact way and of the whole-number way are either side of `target`: the exact way over it and the whole-number
/// way not (`above`), or the exact way under it and the whole-number way not.
fn straddles(
    above: bool,
    target: &BigRational,
    exact_hours: &BigRational,
    whole_hours: &BigRational,
) -> bool {
    if above {
        exact_hours > target && whole_hours <= target
    } else {
        exact_hours < target && whole_hours >= target
    }
}

/// A land leg of a route, with the exact ways of the route cut from its start to the first and to the second millimetre of the leg: the
/// hours of a way cut from the start of the route to the millimetre `m` of the leg are linear in `m`, `at_one + per x (m - 1)`.
struct Linear {
    leg: usize,
    length: i64,
    one: Journey,
    two: Journey,
}

fn linear_legs(builder: &JourneyBuilder<'_>, route: &Route) -> Vec<Linear> {
    let mut found = Vec::new();
    for (leg, item) in route.2.iter().enumerate() {
        let length = i64::try_from(item.length_mm.to_integer()).unwrap();
        if !matches!(item.kind, TripKind::Land { .. }) || length < 100_000 {
            continue;
        }
        found.push(Linear {
            leg,
            length,
            one: made_cut(builder, route, (0, 0, leg, 1)).1,
            two: made_cut(builder, route, (0, 0, leg, 2)).1,
        });
    }
    found
}

/// The hours at the first millimetre of a leg and what each millimetre after it adds, at `pace`.
fn linear_hours(leg: &Linear, pace: u32, count: Count) -> (BigRational, BigRational) {
    let at_one = hours_counted(&leg.one, pace, count);
    let per = hours_counted(&leg.two, pace, count) - &at_one;
    (at_one, per)
}

/// How far the hours the arithmetic predicts may be from the number for the cut to be tried through the clippers.
fn near() -> BigRational {
    ratio(4, 100_000_000)
}

/// The cuts of a way of `route` that start and end anywhere, at which the exact way and the whole-number way, of the same cut and the same
/// legs and the same arrival, take hours either side of one of the `targets` at `pace`: found by arithmetic on the hours of the first
/// millimetres of each leg (the hours of a way are linear in each of its cuts within a leg) and tried through both clippers where the
/// arithmetic is within [`near`] of the number and not on it (a way of hours exactly on the number is no boundary).
fn search_cuts(
    builder: &JourneyBuilder<'_>,
    route: &Route,
    legs: &[Linear],
    pace: u32,
    targets: &[i64],
    above: bool,
) -> Option<(i64, Cuts)> {
    let tabled: Vec<(&Linear, BigRational, BigRational)> = legs
        .iter()
        .map(|leg| {
            let (at_one, per) = linear_hours(leg, pace, Count::All);
            (leg, at_one, per)
        })
        .filter(|(_, _, per)| *per > ratio(0, 1))
        .collect();
    for number in targets {
        let target = ratio(*number, 1);
        for (start, start_one, start_per) in &tabled {
            for k in 1..=start.length.min(400) {
                let from_start = start_one + start_per * ratio(k - 1, 1);
                for (end, end_one, end_per) in
                    tabled.iter().filter(|(end, ..)| end.leg >= start.leg)
                {
                    let Ok(m) = i64::try_from(
                        ((&target + &from_start - end_one) / end_per)
                            .round()
                            .to_integer()
                            + 1,
                    ) else {
                        continue;
                    };
                    if !(1..end.length).contains(&m) || (end.leg == start.leg && m <= k) {
                        continue;
                    }
                    let predicted = end_one + end_per * ratio(m - 1, 1) - &from_start;
                    let gap = if predicted > target {
                        &predicted - &target
                    } else {
                        &target - &predicted
                    };
                    if gap > near() || gap == ratio(0, 1) {
                        continue;
                    }
                    let cuts = (start.leg, k, end.leg, m);
                    let (whole_way, exact_way) = made_cut(builder, route, cuts);
                    if whole_way.arrival == exact_way.arrival
                        && whole_way.legs.len() == exact_way.legs.len()
                        && straddles(
                            above,
                            &target,
                            &hours_counted(&exact_way, pace, Count::All),
                            &hours_counted(&whole_way, pace, Count::All),
                        )
                    {
                        return Some((*number, cuts));
                    }
                }
            }
        }
    }
    None
}

/// The routes of the shipped network from the homes to the places near them, with both directions of each pair that has them.
fn shipped_pairs<T>(body: impl FnOnce(&JourneyBuilder<'_>, &[(Route, Route)]) -> T) -> T {
    let (scenario, rules, states) = load("assets/scenarios/ireland-768");
    let tables = StretchTables::default();
    let base = &rules.profiles["cart"];
    let planner = TravelPlanner::new(&scenario, base, &rules).unwrap();
    let builder = JourneyBuilder::with_planner(
        &scenario,
        &rules,
        base,
        &planner,
        &states,
        2000,
        Some(&tables),
    );
    let around = crate::game::setup::nearby_places(&scenario, 40_000);
    let mut pairs = Vec::new();
    for home in HOMES {
        let from = node(&scenario, home);
        let out_routes = std::rc::Rc::new(planner.routes_from(&scenario, &states, from).unwrap());
        for place in &around[home] {
            let Some(to) = scenario
                .network
                .as_ref()
                .unwrap()
                .place_node(&place.id)
                .map(|found| found.id)
            else {
                continue;
            };
            let back_routes =
                std::rc::Rc::new(planner.routes_from(&scenario, &states, to).unwrap());
            if let (Some(out), Some(back)) = (
                out_routes.itinerary(&scenario, planner.ways(), to, &rules),
                back_routes.itinerary(&scenario, planner.ways(), from, &rules),
            ) {
                pairs.push((
                    (from, to, out, std::rc::Rc::clone(&out_routes)),
                    (to, from, back, back_routes),
                ));
            }
        }
    }
    assert!(pairs.len() >= 20, "{} pairs", pairs.len());
    body(&builder, &pairs)
}

/// The tide's world: the map crate's fixture network on hills (the heights of its cells varied by `variant`) with its roads unrepaired,
/// and the route from the place `home` to the tidal place `tide`, which ends in the tidal crossing.
fn tide_route<T>(
    home: &str,
    variant: u64,
    body: impl FnOnce(&JourneyBuilder<'_>, &Route) -> T,
) -> T {
    let (mut scenario, rules, mut states) = load("crates/map/tests/network/scenarios/fixture");
    // The fixture's land is flat and its roads are as good as they come, so that every work is a whole number of millionths and the
    // clippers cannot differ. Hills (the heights of the cells vary by `variant`) and roads of no repair put a climb into the length each
    // work is made of, and the two clippers differ by the rounding of that work.
    for state in states.values_mut() {
        state.level = 0;
    }
    for (index, height) in scenario.map.data.elevations.iter_mut().enumerate() {
        let variant = usize::try_from(variant).unwrap();
        *height = 11_000 + u16::try_from((index * 7 + variant * 3) % 41).unwrap();
    }
    let tables = StretchTables::default();
    let base = &rules.profiles["cart"];
    let planner = TravelPlanner::new(&scenario, base, &rules).unwrap();
    let builder = JourneyBuilder::with_planner(
        &scenario,
        &rules,
        base,
        &planner,
        &states,
        100,
        Some(&tables),
    );
    let (from, to) = (node(&scenario, home), node(&scenario, "tide"));
    let routes = std::rc::Rc::new(planner.routes_from(&scenario, &states, from).unwrap());
    let trip = routes
        .itinerary(&scenario, planner.ways(), to, &rules)
        .expect("a route to the tidal place");
    assert!(
        matches!(trip.last().unwrap().kind, TripKind::Tidal { .. }),
        "the route ends in the tidal crossing"
    );
    body(&builder, &(from, to, trip, routes))
}

/// The places of the fixture network from which the way to the tidal place is searched.
const TIDE_HOMES: [&str; 5] = ["a", "b", "c", "d", "e"];

/// The cuts of the way to the tidal place that start anywhere in its first legs and end at the end of the crossing, at which the approach
/// (the legs before the crossing) takes hours either side of a whole number at `pace`: the exact way under it and the whole-number way
/// on or over.
fn search_tide(
    builder: &JourneyBuilder<'_>,
    route: &Route,
    legs: &[Linear],
    to_end: &Journey,
    pace: u32,
) -> Option<(i64, Cuts)> {
    let last = route.2.len() - 1;
    let approach_to_end = hours_counted(to_end, pace, Count::ButLast);
    for number in 1..=30_i64 {
        let target = ratio(number, 1);
        for start in legs {
            let (at_one, per) = linear_hours(start, pace, Count::All);
            if per <= ratio(0, 1) {
                continue;
            }
            // The approach from the millimetre `k` of the leg is the approach from the route's start less the hours to that millimetre.
            let Ok(k) = i64::try_from(
                ((&approach_to_end - &target - &at_one) / &per)
                    .round()
                    .to_integer()
                    + 1,
            ) else {
                continue;
            };
            if !(1..start.length).contains(&k) {
                continue;
            }
            let predicted = &approach_to_end - (&at_one + &per * ratio(k - 1, 1));
            let gap = if predicted > target {
                &predicted - &target
            } else {
                &target - &predicted
            };
            if gap > near() || gap == ratio(0, 1) {
                continue;
            }
            let cuts = (start.leg, k, last, 0);
            let (whole_way, exact_way) = made_cut(builder, route, cuts);
            if whole_way.arrival == exact_way.arrival
                && whole_way.legs.len() == exact_way.legs.len()
                && straddles(
                    false,
                    &target,
                    &hours_counted(&exact_way, pace, Count::ButLast),
                    &hours_counted(&whole_way, pace, Count::ButLast),
                )
            {
                return Some((number, cuts));
            }
        }
    }
    None
}

/// The lines of the record of one way, made by both clippers of `route` at `cuts`.
fn way_lines(
    name: &str,
    scenario: &str,
    pace: u32,
    target: i64,
    route: &Route,
    cuts: Cuts,
    builder: &JourneyBuilder<'_>,
) -> Vec<String> {
    let (whole_way, exact_way) = made_cut(builder, route, cuts);
    let mut lines = Vec::new();
    for (clipper, way) in [("exact", exact_way), ("whole", whole_way)] {
        lines.push(format!(
            "way {name} {clipper} scenario {scenario} pace {pace} target {target} from {} to {} cut {}:{}-{}:{}",
            route.0, route.1, cuts.0, cuts.1, cuts.2, cuts.3
        ));
        lines.extend(way.legs.iter().map(leg_line));
    }
    lines
}

/// Searches for the ways of the record: a trip's way out and its way back, the two directions of one pair of places of the shipped
/// network, each cut so that the exact way takes more than a whole number of hours and the whole-number way not (the trip's noon meals),
/// walked by a party on foot at one pace; and the way to the tidal place, cut so that its approach to the crossing takes fewer hours than
/// a whole number in the exact way and not in the whole-number way, at a pace of its own.
fn find_boundary_ways() -> Vec<String> {
    let mut lines = shipped_pairs(|builder, pairs| {
        for (out, back) in pairs.iter().take(6) {
            let (out_legs, back_legs) = (linear_legs(builder, out), linear_legs(builder, back));
            for pace in 400..=2000_u32 {
                let Some((out_hours, out_cuts)) =
                    search_cuts(builder, out, &out_legs, pace, &[1], true)
                else {
                    continue;
                };
                let Some((back_hours, back_cuts)) =
                    search_cuts(builder, back, &back_legs, pace, &[24], true)
                else {
                    continue;
                };
                let mut lines = way_lines(
                    "meal_out", "shipped", pace, out_hours, out, out_cuts, builder,
                );
                lines.extend(way_lines(
                    "meal_back",
                    "shipped",
                    pace,
                    back_hours,
                    back,
                    back_cuts,
                    builder,
                ));
                return lines;
            }
        }
        panic!(
            "a pair of places whose two ways each have a cut either side of a whole number of hours at one pace"
        )
    });
    for variant in 1..=6_u64 {
        for home in TIDE_HOMES {
            let found = tide_route(home, variant, |builder, route| {
                let legs = linear_legs(builder, route);
                let last = route.2.len() - 1;
                let to_end = made_cut(builder, route, (0, 0, last, 0)).1;
                (1..=3000_u32).find_map(|pace| {
                    search_tide(builder, route, &legs, &to_end, pace).map(|(target, cuts)| {
                        way_lines(
                            "tide_approach",
                            &format!("fixture variant {variant}"),
                            pace,
                            target,
                            route,
                            cuts,
                            builder,
                        )
                    })
                })
            });
            if let Some(found) = found {
                lines.extend(found);
                return lines;
            }
        }
    }
    panic!(
        "a place and a pace at which the approach to the crossing has a cut either side of a whole number of hours"
    )
}

/// CK-494 rule 6, the two clippers at a boundary: the ways each makes of the same cut are the recorded ones, leg for leg (the legs'
/// modes, keys, terms, delays and tide gate, which the economy's meal and tide tests walk), with the same arrival, and each pair is either
/// side of the whole number of hours the economy's tests set its trip at. The trip's two ways are the two directions of one pair of
/// places. `CK494_RECORD_WAYS=1` searches for the ways and records them again.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The record read back, each way made again by its own clipper, and the pairs checked: the case is that sequence."
)]
fn the_two_clippers_make_journeys_that_end_either_side_of_a_tick_at_the_same_cut() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(BOUNDARY_WAYS);
    if std::env::var_os("CK494_RECORD_WAYS").is_some() {
        std::fs::write(&path, find_boundary_ways().join("\n") + "\n").unwrap();
    }
    let recorded = std::fs::read_to_string(&path).unwrap();
    // The record read back as ways: the `way` line (split into words) and the lines of its legs.
    let mut ways: Vec<(Vec<&str>, Vec<String>)> = Vec::new();
    for line in recorded.lines() {
        if line.starts_with("way ") {
            ways.push((line.split(' ').collect(), Vec::new()));
        } else {
            ways.last_mut().unwrap().1.push(line.to_owned());
        }
    }
    assert_eq!(
        ways.len(),
        6,
        "an exact and a whole-number way of each of three ways"
    );
    let word_after = |words: &[&str], key: &str| -> String {
        let at = words.iter().position(|word| *word == key).unwrap();
        words[at + 1].to_owned()
    };
    let cuts_of = |words: &[&str]| -> Cuts {
        let cut = word_after(words, "cut");
        let (start, end) = cut.split_once('-').unwrap();
        let (start_leg, start_mm) = start.split_once(':').unwrap();
        let (end_leg, end_mm) = end.split_once(':').unwrap();
        (
            start_leg.parse().unwrap(),
            start_mm.parse().unwrap(),
            end_leg.parse().unwrap(),
            end_mm.parse().unwrap(),
        )
    };
    // What each recorded way is made again as, by its own clipper, and its hours at its own pace.
    let mut replayed: Vec<(String, String, i64, BigRational)> = Vec::new();
    let mut check =
        |words: &[&str], legs: &[String], name: &str, made: (Journey, Journey), count: Count| {
            let clipper = words[2];
            let (whole_way, exact_way) = made;
            assert_eq!(
                whole_way.arrival, exact_way.arrival,
                "{name}: the same arrival"
            );
            assert_eq!(
                whole_way.legs.len(),
                exact_way.legs.len(),
                "{name}: the same legs"
            );
            let way = if clipper == "exact" {
                &exact_way
            } else {
                &whole_way
            };
            let lines: Vec<String> = way.legs.iter().map(leg_line).collect();
            assert_eq!(&lines, legs, "{name} by the {clipper} clipper: its legs");
            let pace: u32 = word_after(words, "pace").parse().unwrap();
            replayed.push((
                name.to_owned(),
                clipper.to_owned(),
                word_after(words, "target").parse().unwrap(),
                hours_counted(way, pace, count),
            ));
        };
    shipped_pairs(|builder, pairs| {
        let routes: Vec<&Route> = pairs.iter().flat_map(|(out, back)| [out, back]).collect();
        for (words, legs) in ways.iter().filter(|(words, _)| words[4] == "shipped") {
            let (from, to): (u64, u64) = (
                word_after(words, "from").parse().unwrap(),
                word_after(words, "to").parse().unwrap(),
            );
            let route = routes
                .iter()
                .find(|route| route.0 == from && route.1 == to)
                .unwrap_or_else(|| panic!("a route {from} to {to}"));
            check(
                words,
                legs,
                words[1],
                made_cut(builder, route, cuts_of(words)),
                Count::All,
            );
        }
    });
    for (words, legs) in ways.iter().filter(|(words, _)| words[4] == "fixture") {
        let from = word_after(words, "from");
        let home = TIDE_HOMES
            .iter()
            .find(|home| {
                let scenario = load("crates/map/tests/network/scenarios/fixture").0;
                node(&scenario, home).to_string() == from
            })
            .unwrap_or_else(|| panic!("a place with the node {from}"));
        let variant: u64 = word_after(words, "variant").parse().unwrap();
        tide_route(home, variant, |builder, route| {
            assert_eq!(word_after(words, "to"), route.1.to_string());
            let made = made_cut(builder, route, cuts_of(words));
            let crossing = if words[2] == "exact" {
                &made.1
            } else {
                &made.0
            };
            assert!(
                crossing.legs.last().unwrap().tide.is_some(),
                "the way ends in a crossing gated by the tide"
            );
            check(words, legs, words[1], made, Count::ButLast);
        });
    }
    for pair in replayed.chunks(2) {
        let [
            (name, exact, target, exact_hours),
            (_, whole_clipper, _, whole_hours),
        ] = pair
        else {
            panic!("pairs")
        };
        assert_eq!((exact.as_str(), whole_clipper.as_str()), ("exact", "whole"));
        assert!(
            straddles(
                name != "tide_approach",
                &ratio(*target, 1),
                exact_hours,
                whole_hours
            ),
            "{name}: either side of {target} hours"
        );
    }
    // The two ways of a trip are the two directions of one pair of places, at one pace.
    let endpoints = |wanted: &str| {
        let (words, _) = ways.iter().find(|(words, _)| words[1] == wanted).unwrap();
        (
            word_after(words, "from"),
            word_after(words, "to"),
            word_after(words, "pace"),
        )
    };
    let (out_from, out_to, out_pace) = endpoints("meal_out");
    let (back_from, back_to, back_pace) = endpoints("meal_back");
    assert_eq!(
        (out_from, out_to, out_pace),
        (back_to, back_from, back_pace),
        "the way back is the way out's pair the other way, walked at the same pace"
    );
}
