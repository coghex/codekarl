use super::*;

#[test]
fn river_lines_deduplicate_crossings_and_view_selection_is_bounded() {
    let lines = [
        RiverLine {
            points: vec![fp_pixel(0, 2, 50), fp_pixel(4, 2, 50)],
        },
        RiverLine {
            points: vec![fp_pixel(2, 0, 50), fp_pixel(2, 4, 50)],
        },
    ];
    let coverage = RiverCoverage::prepare(&lines, 50).expect("valid step");
    assert_eq!(coverage.pixels().len(), 9);
    let visible = coverage.select(
        WorldPixel { x: 2, y: 1 },
        ViewSize {
            width: 2,
            height: 3,
        },
    );
    assert_eq!(visible.len(), 4);
    assert!(
        visible
            .iter()
            .all(|p| (2..4).contains(&p.x) && (1..4).contains(&p.y))
    );
    assert!(visible.contains(&WorldPixel { x: 2, y: 1 }));
    assert!(visible.contains(&WorldPixel { x: 3, y: 2 }));
    assert!(!visible.contains(&WorldPixel { x: 4, y: 2 }));
    assert!(visible.len() <= 2 * 3);
    assert!(RiverCoverage::prepare(&[], 76).is_none());
}

#[test]
fn prepared_rivers_reuse_step_coverage_across_pans_and_rebuild_on_step_change() {
    let lines = vec![RiverLine {
        points: vec![fp_pixel(0, 2, 50), fp_pixel(8, 2, 50)],
    }];
    let mut prepared = PreparedRivers::new(lines);
    let first = prepared.coverage(50).expect("coverage at step 50") as *const _;
    let first_view = prepared
        .select_view(
            50,
            WorldPixel { x: 1, y: 1 },
            ViewSize {
                width: 4,
                height: 3,
            },
        )
        .expect("first view");
    assert_eq!(first_view, vec![[0, 1], [1, 1], [2, 1], [3, 1]]);
    let panned_view = prepared
        .select_view(
            50,
            WorldPixel { x: 3, y: 1 },
            ViewSize {
                width: 4,
                height: 3,
            },
        )
        .expect("panned view");
    assert_eq!(panned_view, vec![[0, 1], [1, 1], [2, 1], [3, 1]]);
    let reused = prepared.coverage(50).expect("retained coverage") as *const _;
    assert_eq!(first, reused, "panning must not rasterize the lines again");

    let other_step = prepared.coverage(51).expect("coverage at next step") as *const _;
    assert_ne!(first, other_step, "each zoom step has its own coverage");
    assert!(prepared.coverage(76).is_none());
}

#[test]
fn great_circle_distance_is_the_haversine_on_the_projections_sphere_in_whole_metres() {
    let at = |latitude: f64, longitude: f64| project(latitude, longitude).expect("projectable");
    // One degree of longitude on the equator is R x pi / 180 = 111,319.49 m; the positions are fixed-point (2.5 cm), so the whole
    // metres may differ by one from the exact value.
    for (to_latitude, to_longitude) in [(0.0, 1.0), (1.0, 0.0)] {
        let metres =
            great_circle_metres(at(0.0, 0.0), at(to_latitude, to_longitude)).expect("a distance");
        assert!((111_319..=111_320).contains(&metres), "{metres}");
    }
    // The same point, and symmetry.
    assert_eq!(great_circle_metres(at(53.3, -6.3), at(53.3, -6.3)), Some(0));
    let (dublin, london) = (at(53.3498, -6.2603), at(51.5074, -0.1278));
    let there = great_circle_metres(dublin, london).expect("a distance");
    assert_eq!(great_circle_metres(london, dublin), Some(there));
    // About 463 km on this sphere (the radius of the projection, not the Earth's mean).
    assert!((462_000..=465_000).contains(&there), "{there}");
}

fn stretch(id: &str, river: usize, ends: Option<usize>, last: (i32, i32)) -> RiverStretch {
    RiverStretch {
        id: id.to_owned(),
        river,
        kind: RiverStretchKind::River,
        points: vec![
            FixedPoint { x: 0, y: 0 },
            FixedPoint {
                x: last.0,
                y: last.1,
            },
        ],
        width_first: 0,
        width_last: 0,
        ends,
        drawn_first: 0,
        drawn_last: 0,
    }
}

fn network_of(stretches: Vec<RiverStretch>) -> RiverNetwork {
    let rivers = ["a", "b", "c"]
        .into_iter()
        .map(|id| RiverRiver {
            id: id.to_owned(),
            name: id.to_owned(),
            tier: 1,
        })
        .collect();
    RiverNetwork {
        show_from_step: [0, 0, 0],
        rivers,
        stretches,
    }
}

#[test]
fn a_rivers_mouth_prefers_the_sea_then_the_last_stretch_id_and_stops_at_its_own_join() {
    // River `a` has three exits: `a-1` and `a-3` reach the sea, `a-9` joins river `b` (its id is the last of the three, so the sea
    // preference, not the id order, keeps it from being chosen). `a-2` runs on into `a-3` and is no exit at all. River `b` has one
    // stretch joining river `c`, whose own stretch reaches the sea somewhere else.
    let network = network_of(vec![
        stretch("a-1", 0, None, (10, 10)),
        stretch("a-2", 0, Some(2), (20, 20)),
        stretch("a-3", 0, None, (30, 30)),
        stretch("a-9", 0, Some(4), (90, 90)),
        stretch("b-1", 1, Some(5), (40, 40)),
        stretch("c-1", 2, None, (50, 50)),
    ]);
    // The sea exits are `a-1` and `a-3`: the last of them wins.
    assert_eq!(network.mouth(0), Some(FixedPoint { x: 30, y: 30 }));
    // A tributary's mouth is where it joins: its own last point, never `c-1`'s.
    assert_eq!(network.mouth(1), Some(FixedPoint { x: 40, y: 40 }));
    assert_eq!(network.mouth(2), Some(FixedPoint { x: 50, y: 50 }));
    assert_eq!(network.mouth(3), None);
    assert_eq!(network.river_index("b"), Some(1));
    assert_eq!(network.river_index("nile"), None);
}

#[test]
fn with_no_sea_exit_the_last_joining_stretch_id_gives_the_mouth() {
    // River `a` has two joins and no sea exit: `a-1` joins river `b`, `a-2` joins river `c`; the last id wins whatever the order of
    // the file.
    let network = network_of(vec![
        stretch("a-2", 0, Some(2), (22, 22)),
        stretch("a-1", 0, Some(2), (11, 11)),
        stretch("c-1", 2, None, (50, 50)),
    ]);
    assert_eq!(network.mouth(0), Some(FixedPoint { x: 22, y: 22 }));
}

#[test]
fn a_locations_centre_is_the_middle_of_its_cell_as_a_fixed_point() {
    let location = Location {
        id: "x".to_owned(),
        name: "X".to_owned(),
        name_en: None,
        cell: Cell { x: -3, y: 7 },
        latitude_e4: 530_000,
        longitude_e4: -80_000,
        position: FixedPoint { x: 0, y: 0 },
        kind_index: 0,
        size: 1,
        building_indices: Vec::new(),
        abandoned: false,
        catchment_m: None,
        source: String::new(),
        confidence: Confidence::High,
    };
    assert_eq!(
        location.center(),
        FixedPoint {
            x: -3 * 32_768 + 16_384,
            y: 7 * 32_768 + 16_384
        }
    );
}
