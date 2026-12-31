use super::{
    Arc, CLEAR, CROP, DestinationRect, MetalFilter, MetalMap, MetalMapError, MetalMapInput,
    MetalMapRules, MetalQuad, MetalTerrainKind, MetalTerrainRule, ORIGIN, PixelSource,
    RiverCoverage, RiverLine, STEP, STEP_SIZE, SourceRect, ViewSize, at, bgra_at, byte, corner,
    expected_target, fixture, input_of, input_with, map_at, map_of, readback_clear, readback_map,
    readback_quad, rect, rules_of, source, the_fixture,
};

/// Encode a local river fixture at two zoom steps through Metal's offscreen map pass. Both maps share one input generation, just as
/// the resident-grid zoom path does, while each step carries its newly selected river vector.
pub(crate) fn readback_map_ireland_rivers_after_zoom() {
    // Keep this crash regression independent of the shipped map assets: the GPU-metal crate owns
    // its small input and river line, while the live rule table still supplies the river colour.
    let (input, crop, river, river_center, river_colour) = metal_zoom_fixture();
    let counts = [
        readback_zoom_step(&input, &crop, &river, river_colour, 56, river_center),
        readback_zoom_step(&input, &crop, &river, river_colour, 55, river_center),
    ];
    assert_ne!(
        counts[0], counts[1],
        "the zoom change selects a new river buffer size"
    );
}

fn metal_zoom_fixture() -> (
    Arc<MetalMapInput>,
    ck_map::Crop,
    RiverLine,
    ck_map::FixedPoint,
    [u8; 4],
) {
    const ORIGIN: [i32; 2] = [24_100, 14_700];
    const SIZE: [u32; 2] = [24, 16];
    const CELLS: usize = SIZE[0] as usize * SIZE[1] as usize;
    const FIXED_PER_CELL: i32 = 32_768;
    let river_colour = [0x3a, 0x78, 0xc2, 0xff];
    let rules = MetalMapRules {
        terrains: vec![MetalTerrainRule {
            kind: MetalTerrainKind::Land,
            tone: [
                [0x10, 0x20, 0x10, 0xff],
                [0x10, 0x20, 0x10, 0xff],
                [0x30, 0x60, 0x20, 0xff],
                [0x30, 0x60, 0x20, 0xff],
            ],
            shadow: [[0x30, 0x60, 0x20, 0xff]; 3],
            lit: [[0x10, 0x20, 0x10, 0xff]; 3],
        }],
        sea: [0x05, 0x08, 0x0e, 0xff],
        shallow_sea: [0x0b, 0x14, 0x22, 0xff],
        lake: [0x0b, 0x14, 0x22, 0xff],
        river: river_colour,
        ice: [0xe8, 0xe9, 0xed, 0xff],
        ice_second: [0xb9, 0xbc, 0xc6, 0xff],
        overlay_palette: Vec::new(),
        shallow_threshold: 40,
        steps: STEP_SIZE,
    };
    let mut grid_a = Vec::with_capacity(CELLS * 4);
    let mut grid_b = Vec::with_capacity(CELLS * 4);
    for _ in 0..CELLS {
        grid_a.extend_from_slice(&[0, 1, 128, 255]);
        grid_b.extend_from_slice(&[0x2a, 0xf8, 0, 255]); // 11,000 metres encoded as metres + 11,000.
    }
    let input = Arc::new(
        MetalMapInput::new(184, ORIGIN, SIZE, grid_a.into(), grid_b.into(), &rules)
            .expect("the local zoom fixture has valid grids and rules"),
    );
    let crop = ck_map::Crop {
        origin: ck_map::Cell {
            x: ORIGIN[0],
            y: ORIGIN[1],
        },
        width: SIZE[0],
        height: SIZE[1],
    };
    let fixed = |x: i32, y: i32| ck_map::FixedPoint {
        x: x * FIXED_PER_CELL,
        y: y * FIXED_PER_CELL,
    };
    let river = RiverLine {
        points: vec![
            fixed(ORIGIN[0] + 2, ORIGIN[1] + 8),
            fixed(ORIGIN[0] + 22, ORIGIN[1] + 8),
        ],
    };
    let river_center = fixed(ORIGIN[0] + 12, ORIGIN[1] + 8);
    (input, crop, river, river_center, river_colour)
}

fn readback_zoom_step(
    input: &Arc<MetalMapInput>,
    crop: &ck_map::Crop,
    river: &RiverLine,
    river_colour: [u8; 4],
    step: u8,
    river_center: ck_map::FixedPoint,
) -> usize {
    let view = [320_u32, 240_u32];
    let view_size = ViewSize {
        width: view[0],
        height: view[1],
    };
    let coverage =
        RiverCoverage::prepare(std::slice::from_ref(river), step).expect("valid zoom step");
    assert!(
        !coverage.pixels().is_empty(),
        "the local fixture has river coverage at step {step}"
    );
    let top_left = ck_map::Camera::new(step, river_center, view_size, *crop)
        .expect("camera fits the local zoom fixture")
        .top_left();
    let rivers = coverage
        .select(top_left, view_size)
        .into_iter()
        .map(|pixel| {
            [
                u32::try_from(i64::from(pixel.x) - i64::from(top_left.x))
                    .expect("river x is visible"),
                u32::try_from(i64::from(pixel.y) - i64::from(top_left.y))
                    .expect("river y is visible"),
            ]
        })
        .collect::<Vec<_>>();
    assert!(
        !rivers.is_empty(),
        "the zoomed fixture view includes rivers at step {step}"
    );
    let map = MetalMap::new_with_rivers(
        Arc::clone(input),
        step,
        [top_left.x, top_left.y],
        view,
        rect(0, 0, 320, 240),
        source(0.0, 0.0, 320.0, 240.0),
        rivers.clone(),
    )
    .expect("the zoomed fixture map is valid");
    let drawn = readback_map(320, 240, CLEAR, Some(&map), None)
        .expect("Metal encodes the full river buffer at this zoom");
    let target = drawn.target.expect("the map pass writes its target");
    for [x, y] in &rivers {
        let offset = usize::try_from((y * view[0] + x) * 4).expect("view pixel fits");
        assert_eq!(
            &target[offset..offset + 4],
            &river_colour,
            "the new step's river pixel is drawn at ({x}, {y})"
        );
    }
    rivers.len()
}

/// Negative control: with one rule table entry deliberately wrong (pasture's second tone another colour) the readback changes in
/// exactly the pixels that show a tone made from it (the three shadow-side tones), and in no other.
pub(crate) fn readback_map_negative_control() {
    let fixture = the_fixture();
    let wrong = fixture.with_other_pasture_second_tone();
    let input = input_of(&wrong, 1);
    let shadow = ck_map::look::TerrainShades::of(&fixture.terrains[2].style)
        .shadow
        .map(|tone| tone.0);
    let mut changed = 0;
    for scenario in fixture::Fixture::scenarios() {
        let map = map_at(&input, scenario.step, scenario.top_left, scenario.view, 1);
        let drawn = readback_map(
            scenario.view[0] * 4,
            scenario.view[1] * 4,
            CLEAR,
            Some(&map),
            None,
        )
        .expect("the readback works");
        let got = drawn.target.expect("a map target");
        let want = fixture.reference_image(scenario.step, scenario.top_left, scenario.view);
        for (index, (got, want)) in got.chunks_exact(4).zip(want.chunks_exact(4)).enumerate() {
            assert_eq!(
                got != want,
                shadow.iter().any(|tone| want == tone),
                "{}: pixel {index} (reference {want:?}, drawn {got:?})",
                scenario.name
            );
            changed += usize::from(got != want);
        }
    }
    assert!(changed > 0, "the wrong entry changed something");
}

/// A view that is not the crop's shape (5 x 3 over 7 x 5) and one larger than the crop (9 x 7) read the same cells.
pub(crate) fn readback_map_view_sizes() {
    let input = input_with(1);
    for view in [[1, 1], [5, 3], [9, 7], [7, 5], [2, 9]] {
        let top_left = at(-1, -1);
        let map = map_of(&input, top_left, view, 1);
        let drawn = readback_map(view[0] * 4, view[1] * 4, CLEAR, Some(&map), None)
            .expect("the readback works");
        assert_eq!(
            drawn.target.expect("a map target"),
            expected_target(top_left, view),
            "view {view:?}"
        );
    }
}

/// The enlarged map: at scales 1 and 2 every drawable pixel equals the map pixel whose point rectangle contains its centre. A
/// window smaller than `view x 4` points crops the partial right and bottom map pixel, never stretches it.
pub(crate) fn readback_map_enlarged() {
    let input = input_with(1);
    let view = [5, 3];
    let top_left = at(2, 1);
    let target = expected_target(top_left, view);
    let map_pixel = |x: u32, y: u32| -> [u8; 4] {
        let offset = usize::try_from((y * view[0] + x) * 4).expect("small");
        [
            target[offset],
            target[offset + 1],
            target[offset + 2],
            target[offset + 3],
        ]
    };
    for scale in [1_u32, 2] {
        let (width, height) = (view[0] * 4 * scale, view[1] * 4 * scale);
        let map = map_of(&input, top_left, view, scale);
        let drawn =
            readback_map(width, height, CLEAR, Some(&map), None).expect("the readback works");
        for py in 0..height {
            for px in 0..width {
                // The centre of the pixel, in points: (p + 1/2) / scale; the map pixel is four points wide.
                let (mx, my) = (px / (4 * scale), py / (4 * scale));
                assert_eq!(
                    bgra_at(&drawn.window, width, px, py),
                    map_pixel(mx, my),
                    "scale {scale}: drawable pixel ({px}, {py}) is map pixel ({mx}, {my})"
                );
            }
        }
    }
    // A window of 18 x 10 pixels (scale 1) is 4.5 x 2.5 map pixels: the destination is clipped to the window and the source
    // trimmed in proportion, so every pixel still lies in the map pixel that contains it.
    let cropped = MetalMap::new(
        Arc::clone(&input),
        STEP,
        top_left,
        view,
        rect(0, 0, 18, 10),
        source(0.0, 0.0, 4.5, 2.5),
    )
    .expect("a valid map");
    let drawn = readback_map(24, 16, CLEAR, Some(&cropped), None).expect("the readback works");
    let clear = [
        byte(CLEAR[0] * 255.0),
        byte(CLEAR[1] * 255.0),
        byte(CLEAR[2] * 255.0),
        255,
    ];
    for py in 0..16 {
        for px in 0..24 {
            let expected = if px < 18 && py < 10 {
                map_pixel(px / 4, py / 4)
            } else {
                clear
            };
            assert_eq!(
                bgra_at(&drawn.window, 24, px, py),
                expected,
                "cropped: ({px}, {py})"
            );
        }
    }
}

/// The map is drawn between the clear and the legacy quad: a quad over part of the enlarged map hides it there, and the map shows
/// everywhere else.
pub(crate) fn readback_map_below_the_legacy_quad() {
    struct Solid(Vec<u8>);
    impl PixelSource for Solid {
        fn pixels(&self) -> &[u8] {
            &self.0
        }
    }
    let input = input_with(1);
    let view = [5, 3];
    let top_left = corner();
    let map = map_of(&input, top_left, view, 1);
    let picture: Arc<dyn PixelSource> = Arc::new(Solid([255, 255, 0, 255].repeat(4)));
    let quad = MetalQuad::new(
        picture,
        2,
        2,
        rect(4, 4, 12, 8),
        source(0.0, 0.0, 2.0, 2.0),
        MetalFilter::Nearest,
    )
    .expect("a valid quad");
    let drawn = readback_map(20, 12, CLEAR, Some(&map), Some(&quad)).expect("the readback works");
    let target = expected_target(top_left, view);
    for py in 0..12 {
        for px in 0..20 {
            let expected = if (4..12).contains(&px) && (4..8).contains(&py) {
                [255, 255, 0, 255]
            } else {
                let offset = usize::try_from(((py / 4) * view[0] + px / 4) * 4).expect("small");
                [
                    target[offset],
                    target[offset + 1],
                    target[offset + 2],
                    target[offset + 3],
                ]
            };
            assert_eq!(bgra_at(&drawn.window, 20, px, py), expected, "({px}, {py})");
        }
    }
}

/// Negative control: with no map the frame is exactly the frame without one, whatever else it draws.
pub(crate) fn readback_map_none_is_the_frame_without_a_map() {
    struct Solid(Vec<u8>);
    impl PixelSource for Solid {
        fn pixels(&self) -> &[u8] {
            &self.0
        }
    }
    let drawn = readback_map(16, 8, CLEAR, None, None).expect("the readback works");
    assert!(drawn.target.is_none());
    assert_eq!(
        drawn.window,
        readback_clear(16, 8, CLEAR).expect("the readback works"),
        "the clear alone"
    );
    let picture: Arc<dyn PixelSource> = Arc::new(Solid([9, 90, 190, 255, 1, 2, 3, 255].repeat(2)));
    let quad = MetalQuad::new(
        picture,
        2,
        2,
        rect(2, 1, 10, 7),
        source(0.0, 0.0, 2.0, 2.0),
        MetalFilter::Nearest,
    )
    .expect("a valid quad");
    let with_quad = readback_map(16, 8, CLEAR, None, Some(&quad)).expect("the readback works");
    assert_eq!(
        with_quad.window,
        readback_quad(16, 8, CLEAR, Some(&quad)).expect("the readback works"),
        "the scene-only result"
    );
}

/// What the lane's refusals are: a map the GPU would be handed in a shape it cannot read never reaches it.
pub(crate) fn readback_map_refusals() {
    let fixture = the_fixture();
    let grid: Arc<[u8]> = vec![0; 24 * 16 * 4].into();
    let rules = rules_of(fixture);
    let make = |origin: [i32; 2], size: [u32; 2], grid_b: &Arc<[u8]>, rules: &MetalMapRules| {
        MetalMapInput::new(
            1,
            origin,
            size,
            Arc::clone(&grid),
            Arc::clone(grid_b),
            rules,
        )
    };
    assert!(make(ORIGIN, CROP, &grid, &rules).is_ok());
    assert_eq!(
        make(ORIGIN, [0, 16], &grid, &rules).expect_err("refused"),
        MetalMapError::Size
    );
    assert_eq!(
        make(ORIGIN, [25, 16], &grid, &rules).expect_err("refused"),
        MetalMapError::GridLength {
            expected: 25 * 16 * 4,
            actual: 24 * 16 * 4
        }
    );
    let short: Arc<[u8]> = vec![0; 8].into();
    assert_eq!(
        make(ORIGIN, CROP, &short, &rules).expect_err("refused"),
        MetalMapError::GridLength {
            expected: 24 * 16 * 4,
            actual: 8
        }
    );
    // The crop must lie in the non-negative world and leave room for a map pixel past its far edge.
    for origin in [[-1, 0], [0, -1], [i32::MAX / 32_768, 0], [0, 65_500]] {
        assert_eq!(
            make(origin, CROP, &grid, &rules).expect_err("refused"),
            MetalMapError::Crop,
            "{origin:?}"
        );
    }
    // The rule table must be one the shader can read.
    let rules_error = |change: &dyn Fn(&mut MetalMapRules)| {
        let mut broken = rules.clone();
        change(&mut broken);
        match make(ORIGIN, CROP, &grid, &broken).expect_err("refused") {
            MetalMapError::Rules(reason) => reason,
            other => panic!("not a rules error: {other:?}"),
        }
    };
    assert!(rules_error(&|rules| rules.terrains.clear()).contains("0 terrain types"));
    assert!(
        rules_error(&|rules| rules.terrains = vec![rules.terrains[0]; 257]).contains("257 terrain")
    );
    assert!(rules_error(&|rules| rules.shallow_threshold = 0).contains("threshold"));
    assert!(rules_error(&|rules| rules.sea[3] = 254).contains("sea colour"));
    assert!(rules_error(&|rules| rules.river[3] = 0).contains("river colour"));
    assert!(rules_error(&|rules| rules.terrains[2].tone[3][3] = 0).contains("terrain 2"));
    assert!(rules_error(&|rules| rules.terrains[2].lit[0][3] = 0).contains("terrain 2"));
    assert!(rules_error(&|rules| rules.terrains[6].shadow[2][3] = 0).contains("terrain 6"));
    assert!(rules_error(&|rules| rules.ice[3] = 0).contains("ice colour"));
    assert!(rules_error(&|rules| rules.ice_second[3] = 0).contains("ice second colour"));
    assert!(rules_error(&|rules| rules.steps[5] = 0).contains("step 5"));
    // Water ignores the fields it does not read: a style with no opaque colours on the sea is not a fault.
    let mut sloppy = rules.clone();
    sloppy.terrains[0].tone[3] = [0; 4];
    assert!(make(ORIGIN, CROP, &grid, &sloppy).is_ok());
}

/// What the camera's refusals are: a step, a view, a destination or a source the pass cannot draw never reaches it.
pub(crate) fn readback_map_camera_refusals() {
    let input = input_with(1);
    let map = |step: u8,
               top_left: [i32; 2],
               view: [u32; 2],
               destination: DestinationRect,
               source: SourceRect| {
        MetalMap::new(
            Arc::clone(&input),
            step,
            top_left,
            view,
            destination,
            source,
        )
    };
    let whole = source(0.0, 0.0, 5.0, 3.0);
    assert!(map(STEP, [0, 0], [5, 3], rect(0, 0, 20, 12), whole).is_ok());
    assert_eq!(
        map(STEP, [0, 0], [0, 3], rect(0, 0, 20, 12), whole).expect_err("refused"),
        MetalMapError::Size
    );
    assert_eq!(
        map(76, [0, 0], [5, 3], rect(0, 0, 20, 12), whole).expect_err("refused"),
        MetalMapError::Step(76)
    );
    // A camera whose sample points would not fit 32 bits is refused; at the coarsest step a pixel is 6 cells.
    assert_eq!(
        map(
            0,
            [i32::MAX / 100_000, 0],
            [5, 3],
            rect(0, 0, 20, 12),
            whole
        )
        .expect_err("refused"),
        MetalMapError::Camera
    );
    assert_eq!(
        map(
            0,
            [0, i32::MIN / 100_000],
            [5, 3],
            rect(0, 0, 20, 12),
            whole
        )
        .expect_err("refused"),
        MetalMapError::Camera
    );
    assert_eq!(
        map(STEP, [0, 0], [5, 3], rect(0, 0, 0, 12), whole).expect_err("refused"),
        MetalMapError::Destination
    );
    for bad in [
        source(0.0, 0.0, 5.5, 3.0),
        source(-1.0, 0.0, 5.0, 3.0),
        source(2.0, 0.0, 2.0, 3.0),
        source(0.0, 0.0, f32::NAN, 3.0),
    ] {
        assert_eq!(
            map(STEP, [0, 0], [5, 3], rect(0, 0, 20, 12), bad).expect_err("refused"),
            MetalMapError::Source,
            "{bad:?}"
        );
    }
}
