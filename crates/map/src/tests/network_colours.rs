use super::*;

#[test]
fn rivers_cover_horizontal_vertical_diagonal_and_steep_segments() {
    for (end, expected_len) in [((3, 0), 4), ((0, 3), 4), ((3, 3), 4), ((1, 4), 5)] {
        let line = RiverLine {
            points: vec![fp_pixel(0, 0, 50), fp_pixel(end.0, end.1, 50)],
        };
        let coverage = RiverCoverage::prepare(&[line], 50).expect("valid step");
        assert_eq!(coverage.pixels().len(), expected_len);
        assert!(
            coverage
                .pixels()
                .contains(&WorldPixel { x: end.0, y: end.1 })
        );
    }
}

#[test]
fn network_tiles_keep_tapered_line_and_water_separate_and_are_view_bounded() {
    let map = fixture(all_land());
    let start = FixedPoint {
        x: 10 * i32::try_from(FIXED_PER_CELL).expect("cell scale fits i32") + 20_000,
        y: 21 * i32::try_from(FIXED_PER_CELL).expect("cell scale fits i32"),
    };
    let end = FixedPoint {
        x: 10 * i32::try_from(FIXED_PER_CELL).expect("cell scale fits i32") + 75_000,
        y: 21 * i32::try_from(FIXED_PER_CELL).expect("cell scale fits i32"),
    };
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
            points: vec![start, end],
            width_first: 2_000,
            width_last: 12_000,
            ends: None,
            drawn_first: 2_000,
            drawn_last: 12_000,
        }],
    };
    let top = WorldPixel {
        x: fixed_to_pixel(start, i64::from(STEP_SIZE[53])).x - 1,
        y: fixed_to_pixel(start, i64::from(STEP_SIZE[53])).y - 2,
    };
    let view = ViewSize {
        width: 24,
        height: 16,
    };
    let mut prepared = PreparedRiverNetwork::new(&map, &network);
    let first = prepared
        .select_view(53, top, view)
        .expect("valid network tile");
    let second = prepared
        .select_view(53, top, view)
        .expect("cached network tile");
    assert_eq!(first, second);
    assert!(
        !first.line.is_empty(),
        "the narrow upstream portion remains a blue line"
    );
    assert!(
        !first.water.is_empty(),
        "the downstream portion widens into river water"
    );
    assert!(
        first
            .line
            .iter()
            .chain(&first.water)
            .all(|p| p.x >= 0 && p.y >= 0 && p.x < 24 && p.y < 16)
    );
}

#[test]
fn format_two_river_water_adds_a_bank_before_value_mode_colours() {
    let map = fixture(all_land());
    let step = 50_u8;
    let pixel = fixed_to_pixel(
        FixedPoint {
            x: 11 * i32::try_from(FIXED_PER_CELL).expect("cell scale fits i32"),
            y: 21 * i32::try_from(FIXED_PER_CELL).expect("cell scale fits i32"),
        },
        i64::from(STEP_SIZE[usize::from(step)]),
    );
    let water = BTreeSet::from([WorldPixel {
        x: pixel.x + 1,
        y: pixel.y,
    }]);
    assert_eq!(
        reference_colour_with_river_network(
            &map,
            step,
            pixel,
            &BTreeSet::new(),
            &water,
            &BTreeMap::new(),
            None
        ),
        Some(map.terrains[0].solid)
    );
    assert_eq!(
        reference_colour_with_river_network(
            &map,
            step,
            WorldPixel {
                x: pixel.x + 1,
                y: pixel.y
            },
            &BTreeSet::new(),
            &water,
            &BTreeMap::new(),
            None
        ),
        Some(map.lake)
    );
}

#[test]
fn a_narrow_tributary_line_is_removed_under_another_stretches_water() {
    let map = fixture(all_land());
    let center = |x: i32, y: i32| FixedPoint {
        x: x * 32_768 + 16_384,
        y: y * 32_768 + 16_384,
    };
    let network = RiverNetwork {
        show_from_step: [0, 0, 0],
        rivers: vec![
            RiverRiver {
                id: "main".into(),
                name: "Main".into(),
                tier: 1,
            },
            RiverRiver {
                id: "branch".into(),
                name: "Branch".into(),
                tier: 1,
            },
        ],
        stretches: vec![
            RiverStretch {
                id: "main-course".into(),
                river: 0,
                kind: RiverStretchKind::River,
                points: vec![center(10, 21), center(12, 21)],
                width_first: 8_000,
                width_last: 8_000,
                ends: None,
                drawn_first: 8_000,
                drawn_last: 8_000,
            },
            RiverStretch {
                id: "tributary".into(),
                river: 1,
                kind: RiverStretchKind::River,
                points: vec![center(10, 20), center(10, 21)],
                width_first: 1_000,
                width_last: 1_000,
                ends: Some(0),
                drawn_first: 1_000,
                drawn_last: 1_000,
            },
        ],
    };
    let mut prepared = PreparedRiverNetwork::new(&map, &network);
    let anchor = fixed_to_pixel(center(10, 21), i64::from(STEP_SIZE[53]));
    let parts = prepared
        .select_view(
            53,
            WorldPixel {
                x: anchor.x - 8,
                y: anchor.y - 8,
            },
            ViewSize {
                width: 24,
                height: 24,
            },
        )
        .expect("confluence raster");
    assert!(!parts.water.is_empty());
    assert!(
        parts.line.is_disjoint(&parts.water),
        "all river water hides every narrow line"
    );
}

#[test]
fn format_two_elevation_keeps_line_water_and_bank_colours() {
    let map = encoded_elevation_map();
    let pixel = fixed_to_pixel(
        FixedPoint {
            x: 16_384,
            y: 16_384,
        },
        i64::from(STEP_SIZE[50]),
    );
    let line = BTreeSet::from([pixel]);
    let water = BTreeSet::from([WorldPixel {
        x: pixel.x + 2,
        y: pixel.y + 2,
    }]);
    let bank = WorldPixel {
        x: pixel.x + 2,
        y: pixel.y + 1,
    };
    let empty = BTreeMap::new();
    assert_eq!(
        reference_colour_with_river_network_elevation(&map, 50, pixel, &line, &water, &empty),
        Some(map.river)
    );
    let water_pixel = *water.first().expect("water pixel");
    assert_eq!(
        reference_colour_with_river_network_elevation(&map, 50, water_pixel, &line, &water, &empty),
        Some(map.lake)
    );
    assert_eq!(
        reference_colour_with_river_network_elevation(&map, 50, bank, &line, &water, &empty),
        Some(map.terrains[0].solid)
    );
    let interior = fixed_to_pixel(
        FixedPoint {
            x: 49_152,
            y: 49_152,
        },
        i64::from(STEP_SIZE[50]),
    );
    let expected = reference_colour_with_elevation(&map, 50, interior, &BTreeSet::new(), &empty);
    assert_ne!(
        expected,
        Some(map.terrains[0].solid),
        "interior elevation is distinguishable"
    );
    assert_eq!(
        reference_colour_with_river_network_elevation(
            &map,
            50,
            interior,
            &BTreeSet::new(),
            &BTreeSet::new(),
            &empty
        ),
        expected
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "assert all format-2 colour precedence rules against one prepared test map"
)]
fn network_colours_keep_river_location_bank_value_and_empty_set_ordering() {
    let mut map = fixture(all_land());
    map.terrains[0].solid = Rgba8::opaque(43, 51, 59);
    map.terrains.push(TerrainStyle {
        solid: Rgba8::opaque(71, 83, 97),
        second: Rgba8::opaque(1, 1, 1),
        dark: Rgba8::opaque(2, 2, 2),
        dark_lit: Rgba8::opaque(3, 3, 3),
    });
    map.cells[4] = Surface::Land {
        terrain: 1,
        usable: true,
    };
    let step = 50;
    let pixel = pixels_for_cell(Cell { x: 11, y: 21 }, step)[4];
    let line = BTreeSet::from([pixel]);
    let water_pixel = pixels_for_cell(Cell { x: 11, y: 21 }, step)[0];
    let water = BTreeSet::from([water_pixel]);
    let bank = [(-1, 0), (1, 0), (0, -1), (0, 1)]
        .into_iter()
        .map(|(dx, dy)| WorldPixel {
            x: water_pixel.x + dx,
            y: water_pixel.y + dy,
        })
        .find(|candidate| {
            matches!(
                surface_for_pixel(&map, step, *candidate),
                Some(Surface::Land { terrain: 1, .. })
            )
        })
        .expect("water neighbour is land in the forest terrain cell");
    let location_colour = Rgba8::opaque(201, 101, 51);
    let locations = BTreeMap::from([
        (pixel, location_colour),
        (water_pixel, location_colour),
        (bank, location_colour),
    ]);
    assert_eq!(
        reference_colour_with_river_network(&map, step, pixel, &line, &water, &locations, None),
        Some(map.river)
    );
    assert_eq!(
        reference_colour_with_river_network(
            &map,
            step,
            water_pixel,
            &line,
            &water,
            &locations,
            None
        ),
        Some(map.lake)
    );
    let pasture_pixel = pixels_for_cell(Cell { x: 10, y: 21 }, step)[4];
    assert_eq!(
        reference_colour_with_river_network(
            &map,
            step,
            pasture_pixel,
            &BTreeSet::from([pasture_pixel]),
            &BTreeSet::new(),
            &BTreeMap::new(),
            None
        ),
        Some(map.river)
    );
    assert_eq!(
        reference_colour_with_river_network(
            &map,
            step,
            pasture_pixel,
            &BTreeSet::new(),
            &BTreeSet::from([pasture_pixel]),
            &BTreeMap::new(),
            None
        ),
        Some(map.lake)
    );
    assert_eq!(
        reference_colour_with_river_network(&map, step, bank, &line, &water, &locations, None),
        Some(location_colour)
    );
    assert_eq!(
        reference_colour_with_river_network(
            &map,
            step,
            bank,
            &line,
            &water,
            &BTreeMap::new(),
            None
        ),
        Some(map.terrains[1].solid)
    );
    assert!(
        !has_water_neighbour(&map, step, bank),
        "the river bank sample is inland from sea and lake"
    );
    let line_neighbour = WorldPixel {
        x: pixel.x + 1,
        y: pixel.y,
    };
    assert_ne!(
        reference_colour_with_river_network(
            &map,
            step,
            line_neighbour,
            &line,
            &BTreeSet::new(),
            &BTreeMap::new(),
            None
        ),
        Some(map.river)
    );

    let owners = vec![0_u16; 9];
    let values = [0_u16];
    let mode = ModeInputs {
        owners: &owners,
        values: &values,
    };
    assert_eq!(
        reference_colour_with_river_network(
            &map,
            step,
            bank,
            &BTreeSet::new(),
            &water,
            &BTreeMap::new(),
            Some(&mode)
        ),
        Some(map.terrains[1].solid)
    );
    let mut coast_map = map.clone();
    coast_map.cells[1] = Surface::Sea { depth: 100 };
    let coastal = pixels_for_cell(Cell { x: 11, y: 21 }, step)
        .into_iter()
        .find(|p| has_water_neighbour(&coast_map, step, *p))
        .expect("coastal land pixel");
    assert_eq!(
        reference_colour_with_river_network(
            &coast_map,
            step,
            coastal,
            &BTreeSet::new(),
            &BTreeSet::new(),
            &BTreeMap::new(),
            Some(&mode)
        ),
        Some(mode_colour(0))
    );

    let empty = BTreeSet::new();
    assert_eq!(
        reference_colour_with_river_network(
            &map,
            step,
            pixel,
            &empty,
            &empty,
            &BTreeMap::new(),
            None
        ),
        reference_colour_with_locations(&map, step, pixel, &empty, &BTreeMap::new()),
    );
    assert_eq!(
        reference_colour_with_river_network(
            &map,
            step,
            pixel,
            &empty,
            &empty,
            &BTreeMap::new(),
            Some(&mode)
        ),
        reference_colour_with_mode(&map, step, pixel, &empty, &BTreeMap::new(), Some(&mode)),
    );
}

#[test]
fn fixture_network_uses_confluence_widths_and_crosses_the_wide_threshold() {
    let fixture = fixture::fixture();
    let network = &fixture.river_network;
    let main = network
        .stretches
        .iter()
        .find(|s| s.id == "main-down")
        .expect("main downstream");
    assert_eq!(main.drawn_first, 600);
    assert!(main.drawn_last > main.drawn_first);
    let mut narrow = PreparedRiverNetwork::new(&fixture.data, network);
    let mut wide = PreparedRiverNetwork::new(&fixture.data, network);
    let view = ViewSize {
        width: 80,
        height: 80,
    };
    let anchor_zero = fixed_to_pixel(main.points[0], i64::from(STEP_SIZE[0]));
    let top_zero = WorldPixel {
        x: anchor_zero.x - 4,
        y: anchor_zero.y - 4,
    };
    let anchor_75 = fixed_to_pixel(main.points[0], i64::from(STEP_SIZE[75]));
    let top_75 = WorldPixel {
        x: anchor_75.x - 20,
        y: anchor_75.y - 20,
    };
    let at_zero = narrow
        .select_view(0, top_zero, view)
        .expect("coarse fixture step");
    let at_75 = wide
        .select_view(75, top_75, view)
        .expect("close fixture step");
    assert!(!at_zero.line.is_empty());
    assert!(at_zero.water.is_empty());
    assert!(!at_75.water.is_empty());
}

#[test]
fn confluence_widths_propagate_and_interpolate_at_both_ends() {
    let point = FixedPoint { x: 1, y: 2 };
    let stretch = |id: &str, first, last, ends| RiverStretch {
        id: id.into(),
        river: 0,
        kind: RiverStretchKind::River,
        points: vec![
            point,
            FixedPoint {
                x: point.x + 1,
                y: point.y,
            },
        ],
        width_first: first,
        width_last: last,
        ends,
        drawn_first: first,
        drawn_last: last,
    };
    let mut chain = vec![
        stretch("up", 40, 30, Some(1)),
        stretch("mid", 30, 30, Some(2)),
        stretch("down", 20, 60, None),
    ];
    apply_confluence_widths(&mut chain);
    assert_eq!((chain[0].drawn_first, chain[0].drawn_last), (40, 40));
    assert_eq!((chain[1].drawn_first, chain[1].drawn_last), (40, 40));
    assert_eq!((chain[2].drawn_first, chain[2].drawn_last), (40, 60));
    assert_eq!(
        river_width_at(chain[2].drawn_first, chain[2].drawn_last, 0, 1),
        Some(40)
    );
    assert_eq!(
        river_width_at(chain[2].drawn_first, chain[2].drawn_last, 1, 1),
        Some(60)
    );

    let mut tributary = vec![
        stretch("large-branch", 30, 80, Some(1)),
        stretch("main", 40, 50, None),
    ];
    apply_confluence_widths(&mut tributary);
    assert_eq!(
        (tributary[1].drawn_first, tributary[1].drawn_last),
        (80, 80)
    );
    assert_eq!(
        river_width_at(10, 50, 1, 3),
        Some(23),
        "partial position floors interpolation"
    );
}
