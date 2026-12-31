//! Map input layout, rule tables, crops, cameras, locations, and point-to-pixel placement tests.

use super::*;

#[test]
fn an_input_is_checked_against_the_packed_layout_and_names_the_first_problem() {
    let ok =
        |a: Vec<u8>, b: Vec<u8>, rules: MapRules| MapInput::new(1, [0, 0], [2, 1], a, b, rules);
    let a = grid(2, 1, [1, 1, 128, 255]);
    let b = grid(2, 1, [0, 0, 0, 255]);
    assert!(ok(a.clone(), b.clone(), rules(3)).is_ok());

    // The sizes.
    let size =
        |width, height| MapInput::new(1, [0, 0], [width, height], Vec::new(), Vec::new(), rules(1));
    for (width, height) in [(0, 1), (1, 0), (SIDE_MAX + 1, 1), (1, SIDE_MAX + 1)] {
        assert_eq!(
            size(width, height).expect_err("refused"),
            MapError::Size {
                what: "crop",
                width,
                height
            }
        );
    }
    // The lengths.
    assert_eq!(
        ok(vec![0; 4], b.clone(), rules(3)).expect_err("refused"),
        MapError::GridLength {
            grid: 'A',
            expected: 8,
            actual: 4
        }
    );
    assert_eq!(
        ok(a.clone(), vec![0; 9], rules(3)).expect_err("refused"),
        MapError::GridLength {
            grid: 'B',
            expected: 8,
            actual: 9
        }
    );
    // Grid A: alpha, G (fertility / 4 up to 250, or 255 for a glacier), B (a strength + 128: 113 to 143), a terrain index the rules lack
    // (cell (1, 0) is the second one).
    for (cell, problem) in [
        ([1, 1, 128, 254], "alpha is not 255"),
        (
            [1, 251, 128, 255],
            "G is neither fertility / 4 (0 to 250) nor the glacier marker 255",
        ),
        (
            [1, 254, 128, 255],
            "G is neither fertility / 4 (0 to 250) nor the glacier marker 255",
        ),
        (
            [1, 1, 0, 255],
            "B is not a hillside strength + 128 (113 to 143)",
        ),
        (
            [1, 1, 112, 255],
            "B is not a hillside strength + 128 (113 to 143)",
        ),
        (
            [1, 1, 144, 255],
            "B is not a hillside strength + 128 (113 to 143)",
        ),
    ] {
        let mut bad = a.clone();
        bad[4..8].copy_from_slice(&cell);
        assert_eq!(
            ok(bad, b.clone(), rules(3)).expect_err("refused"),
            MapError::GridCell {
                grid: 'A',
                x: 1,
                y: 0,
                problem
            }
        );
    }
    let mut bad = a.clone();
    bad[0] = 3;
    assert_eq!(
        ok(bad, b.clone(), rules(3)).expect_err("refused"),
        MapError::TerrainIndex {
            x: 0,
            y: 0,
            index: 3,
            terrains: 3
        }
    );
    // Grid B: alpha and B (its G carries the low byte of the elevation, so every value is allowed).
    for (cell, problem) in [
        ([0, 0, 0, 0], "alpha is not 255"),
        ([0, 0, 1, 255], "B is not zero"),
    ] {
        let mut bad = b.clone();
        bad[0..4].copy_from_slice(&cell);
        assert_eq!(
            ok(a.clone(), bad, rules(3)).expect_err("refused"),
            MapError::GridCell {
                grid: 'B',
                x: 0,
                y: 0,
                problem
            }
        );
    }
    let mut free = b;
    free[0..4].copy_from_slice(&[255, 255, 0, 255]);
    assert!(ok(a, free, rules(3)).is_ok());
}

#[test]
fn a_rule_table_is_checked_and_names_the_first_problem() {
    let ok =
        |a: Vec<u8>, b: Vec<u8>, rules: MapRules| MapInput::new(1, [0, 0], [2, 1], a, b, rules);
    let a = grid(2, 1, [1, 1, 128, 255]);
    let b = grid(2, 1, [0, 0, 0, 255]);
    // The rule table: its length, and each entry's own rules.
    let problem = |change: &dyn Fn(&mut MapRules)| {
        let mut broken = rules(3);
        change(&mut broken);
        ok(a.clone(), b.clone(), broken).expect_err("refused")
    };
    let table = |problem| MapError::Rules {
        terrain: None,
        problem,
    };
    let terrain = |terrain, problem| MapError::Rules {
        terrain: Some(terrain),
        problem,
    };
    assert_eq!(
        problem(&|rules| rules.terrains.clear()),
        table("it needs from 1 to 256 terrain types")
    );
    assert_eq!(
        problem(&|rules| rules.terrains = vec![land(); TERRAIN_MAX + 1]),
        table("it needs from 1 to 256 terrain types")
    );
    assert!(ok(a.clone(), b.clone(), rules(TERRAIN_MAX)).is_ok());
    assert_eq!(
        problem(&|rules| rules.shallow_threshold = 0),
        table("the shallow-sea threshold must be at least 1")
    );
    for (change, what) in [
        (
            (&|rules: &mut MapRules| rules.sea[3] = 254) as &dyn Fn(&mut MapRules),
            "the sea colour is not opaque",
        ),
        (
            &|rules| rules.shallow_sea[3] = 0,
            "the shallow-sea colour is not opaque",
        ),
        (&|rules| rules.lake[3] = 1, "the lake colour is not opaque"),
        (
            &|rules| rules.river[3] = 200,
            "the river colour is not opaque",
        ),
        (
            &|rules| rules.steps[STEP_COUNT - 1] = 0,
            "a step size must be from 1 to 2^24 - 1",
        ),
        (
            &|rules| rules.steps[3] = 1 << 24,
            "a step size must be from 1 to 2^24 - 1",
        ),
    ] {
        assert_eq!(problem(change), table(what));
    }
    assert_eq!(
        problem(&|rules| rules.terrains[1].shadow[2][3] = 200),
        terrain(1, "a land colour is not opaque")
    );
    assert_eq!(
        problem(&|rules| rules.terrains[0].lit[0][3] = 0),
        terrain(0, "a land colour is not opaque")
    );
    assert_eq!(
        problem(&|rules| rules.ice[3] = 254),
        table("the ice colour is not opaque")
    );
    assert_eq!(
        problem(&|rules| rules.ice_second[3] = 0),
        table("the ice second tone is not opaque")
    );
}

#[test]
fn the_rules_a_kind_reads_and_the_crop_are_checked() {
    let ok =
        |a: Vec<u8>, b: Vec<u8>, rules: MapRules| MapInput::new(1, [0, 0], [2, 1], a, b, rules);
    let a = grid(2, 1, [1, 1, 128, 255]);
    let b = grid(2, 1, [0, 0, 0, 255]);
    let problem = |change: &dyn Fn(&mut MapRules)| {
        let mut broken = rules(3);
        change(&mut broken);
        ok(a.clone(), b.clone(), broken).expect_err("refused")
    };
    let terrain = |terrain, problem| MapError::Rules {
        terrain: Some(terrain),
        problem,
    };
    // A mountain's tones are read like ordinary land's; water ignores them.
    assert_eq!(
        problem(&|rules| {
            rules.terrains[1].kind = MapTerrainKind::Mountain;
            rules.terrains[1].tone[1][3] = 0;
        }),
        terrain(1, "a land colour is not opaque")
    );
    let mut sloppy = rules(3);
    sloppy.terrains[1].kind = MapTerrainKind::Sea;
    sloppy.terrains[1].tone[3][3] = 0;
    assert!(ok(a.clone(), b.clone(), sloppy).is_ok());
    // The crop must lie in the non-negative world and leave room past its far edge.
    for (origin, size) in [
        ([-1, 0], [2, 1]),
        ([0, -1], [2, 1]),
        ([i32::MAX / 32_768, 0], [2, 1]),
    ] {
        assert_eq!(
            MapInput::new(1, origin, size, a.clone(), b.clone(), rules(3)).expect_err("refused"),
            MapError::Crop { origin, size }
        );
    }
}

#[test]
fn a_camera_is_checked_and_its_rivers_are_bounded_by_the_view() {
    assert!(MapCamera::new(0, [0, 0], [3, 2], vec![[2, 1]], 1).is_ok());
    assert!(MapCamera::new(75, [0, 0], [3, 2], Vec::new(), 1).is_ok());
    assert_eq!(
        MapCamera::new(76, [0, 0], [3, 2], Vec::new(), 1).expect_err("refused"),
        MapError::Step { step: 76 }
    );
    assert_eq!(
        MapCamera::new(0, [0, 0], [0, 2], Vec::new(), 1).expect_err("refused"),
        MapError::Size {
            what: "view",
            width: 0,
            height: 2
        }
    );
    assert_eq!(
        MapCamera::new(0, [0, 0], [3, 2], vec![[0, 0]; 7], 1).expect_err("refused"),
        MapError::TooManyRivers { limit: 6, count: 7 }
    );
    assert_eq!(
        MapCamera::new(0, [0, 0], [3, 2], vec![[0, 0], [3, 0]], 1).expect_err("refused"),
        MapError::RiverOutsideView {
            position: 1,
            x: 3,
            y: 0
        }
    );
    let held = MapCamera::new(33, [-7, 9], [3, 2], Vec::new(), 4).unwrap();
    assert_eq!(
        (
            held.step(),
            held.top_left(),
            held.view(),
            held.metrics_generation()
        ),
        (33, [-7, 9], [3, 2], 4)
    );
}

#[test]
fn location_snapshots_are_bounded_checked_and_use_the_input_palette() {
    assert!(
        MapCamera::new_with_locations(46, [10, -4], [3, 2], vec![[0, 0]], vec![[2, 1, 1]], 2, 7,)
            .is_ok()
    );
    assert_eq!(
        MapCamera::new_with_locations(0, [0, 0], [3, 2], vec![], vec![[0, 0, 0]; 7], 1, 1)
            .expect_err("too many location pixels refused"),
        MapError::TooManyLocations { limit: 6, count: 7 }
    );
    assert_eq!(
        MapCamera::new_with_locations(0, [0, 0], [3, 2], vec![], vec![[3, 0, 0]], 1, 1)
            .expect_err("out of view refused"),
        MapError::LocationOutsideView {
            position: 0,
            x: 3,
            y: 0
        }
    );
    assert_eq!(
        MapCamera::new_with_locations(0, [0, 0], [3, 2], vec![], vec![[1, 1, 1]], 1, 1)
            .expect_err("missing palette index refused"),
        MapError::LocationPaletteIndex {
            position: 0,
            index: 1,
            colours: 1
        }
    );

    let mut map_rules = rules(3);
    map_rules.overlay_palette = vec![[20, 30, 40, 255], [50, 60, 70, 255]];
    let map_input = MapInput::new(
        9,
        [100, 200],
        [2, 1],
        grid(2, 1, [1, 1, 128, 255]),
        grid(2, 1, [0, 0, 0, 255]),
        map_rules,
    )
    .expect("palette is part of a validated map input");
    assert_eq!(
        map_input.rules().overlay_palette,
        [[20, 30, 40, 255], [50, 60, 70, 255]]
    );
}

#[test]
fn the_enlarged_map_is_view_times_four_points_through_the_points_to_pixels_rule() {
    // Scale 1: a pixel per point, four per map pixel.
    let at_one = place_map([3, 2], &metrics((100, 60), pixels(100, 60))).expect("placed");
    assert_eq!(
        at_one.destination,
        PixelRect {
            left: 0,
            top: 0,
            right: 12,
            bottom: 8
        }
    );
    assert_eq!(
        at_one.source,
        SourceRect {
            left: 0.0,
            top: 0.0,
            right: 3.0,
            bottom: 2.0
        }
    );
    // Scale 2: eight drawable pixels per map pixel.
    let at_two = place_map([3, 2], &metrics((100, 60), pixels(200, 120))).expect("placed");
    assert_eq!(
        at_two.destination,
        PixelRect {
            left: 0,
            top: 0,
            right: 24,
            bottom: 16
        }
    );
    assert_eq!((at_two.source.right, at_two.source.bottom), (3.0, 2.0));
    // A window of 10 x 6 points shows two and a half map pixels across and one and a half down: the partial pixel is cropped, not
    // stretched, so the destination is clipped and the source trimmed in proportion.
    let cropped = place_map([3, 2], &metrics((10, 6), pixels(10, 6))).expect("placed");
    assert_eq!(
        cropped.destination,
        PixelRect {
            left: 0,
            top: 0,
            right: 10,
            bottom: 6
        }
    );
    assert_eq!((cropped.source.right, cropped.source.bottom), (2.5, 1.5));
    // A fractional scale rounds each edge from its position in points.
    let fractional = place_map([3, 2], &metrics((100, 60), pixels(150, 90))).expect("placed");
    assert_eq!(
        fractional.destination,
        PixelRect {
            left: 0,
            top: 0,
            right: 18,
            bottom: 12
        }
    );
    // A drawable with no pixels shows nothing.
    assert!(place_map([3, 2], &metrics((100, 60), pixels(0, 0))).is_none());
}
