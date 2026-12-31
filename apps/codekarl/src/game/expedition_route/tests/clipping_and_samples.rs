use super::*;

/// A straight path that passes just inside the radius between two samples, with both samples outside it, is found at its nearest
/// point; the samples alone would miss it.
#[test]
fn a_shallow_crossing_between_two_samples_is_found_at_the_nearest_point_of_the_path() {
    let centre_point: Point = (whole(0), whole(0));
    let limit = whole(1000) * whole(1000);
    // The path runs along y = 999.9, 4,000 units to each side of the centre: both ends are far outside the disc of radius 1,000.
    let from = (whole(0), (whole(-4000), ratio(9999, 10)));
    let to = (whole(8000), (whole(4000), ratio(9999, 10)));
    assert!(distance_squared(&from.1, &centre_point) > limit);
    assert!(distance_squared(&to.1, &centre_point) > limit);
    let found = chord_entry(&from, &to, &centre_point, &limit).expect("the path dips inside");
    assert_eq!(found, whole(4000), "at the nearest point, half way along");
    // A path that stays outside is not found; one that only touches the circle is, being within it.
    let far = (whole(0), (whole(-4000), whole(1001)));
    let far_to = (whole(8000), (whole(4000), whole(1001)));
    assert_eq!(chord_entry(&far, &far_to, &centre_point, &limit), None);
    let touching = (whole(0), (whole(-4000), whole(1000)));
    let touching_to = (whole(8000), (whole(4000), whole(1000)));
    assert_eq!(
        chord_entry(&touching, &touching_to, &centre_point, &limit),
        Some(whole(4000))
    );
    // Two coincident points have no line between them.
    assert_eq!(chord_entry(&from, &from, &centre_point, &limit), None);
}

/// Clipping keeps located stretches and delays where they lie: the kept parts of a leg add up to the whole leg, and a landing's delay
/// is counted once, with the part of the journey that holds the shore.
#[test]
fn a_clipped_water_leg_and_transfer_keep_what_lies_in_the_part_kept() {
    let (scenario, rules, states) = world();
    let base = &rules.profiles["currach"];
    let builder = JourneyBuilder::new(&scenario, &rules, base, base, &states, 0).unwrap();
    let (a, b) = (node(&scenario, "tara"), node(&scenario, "killeany"));
    let routes = builder.planner.routes_from(&scenario, &states, a).unwrap();
    let trip = routes
        .itinerary(&scenario, builder.planner.ways(), b, &rules)
        .unwrap();
    for leg in &trip {
        let length = &leg.length_mm;
        if *length == whole(0) {
            continue;
        }
        let full = builder
            .model(leg, &routes, &whole(0), length)
            .unwrap()
            .hours(1000);
        assert_eq!(full, leg.hours, "the whole leg is CK-402's");
        // Split at several points: the two parts' times add up to the whole except that a delay is counted in the part that holds
        // its place (here the shore) and not in the other.
        for split in [ratio(1, 3), ratio(1, 2), ratio(5, 6)] {
            let at = length * &split;
            let first = builder.model(leg, &routes, &whole(0), &at).unwrap();
            let second = builder.model(leg, &routes, &at, length).unwrap();
            let parts = first.hours(1000) + second.hours(1000);
            match &leg.kind {
                TripKind::Water { .. } | TripKind::Strait { .. } => {
                    assert_eq!(parts, full, "water work is located by step and adds up");
                }
                TripKind::Transfer { .. } => {
                    // The approach walk adds up; the one delay is in exactly one part.
                    assert_eq!(parts, full, "the shore's delay is counted once");
                }
                TripKind::Land { .. } | TripKind::Tidal { .. } => {
                    assert_eq!(parts, full, "the proportional approximation also adds up");
                }
            }
        }
    }
    // Keeping only the end of a water leg charges only what lies there, not the whole leg's time.
    let water = trip
        .iter()
        .find(|leg| matches!(leg.kind, TripKind::Water { .. }) && leg.length_mm > whole(10_000_000))
        .expect("a long water leg");
    let tail = builder
        .model(
            water,
            &routes,
            &(&water.length_mm - whole(1_000_000)),
            &water.length_mm,
        )
        .unwrap();
    assert!(tail.hours(1000) < water.hours.clone() / BigInt::from(2));
}

/// The frozen path of a leg places the expedition where the live network does, to the rounding of the path's points, and survives a
/// save and a load of the economy's own state.
#[test]
fn the_frozen_path_places_the_expedition_where_the_live_network_does() {
    let (scenario, rules, states) = world();
    let base = &rules.profiles["cart"];
    let builder = JourneyBuilder::new(&scenario, &rules, base, base, &states, 2000).unwrap();
    let (a, b) = (node(&scenario, "tara"), node(&scenario, "clonmacnoise"));
    let journey = builder.way(a, b).unwrap();
    let first = &journey.legs[0];
    assert!(first.path.len() >= 2);
    // The ends of the path are the leg's own, and a quarter of the way is a quarter of the way along it.
    let start = first.position(&whole(0)).unwrap();
    assert_eq!(start.0, whole(first.path[0][0]));
    let end = first.position(&whole(1)).unwrap();
    assert_eq!(end.1, whole(first.path[first.path.len() - 1][1]));
    let mid = first.position(&ratio(1, 2)).unwrap();
    let on_the_way = journey.position(0, &ratio(1, 2)).unwrap();
    assert_eq!(mid, on_the_way);
    // The path survives the economy's canonical save of an expedition plan.
    let mut bytes = Vec::new();
    first.encode(&mut bytes).unwrap();
    let loaded = Leg::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(&loaded, first);
    assert_eq!(loaded.position(&ratio(1, 3)), first.position(&ratio(1, 3)));
}

/// A journey that needs no land travel needs no land carriers: a delay-only transfer takes the mode of the leg beside it.
#[test]
fn a_delay_only_transfer_takes_the_mode_of_the_leg_beside_it() {
    let transfer = |terms: Vec<Term>, mode| Leg {
        tide: None,
        mode,
        terms,
        fixed: ratio(2, 1),
        delays: Delays::AtStart,
        key: [2, 0, 1, 0],
        along: Vec::new(),
        path: Vec::new(),
    };
    let water = Leg {
        tide: None,
        mode: Mode::Water,
        terms: Vec::new(),
        fixed: whole(0),
        delays: Delays::Along,
        key: [4, 0, 0, 0],
        along: Vec::new(),
        path: Vec::new(),
    };
    let approach = vec![Term {
        work: whole(10),
        speed: Speed::Plain(1000),
    }];
    let mut legs = vec![
        transfer(Vec::new(), Mode::Land),
        water.clone(),
        transfer(Vec::new(), Mode::Land),
        transfer(approach, Mode::Land),
    ];
    adopt_neighbouring_modes(&mut legs);
    assert_eq!(legs[0].mode, Mode::Water, "first in the way: the leg after");
    assert_eq!(
        legs[2].mode,
        Mode::Water,
        "after the water: the leg before it"
    );
    assert_eq!(legs[3].mode, Mode::Land, "a ground approach stays on land");
    let mut last = vec![water, transfer(Vec::new(), Mode::Land)];
    adopt_neighbouring_modes(&mut last);
    assert_eq!(
        last[1].mode,
        Mode::Water,
        "at the end of the way, the leg before"
    );
}

/// A river reach bends where its survey does, and the breakpoints of a water leg include those bends, in the order and from the end the
/// reach is travelled, so the exact entry search tests each straight piece of the river.
#[test]
fn a_water_leg_breaks_at_the_bends_of_its_surveyed_reaches_in_travel_order() {
    let (scenario, rules, states) = world();
    let base = &rules.profiles["currach"];
    let builder = JourneyBuilder::new(&scenario, &rules, base, base, &states, 0).unwrap();
    let n = scenario.network.as_ref().unwrap();
    let mut checked = 0;
    for (from, to) in [
        ("tara", "killeany"),
        ("clonmacnoise", "clonfert"),
        ("killeany", "tara"),
    ] {
        let (a, b) = (node(&scenario, from), node(&scenario, to));
        let routes = builder.planner.routes_from(&scenario, &states, a).unwrap();
        let trip = routes
            .itinerary(&scenario, builder.planner.ways(), b, &rules)
            .unwrap();
        for leg in &trip {
            let TripKind::Water { pieces, .. } = &leg.kind else {
                continue;
            };
            if leg.length_mm == whole(0) {
                continue;
            }
            let breaks = routes.breakpoints(&scenario, builder.planner.ways(), leg);
            assert!(breaks.windows(2).all(|pair| pair[0] <= pair[1]), "in order");
            assert_eq!(
                breaks.last(),
                Some(&leg.length_mm),
                "ending at the leg's end"
            );
            let mut cursor = whole(0);
            for index in pieces {
                let step = routes.water_step(*index).unwrap();
                let length = step.length(&scenario).unwrap();
                if let WaterStep::Reach { reach, downstream } = step {
                    for bend in n.water().bends_along(&n.reaches[*reach]) {
                        let bend = whole(i64::try_from(bend).unwrap());
                        let at = if *downstream {
                            &cursor + &bend
                        } else {
                            &cursor + &length - &bend
                        };
                        assert!(
                            breaks.contains(&at),
                            "a bend of reach {reach} is a breakpoint"
                        );
                        checked += 1;
                    }
                }
                cursor += length;
            }
        }
    }
    assert!(
        checked > 0,
        "the shipped routes cross a reach with an interior bend"
    );
}
#[test]
fn backward_land_breakpoints_follow_the_leg_in_its_travel_direction() {
    let (scenario, rules, states) = world();
    let base = &rules.profiles["cart"];
    let builder = JourneyBuilder::new(&scenario, &rules, base, base, &states, 0).unwrap();
    let from = node(&scenario, "tara");
    let to = node(&scenario, "clonmacnoise");
    let routes = builder
        .planner
        .routes_from(&scenario, &states, from)
        .unwrap();
    let trip = routes
        .itinerary(&scenario, builder.planner.ways(), to, &rules)
        .unwrap();
    for mut leg in trip {
        let TripKind::Land { way, .. } = leg.kind else {
            continue;
        };
        leg.kind = TripKind::Land {
            way,
            backward: false,
        };
        let forward = routes.breakpoints(&scenario, builder.planner.ways(), &leg);
        let mut reversed: Vec<_> = forward
            .iter()
            .rev()
            .skip(1)
            .map(|at| &leg.length_mm - at)
            .collect();
        reversed.push(leg.length_mm.clone());
        if forward == reversed {
            continue;
        }
        assert_eq!(forward.last(), Some(&leg.length_mm));
        leg.kind = TripKind::Land {
            way,
            backward: true,
        };
        assert_eq!(
            routes.breakpoints(&scenario, builder.planner.ways(), &leg),
            reversed,
            "shipped land way {way}"
        );
        return;
    }
    panic!("the shipped route contains no land leg with unequal step lengths");
}
/// CK-455 fix A: the samples read lazily are the whole list of samples, whatever the start, the end and the bends, and the sample
/// after any distance and the last one at or before it are the ones the list holds there.
#[test]
fn the_lazy_samples_are_the_whole_list_of_samples() {
    let whole_list = |from: &ExactRatio, length: &ExactRatio, bends: &[ExactRatio]| {
        let mut out = vec![from.clone()];
        let mut at = from + whole(SAMPLE_MM);
        while at < *length {
            out.push(at.clone());
            at += whole(SAMPLE_MM);
        }
        out.extend(bends.iter().filter(|b| *b > from && *b < length).cloned());
        if length > from {
            out.push(length.clone());
        }
        out.sort();
        out.dedup();
        out
    };
    let thousandths = |value: i64| ratio(value, 1000);
    let cases: Vec<(ExactRatio, ExactRatio, Vec<ExactRatio>)> = vec![
        (whole(0), whole(0), vec![]),
        (whole(0), whole(50_000), vec![]),
        (whole(0), whole(100_000), vec![whole(100_000)]),
        (
            whole(0),
            whole(350_000),
            vec![
                thousandths(99_999_999),
                whole(200_000),
                whole(200_000),
                thousandths(310_123_456),
            ],
        ),
        (whole(1_234), whole(1_234), vec![whole(1_234)]),
        (
            whole(1_234),
            whole(1_000_000),
            vec![
                thousandths(1_234_000),
                thousandths(1_334_000),
                thousandths(5_000_001),
                whole(2_000_000),
            ],
        ),
        (
            ratio(7, 3),
            thousandths(540_000_007),
            vec![ratio(7, 3) + whole(SAMPLE_MM), thousandths(300_000_000)],
        ),
        (whole(500_000), whole(100_000), vec![whole(300_000)]),
    ];
    for (from, length, bends) in cases {
        let list = whole_list(&from, &length, &bends);
        // The bends as exact rationals, and, when they are all whole micrometres, as the integers the tables keep.
        let mut forms = vec![Bends::Exact(bends.clone())];
        let micro: Option<Vec<i128>> = {
            let mut sorted = bends.clone();
            sorted.sort();
            sorted.iter().map(stretch_tables::to_um).collect()
        };
        if let Some(micro) = micro {
            forms.push(Bends::Micro(micro.into()));
        }
        for form in forms {
            let samples = Samples::new(form, from.clone(), length.clone());
            // Walking the samples one after another gives the list.
            let mut walked = vec![from.clone()];
            while let Some(next) = samples.after(walked.last().unwrap()) {
                walked.push(next);
            }
            assert_eq!(walked, list, "from {from} to {length}");
            // And a distance between the samples (or on one, or beyond the end) finds the list's neighbours.
            let mut probes: Vec<ExactRatio> = list.clone();
            probes.extend(list.windows(2).map(|pair| (&pair[0] + &pair[1]) / whole(2)));
            probes.push(&length + whole(7));
            for at in probes.into_iter().filter(|at| *at >= from) {
                assert_eq!(
                    samples.after(&at),
                    list.iter().find(|sample| **sample > at).cloned(),
                    "after {at}"
                );
                assert_eq!(
                    samples.at_or_before(&at),
                    list.iter()
                        .rev()
                        .find(|sample| **sample <= at)
                        .cloned()
                        .unwrap(),
                    "at or before {at}"
                );
            }
        }
    }
}
