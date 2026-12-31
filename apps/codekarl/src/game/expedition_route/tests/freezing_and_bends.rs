use super::*;

/// With a radius of nothing the whole itinerary is kept, so each leg can be set beside the hours CK-402 gives it.
#[test]
fn at_pace_1000_every_leg_takes_exactly_the_hours_the_travel_network_gives_it() {
    let (scenario, rules, states) = world();
    for (profile, from, to) in [
        ("cart", "tara", "clonmacnoise"),
        ("currach", "tara", "killeany"),
        ("barge", "clonmacnoise", "clonfert"),
        ("currach", "killeany", "tara"),
    ] {
        let base = &rules.profiles[profile];
        let builder = JourneyBuilder::new(&scenario, &rules, base, base, &states, 0).unwrap();
        let (a, b) = (node(&scenario, from), node(&scenario, to));
        let journey = builder.way(a, b).unwrap();
        let routes = builder.planner.routes_from(&scenario, &states, a).unwrap();
        let trip = routes
            .itinerary(&scenario, builder.planner.ways(), b, &rules)
            .unwrap();
        assert_eq!(journey.legs.len(), trip.len(), "{profile} {from} {to}");
        for (leg, expected) in journey.legs.iter().zip(&trip) {
            assert_eq!(leg.hours(1000), expected.hours, "{profile} {from} {to}");
            let water = matches!(
                expected.kind,
                TripKind::Water { .. } | TripKind::Strait { .. }
            );
            // A delay-only transfer takes the mode of the leg beside it; every other leg is as its kind says.
            if !leg.terms.is_empty() || !matches!(expected.kind, TripKind::Transfer { .. }) {
                assert_eq!(leg.mode == Mode::Water, water);
            }
        }
        assert_eq!(hours_of(&journey, 1000), routes.to(b).unwrap().hours);
    }
}

/// Where an expedition is on a leg follows its movement: the stretches of a water leg are kept in the order they are travelled, so
/// the end of the first is reached when its own hours are done (not when that share of the leg's hours is), and the delay of a
/// landing or a boarding is waited out at the shore where the network puts it, at the start or the end of the leg.
#[test]
fn a_legs_position_follows_its_stretches_in_order_and_its_shore_delays_wait_at_the_shore() {
    let (scenario, rules, states) = world();
    let (mut mixed, mut shore) = (0, 0);
    for (profile, from, to) in [
        ("currach", "tara", "killeany"),
        ("barge", "clonmacnoise", "clonfert"),
        ("currach", "killeany", "tara"),
        ("cart", "tara", "clonmacnoise"),
    ] {
        let base = &rules.profiles[profile];
        let builder = JourneyBuilder::new(&scenario, &rules, base, base, &states, 0).unwrap();
        let (a, b) = (node(&scenario, from), node(&scenario, to));
        let journey = builder.way(a, b).unwrap();
        for leg in &journey.legs {
            assert!(
                leg.terms
                    .windows(2)
                    .all(|pair| pair[0].speed != pair[1].speed),
                "a run at one speed is one stretch"
            );
            let Some(last) = leg.path.len().checked_sub(1) else {
                continue;
            };
            let end = |at: usize| (whole(leg.path[at][0]), whole(leg.path[at][1]));
            let total = leg.hours(1000);
            if leg.terms.len() >= 2 && leg.delays == Delays::Along && last > 0 {
                // The first stretch is done when its own hours are: the leg's position is then its share of the work.
                let first = &leg.terms[0];
                let work: ExactRatio = leg
                    .terms
                    .iter()
                    .fold(whole(0), |sum, term| sum + &term.work);
                // The hours of the first stretch alone, from the leg with only that stretch and its share of the delays.
                let first_only = Leg {
                    terms: vec![first.clone()],
                    fixed: &leg.fixed * &first.work / &work,
                    ..leg.clone()
                };
                let spent = first_only.hours(1000);
                let fraction = spent / &total;
                // Its distance along the leg is the first stretch's share; the path point before it, by the distances kept.
                let target = &first.work / &work * BigInt::from(*leg.along.last().unwrap());
                let index = (0..last)
                    .rev()
                    .find(|at| whole(i64::try_from(leg.along[*at]).unwrap()) <= target)
                    .unwrap();
                let (from_at, to_at) = (
                    whole(i64::try_from(leg.along[index]).unwrap()),
                    whole(i64::try_from(leg.along[index + 1]).unwrap()),
                );
                let rest = if to_at == from_at {
                    whole(0)
                } else {
                    (&target - &from_at) / (&to_at - &from_at)
                };
                let mix = |axis: usize| {
                    whole(leg.path[index][axis])
                        + (whole(leg.path[index + 1][axis]) - whole(leg.path[index][axis])) * &rest
                };
                assert_eq!(
                    leg.position(&fraction),
                    Some((mix(0), mix(1))),
                    "{profile} {from} {to}"
                );
                mixed += 1;
            }
            if leg.delays != Delays::Along && leg.fixed > whole(0) && last > 0 {
                let waited = &leg.fixed / &total;
                if leg.delays == Delays::AtStart {
                    assert_eq!(leg.position(&(&waited / ratio(2, 1))), Some(end(0)));
                    assert_eq!(leg.position(&waited), Some(end(0)));
                } else {
                    assert_eq!(leg.position(&(whole(1) - &waited)), Some(end(last)));
                }
                shore += 1;
            }
        }
    }
    assert!(mixed > 0, "a shipped route has a leg of mixed speeds");
    assert!(shore > 0, "a shipped route has a delay at a shore");
}

/// The frozen route passes through the network's bends: at every bend of a shipped route its position is the real one, to map rounding.
#[test]
fn the_frozen_route_passes_through_the_networks_bends_to_map_rounding() {
    let (scenario, rules, states) = world();
    let base = &rules.profiles["cart"];
    let builder = JourneyBuilder::new(&scenario, &rules, base, base, &states, 0).unwrap();
    let (from, to) = (node(&scenario, "tara"), node(&scenario, "clonmacnoise"));
    let routes = builder
        .planner
        .routes_from(&scenario, &states, from)
        .unwrap();
    let ways = builder.planner.ways();
    let trip = routes.itinerary(&scenario, ways, to, &rules).unwrap();
    let clipper = Clipper {
        scenario: &scenario,
        ways,
        routes: &routes,
        trip: &trip,
        units_per_mm: builder.units_per_mm().unwrap(),
        tables: None,
        water: std::cell::RefCell::default(),
    };
    let mut bends = 0;
    let mut worst = (whole(0), 0);
    for (index, leg) in trip.iter().enumerate() {
        if !matches!(leg.kind, TripKind::Land { .. }) || leg.length_mm <= whole(0) {
            continue;
        }
        let mut frozen = builder
            .model(leg, &routes, &whole(0), &leg.length_mm)
            .unwrap();
        assert_eq!(frozen.terms.len(), 1);
        (frozen.path, frozen.along) = clipper.path(index, &whole(0), &leg.length_mm).unwrap();
        for at in routes.breakpoints(&scenario, ways, leg) {
            if at >= leg.length_mm {
                continue;
            }
            let expected = clipper
                .point(&Along {
                    leg: index,
                    along: at.clone(),
                })
                .unwrap();
            let actual = frozen.position(&(at / &leg.length_mm)).unwrap();
            let error = distance_squared(&expected, &actual);
            if error > worst.0 {
                worst = (error, index);
            }
            bends += 1;
        }
    }
    assert!(bends > 0);
    assert!(
        worst.0 <= whole(2),
        "{bends} bends checked; largest squared error {} map units on leg {}",
        worst.0.ceil().to_integer(),
        worst.1
    );
}

/// The frozen path of every kind of leg on the shipped routes (land, water, strait, transfer) passes through each bend of the network to
/// map rounding, and does so after the leg is saved and loaded.
#[test]
fn every_leg_of_the_shipped_routes_freezes_its_bends_and_keeps_them_through_a_save() {
    let (scenario, rules, states) = world();
    let (mut legs_checked, mut bends) = (0, 0);
    for (profile, from, to) in [
        ("cart", "tara", "clonmacnoise"),
        ("currach", "tara", "killeany"),
        ("barge", "clonmacnoise", "clonfert"),
        ("currach", "killeany", "tara"),
    ] {
        let base = &rules.profiles[profile];
        let builder = JourneyBuilder::new(&scenario, &rules, base, base, &states, 0).unwrap();
        let (a, b) = (node(&scenario, from), node(&scenario, to));
        let routes = builder.planner.routes_from(&scenario, &states, a).unwrap();
        let ways = builder.planner.ways();
        let trip = routes.itinerary(&scenario, ways, b, &rules).unwrap();
        let clipper = Clipper {
            scenario: &scenario,
            ways,
            routes: &routes,
            trip: &trip,
            units_per_mm: builder.units_per_mm().unwrap(),
            tables: None,
            water: std::cell::RefCell::default(),
        };
        for (index, leg) in trip.iter().enumerate() {
            if leg.length_mm <= whole(0) {
                continue;
            }
            let (path, along) = clipper.path(index, &whole(0), &leg.length_mm).unwrap();
            // One stretch over the whole leg, so progress is the share of the distance and only the path's shape is tested.
            let frozen = Leg {
                tide: None,
                mode: Mode::Land,
                terms: vec![Term {
                    work: whole(1),
                    speed: Speed::Plain(1),
                }],
                fixed: whole(0),
                delays: Delays::Along,
                key: [0; 4],
                along,
                path,
            };
            let mut bytes = Vec::new();
            frozen.encode(&mut bytes).unwrap();
            let loaded = Leg::decode(&mut Reader::new(&bytes)).unwrap();
            assert_eq!(loaded, frozen);
            for at in routes.breakpoints(&scenario, ways, leg) {
                if at >= leg.length_mm {
                    continue;
                }
                let expected = clipper
                    .point(&Along {
                        leg: index,
                        along: at.clone(),
                    })
                    .unwrap();
                for held in [&frozen, &loaded] {
                    let actual = held.position(&(&at / &leg.length_mm)).unwrap();
                    assert!(
                        distance_squared(&expected, &actual) <= whole(2),
                        "{profile} {from} {to} leg {index} at {at}"
                    );
                }
                bends += 1;
            }
            legs_checked += 1;
        }
    }
    assert!(
        legs_checked > 4 && bends > 20,
        "{legs_checked} legs, {bends} bends"
    );
}

/// The way's arrival point is where its last leg's frozen path ends, so a waiting expedition is placed at the clipped end of the way.
#[test]
fn the_arrival_point_is_where_the_last_legs_path_ends() {
    let (scenario, rules, states) = world();
    for (profile, from, to) in [
        ("cart", "tara", "clonmacnoise"),
        ("currach", "tara", "killeany"),
        ("barge", "clonmacnoise", "clonfert"),
    ] {
        let base = &rules.profiles[profile];
        let builder = JourneyBuilder::new(&scenario, &rules, base, base, &states, 2000).unwrap();
        let journey = builder
            .way(node(&scenario, from), node(&scenario, to))
            .unwrap();
        let last = journey.legs.last().unwrap().path.last().unwrap();
        assert_eq!(*last, journey.arrival, "{profile} {from} {to}");
    }
}

/// Rule 6: the pace scales each profile speed, so a leg at pace 800 takes what CK-402 gives for the profile with its speeds scaled.
#[test]
fn a_pace_scales_the_profile_speeds_and_the_fixed_delays_stay() {
    let (scenario, rules, states) = world();
    for (profile, from, to) in [
        ("cart", "tara", "clonmacnoise"),
        ("currach", "tara", "killeany"),
    ] {
        let base = &rules.profiles[profile];
        let (a, b) = (node(&scenario, from), node(&scenario, to));
        for pace in [800_u32, 560, 1300] {
            let scaled = scaled_profile(base, pace);
            let builder =
                JourneyBuilder::new(&scenario, &rules, base, &scaled, &states, 0).unwrap();
            let journey = builder.way(a, b).unwrap();
            let routes = builder.planner.routes_from(&scenario, &states, a).unwrap();
            // The same route, timed by the scaled profile's own search.
            assert_eq!(
                hours_of(&journey, pace),
                routes.to(b).unwrap().hours,
                "{profile} {from} {to} at {pace}"
            );
        }
    }
}

#[test]
fn the_way_is_clipped_to_two_kilometres_from_each_centre() {
    let (scenario, rules, states) = world();
    let base = &rules.profiles["cart"];
    let n = scenario.network.as_ref().unwrap();
    let clipped = JourneyBuilder::new(&scenario, &rules, base, base, &states, 2000).unwrap();
    let whole_way = JourneyBuilder::new(&scenario, &rules, base, base, &states, 0).unwrap();
    let (a, b) = (node(&scenario, "tara"), node(&scenario, "clonmacnoise"));
    let out = clipped.way(a, b).unwrap();
    let full = whole_way.way(a, b).unwrap();
    assert!(
        hours_of(&out, 1000) < hours_of(&full, 1000),
        "the clip takes time off both ends"
    );
    // The first point is where the way leaves 2 km of Tara's centre and the last where it reaches 2 km of the destination's.
    let side = |name: &str| {
        let cell = n.place_node(name).unwrap().cell;
        n.cell_side_mm[usize::try_from(cell[1]).unwrap()]
    };
    let radius = |name: &str| ratio(2_000_000 * CELL_UNITS, i64::try_from(side(name)).unwrap());
    let tara = centre(&scenario, n.place_node("tara").unwrap().cell);
    let there = centre(&scenario, n.place_node("clonmacnoise").unwrap().cell);
    let first = out.position(0, &whole(0)).unwrap();
    let (r, one) = (radius("tara"), whole(1));
    // The frozen path rounds its points to whole map units (a fifteen-thousandth of a cell).
    assert!(
        distance_squared(&first, &tara) >= (&r - &one) * (&r - &one),
        "not inside the radius"
    );
    assert!(
        distance_squared(&first, &tara) <= (&r + &one) * (&r + &one),
        "and at it, to a unit"
    );
    let last = out.legs.len() - 1;
    let end = out.position(last, &whole(1)).unwrap();
    let r = radius("clonmacnoise");
    assert!(
        distance_squared(&end, &there) <= (&r + &one) * (&r + &one),
        "within the radius of the destination, to a rounded unit"
    );
    assert!(
        distance_squared(&end, &there) + &r > (&r - &one) * (&r - &one) - &one,
        "and at its edge"
    );
    // The way back is clipped the same way from the destination.
    let back = clipped.way(b, a).unwrap();
    assert!(!back.legs.is_empty());
    let start = back.position(0, &whole(0)).unwrap();
    let r = radius("clonmacnoise");
    assert!(distance_squared(&start, &there) >= (&r - &one) * (&r - &one));
}
