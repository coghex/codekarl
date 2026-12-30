use super::*;

#[test]
fn constant_width_at_the_threshold_is_water_and_one_unit_under_is_line() {
    let map = fixture(all_land());
    let point = FixedPoint {
        x: 10 * 32_768 + 16_384,
        y: 21 * 32_768 + 16_384,
    };
    let network = |width| RiverNetwork {
        show_from_step: [0, 0, 0],
        rivers: vec![RiverRiver {
            id: "main".into(),
            name: "Main".into(),
            tier: 1,
        }],
        stretches: vec![RiverStretch {
            id: "course".into(),
            river: 0,
            kind: RiverStretchKind::River,
            points: vec![
                point,
                FixedPoint {
                    x: point.x + 120_000,
                    y: point.y,
                },
            ],
            width_first: width,
            width_last: width,
            ends: None,
            drawn_first: width,
            drawn_last: width,
        }],
    };
    let top = fixed_to_pixel(point, i64::from(STEP_SIZE[53]));
    let origin = WorldPixel {
        x: top.x - 4,
        y: top.y - 4,
    };
    let view = ViewSize {
        width: 32,
        height: 16,
    };
    let narrow_network = network(7_484);
    let mut narrow = PreparedRiverNetwork::new(&map, &narrow_network);
    let under = narrow.select_view(53, origin, view).unwrap();
    assert!(!under.line.is_empty());
    assert!(under.water.is_empty());
    let wide_network = network(7_485);
    let mut wide = PreparedRiverNetwork::new(&map, &wide_network);
    let at = wide.select_view(53, origin, view).unwrap();
    assert!(!at.water.is_empty());
    assert!(at.line.is_empty());
}

#[test]
fn each_segment_distance_case_includes_the_integer_boundary_and_excludes_one_more_unit() {
    let map = fixture(all_land());
    let pixel = pixels_for_cell(Cell { x: 11, y: 21 }, 53)[10];
    let c = sample_point(pixel, 53).expect("sample centre");
    let observe = |points: Vec<FixedPoint>| {
        let network = RiverNetwork {
            show_from_step: [0, 0, 0],
            rivers: vec![RiverRiver {
                id: "main".into(),
                name: "Main".into(),
                tier: 1,
            }],
            stretches: vec![RiverStretch {
                id: "course".into(),
                river: 0,
                kind: RiverStretchKind::River,
                points,
                width_first: 7_485,
                width_last: 7_485,
                ends: None,
                drawn_first: 7_485,
                drawn_last: 7_485,
            }],
        };
        let mut prepared = PreparedRiverNetwork::new(&map, &network);
        let parts = prepared
            .select_view(
                53,
                WorldPixel {
                    x: pixel.x - 1,
                    y: pixel.y - 1,
                },
                ViewSize {
                    width: 3,
                    height: 3,
                },
            )
            .unwrap();
        parts.water.contains(&WorldPixel { x: 1, y: 1 })
    };
    let segment_case = |distance: i32, case: u8| {
        let (a, b) = match case {
            0 => (
                FixedPoint {
                    x: c.x - 20_000,
                    y: c.y + distance,
                },
                FixedPoint {
                    x: c.x + 20_000,
                    y: c.y + distance,
                },
            ),
            1 => (
                FixedPoint {
                    x: c.x - distance - 10_000,
                    y: c.y,
                },
                FixedPoint {
                    x: c.x - distance,
                    y: c.y,
                },
            ),
            _ => (
                FixedPoint {
                    x: c.x + distance,
                    y: c.y,
                },
                FixedPoint {
                    x: c.x + distance + 10_000,
                    y: c.y,
                },
            ),
        };
        observe(vec![a, b])
    };
    for case in 0..3 {
        assert!(
            segment_case(3_742, case),
            "inside boundary for distance case {case}"
        );
        assert!(
            !segment_case(3_743, case),
            "outside boundary for distance case {case}"
        );
    }
}

#[test]
fn nearest_points_just_before_and_after_the_turn_split_line_from_water() {
    let map = fixture(all_land());
    let before = pixels_for_cell(Cell { x: 11, y: 21 }, 53)
        .into_iter()
        .find(|pixel| {
            matches!(
                surface_for_pixel(&map, 53, *pixel),
                Some(Surface::Land { .. })
            ) && matches!(
                surface_for_pixel(
                    &map,
                    53,
                    WorldPixel {
                        x: pixel.x + 1,
                        y: pixel.y
                    }
                ),
                Some(Surface::Land { .. })
            )
        })
        .expect("adjacent sample pair in crop");
    let c = sample_point(before, 53).unwrap();
    let next = WorldPixel {
        x: before.x + 1,
        y: before.y,
    };
    let second_sample_x = sample_point(next, 53).unwrap().x;
    let total = 100_000_i64;
    let turn = (5_485 * total + 9_999) / 10_000;
    let a = FixedPoint {
        x: i32::try_from(i64::from(c.x) + i64::from(second_sample_x - c.x) / 2 - turn).unwrap(),
        y: c.y,
    };
    let b = FixedPoint {
        x: a.x + i32::try_from(total).unwrap(),
        y: a.y,
    };
    let network = RiverNetwork {
        show_from_step: [0, 0, 0],
        rivers: vec![RiverRiver {
            id: "main".into(),
            name: "Main".into(),
            tier: 1,
        }],
        stretches: vec![RiverStretch {
            id: "taper".into(),
            river: 0,
            kind: RiverStretchKind::River,
            points: vec![a, b],
            width_first: 2_000,
            width_last: 12_000,
            ends: None,
            drawn_first: 2_000,
            drawn_last: 12_000,
        }],
    };
    let origin = WorldPixel {
        x: before.x - 1,
        y: before.y - 1,
    };
    let mut prepared = PreparedRiverNetwork::new(&map, &network);
    let parts = prepared
        .select_view(
            53,
            origin,
            ViewSize {
                width: 4,
                height: 3,
            },
        )
        .unwrap();
    assert!(
        !parts.water.contains(&WorldPixel { x: 1, y: 1 }),
        "nearest point just above m* is not water"
    );
    assert!(
        parts.water.contains(&WorldPixel { x: 2, y: 1 }),
        "nearest point just below the downstream side of m* is water"
    );
}

#[test]
fn taper_places_the_line_cut_at_the_turn_and_widens_water_downstream() {
    let mut map = fixture(all_land());
    map.crop.width = 16;
    map.cells = vec![
        Surface::Land {
            terrain: 0,
            usable: true
        };
        16 * 3
    ];
    map.elevations = vec![11_004; 16 * 3];
    map.fertility = vec![500; 16 * 3];
    map.climate_temperature_tenths = vec![100; 16 * 3];
    map.climate_gdd = vec![1000; 16 * 3];
    map.climate_rainfall_mm = vec![1000; 16 * 3];
    map.glacier = vec![false; 16 * 3];
    map.hillside = vec![0; 16 * 3];
    let a = FixedPoint {
        x: 10 * 32_768 + 16_384,
        y: 21 * 32_768 + 16_384,
    };
    let b = FixedPoint {
        x: a.x + 5 * 32_768,
        y: a.y,
    };
    let total = i64::from(b.x - a.x);
    let turn = (5_485 * total + 27_999) / 28_000;
    let x_cut = FixedPoint {
        x: a.x + i32::try_from(turn).unwrap(),
        y: a.y,
    };
    let network = RiverNetwork {
        show_from_step: [0, 0, 0],
        rivers: vec![RiverRiver {
            id: "main".into(),
            name: "Main".into(),
            tier: 1,
        }],
        stretches: vec![RiverStretch {
            id: "taper".into(),
            river: 0,
            kind: RiverStretchKind::River,
            points: vec![a, b],
            width_first: 2_000,
            width_last: 30_000,
            ends: None,
            drawn_first: 2_000,
            drawn_last: 30_000,
        }],
    };
    let p = i64::from(STEP_SIZE[53]);
    let target = fixed_to_pixel(x_cut, p);
    let origin = WorldPixel {
        x: fixed_to_pixel(a, p).x - 2,
        y: fixed_to_pixel(a, p).y - 3,
    };
    let view = ViewSize {
        width: 48,
        height: 12,
    };
    let mut prepared = PreparedRiverNetwork::new(&map, &network);
    let parts = prepared.select_view(53, origin, view).unwrap();
    let local_cut = WorldPixel {
        x: target.x - origin.x,
        y: target.y - origin.y,
    };
    assert!(
        parts.line.contains(&local_cut) || parts.water.contains(&local_cut),
        "the line/water transition reaches X's pixel"
    );
    let turn_x = target.x - origin.x + 3;
    let end_x = fixed_to_pixel(b, p).x - origin.x - 2;
    let rows_at = |x| parts.water.iter().filter(|pixel| pixel.x == x).count();
    assert!(
        rows_at(end_x) > rows_at(turn_x),
        "water is wider at the end than beside the turning position: end={}, turn={}",
        rows_at(end_x),
        rows_at(turn_x)
    );
}

#[test]
fn river_segments_stop_at_lake_shores_with_and_without_shore_detail() {
    let mut map = fixture(all_land());
    map.cells[4] = Surface::Lake;
    let a = FixedPoint {
        x: 10 * 32_768 + 16_384,
        y: 21 * 32_768 + 16_384,
    };
    let b = FixedPoint {
        x: 12 * 32_768 + 16_384,
        y: a.y,
    };
    let network = RiverNetwork {
        show_from_step: [0, 0, 0],
        rivers: vec![RiverRiver {
            id: "main".into(),
            name: "Main".into(),
            tier: 1,
        }],
        stretches: vec![RiverStretch {
            id: "lake-crossing".into(),
            river: 0,
            kind: RiverStretchKind::River,
            points: vec![a, b],
            width_first: 10_000,
            width_last: 10_000,
            ends: None,
            drawn_first: 10_000,
            drawn_last: 10_000,
        }],
    };
    for step in [13_u8, 53] {
        let p = i64::from(STEP_SIZE[usize::from(step)]);
        let start = fixed_to_pixel(a, p);
        let top = WorldPixel {
            x: start.x - 4,
            y: start.y - 6,
        };
        let view = ViewSize {
            width: 32,
            height: 16,
        };
        let mut prepared = PreparedRiverNetwork::new(&map, &network);
        let parts = prepared.select_view(step, top, view).unwrap();
        let pixels = parts
            .line
            .union(&parts.water)
            .copied()
            .collect::<BTreeSet<_>>();
        assert!(!pixels.is_empty(), "coverage at step {step}");
        let lake_pixel_x = fixed_to_pixel(
            FixedPoint {
                x: 11 * 32_768 + 16_384,
                y: a.y,
            },
            p,
        )
        .x;
        let mut left_shore = false;
        let mut right_shore = false;
        for relative in &pixels {
            let world = WorldPixel {
                x: relative.x + top.x,
                y: relative.y + top.y,
            };
            let sample = jittered_point(sample_point(world, step).unwrap(), step).unwrap();
            assert_ne!(cell_of(sample), Cell { x: 11, y: 21 });
            assert!(matches!(
                surface_for_pixel(&map, step, world),
                Some(Surface::Land { .. })
            ));
            left_shore |= world.x < lake_pixel_x;
            right_shore |= world.x > lake_pixel_x;
        }
        if step >= 53 {
            assert!(
                left_shore && right_shore,
                "the river meets both lake shores at step {step}"
            );
        } else {
            assert!(
                !pixels.is_empty(),
                "the coarse line remains on land without shore detail"
            );
        }
    }
}

#[test]
fn bend_outer_corner_is_filled_once_by_the_segment_ending_at_the_bend() {
    let map = fixture(all_land());
    let pixel = pixels_for_cell(Cell { x: 11, y: 21 }, 75)[10];
    let c = sample_point(pixel, 75).unwrap();
    let bend = FixedPoint {
        x: c.x - 2_700,
        y: c.y + 2_700,
    };
    let a = FixedPoint {
        x: bend.x - 20_000,
        y: bend.y,
    };
    let end = FixedPoint {
        x: bend.x,
        y: bend.y + 20_000,
    };
    let network = |points| RiverNetwork {
        show_from_step: [0, 0, 0],
        rivers: vec![RiverRiver {
            id: "main".into(),
            name: "Main".into(),
            tier: 1,
        }],
        stretches: vec![RiverStretch {
            id: "bend".into(),
            river: 0,
            kind: RiverStretchKind::River,
            points,
            width_first: 8_000,
            width_last: 8_000,
            ends: None,
            drawn_first: 8_000,
            drawn_last: 8_000,
        }],
    };
    let origin = WorldPixel {
        x: pixel.x - 1,
        y: pixel.y - 1,
    };
    let view = ViewSize {
        width: 3,
        height: 3,
    };
    let bent_network = network(vec![a, bend, end]);
    let mut corner_raster = PreparedRiverNetwork::new(&map, &bent_network);
    let coverage = corner_raster.select_view(75, origin, view).unwrap();
    assert!(coverage.water.contains(&WorldPixel { x: 1, y: 1 }));
    let first_segment_network = network(vec![a, bend]);
    let mut first_segment = PreparedRiverNetwork::new(&map, &first_segment_network);
    let single = first_segment.select_view(75, origin, view).unwrap();
    assert!(single.water.contains(&WorldPixel { x: 1, y: 1 }));
}

#[test]
fn diagonal_taper_keeps_the_review_witness_pixel_when_a_collinear_point_is_added() {
    let mut map = fixture(vec![
        Surface::Land {
            terrain: 0,
            usable: true
        };
        24 * 16
    ]);
    map.crop = Crop {
        origin: Cell {
            x: 24_100,
            y: 14_700,
        },
        width: 24,
        height: 16,
    };
    let a = FixedPoint {
        x: 790_108_008,
        y: 481_991_278,
    };
    let b = FixedPoint {
        x: 790_128_024,
        y: 482_001_286,
    };
    let s = FixedPoint {
        x: 790_124_008,
        y: 481_999_278,
    };
    let make = |points| RiverNetwork {
        show_from_step: [0, 0, 0],
        rivers: vec![RiverRiver {
            id: "main".into(),
            name: "Main".into(),
            tier: 1,
        }],
        stretches: vec![RiverStretch {
            id: "course".into(),
            river: 0,
            kind: RiverStretchKind::River,
            points,
            width_first: 2_000,
            width_last: 12_000,
            ends: None,
            drawn_first: 2_000,
            drawn_last: 12_000,
        }],
    };
    let top = WorldPixel {
        x: 158_335,
        y: 96_590,
    };
    let view = ViewSize {
        width: 12,
        height: 12,
    };
    let plain_network = make(vec![a, b]);
    let mut plain = PreparedRiverNetwork::new(&map, &plain_network);
    let original = plain
        .select_view(53, top, view)
        .expect("original diagonal raster");
    let subdivided_network = make(vec![a, s, b]);
    let mut subdivided = PreparedRiverNetwork::new(&map, &subdivided_network);
    let with_point = subdivided
        .select_view(53, top, view)
        .expect("subdivided diagonal raster");
    assert_eq!(original, with_point);
    for points in [
        vec![
            a,
            FixedPoint {
                x: 790_118_016,
                y: 481_996_282,
            },
            b,
        ],
        vec![
            a,
            FixedPoint {
                x: 790_116_008,
                y: 481_995_278,
            },
            FixedPoint {
                x: 790_124_008,
                y: 481_999_278,
            },
            b,
        ],
    ] {
        let network = make(points);
        let mut candidate = PreparedRiverNetwork::new(&map, &network);
        assert_eq!(
            original,
            candidate
                .select_view(53, top, view)
                .expect("point-subdivided raster")
        );
    }
    assert!(
        original.water.contains(&WorldPixel { x: 5, y: 3 }),
        "the translated review sample remains dark river water"
    );
}
