use std::sync::Arc;

use ck_gpu_vulkan::{
    DestinationRect, SourceRect, VulkanFilter, VulkanMap, VulkanMapError, VulkanMapInput,
    VulkanMapRules, VulkanQuad, load_loader, readback_map, readback_quad,
};
use ck_map::fixture;

use super::{
    Bytes, CLEAR, CROP, ORIGIN, STEP, assert_log_clean, at, bgra_at, clear_rgba, corner, destroy,
    expected_target, input_of, input_with, map_at, map_of, rect, rules_of, source, the_fixture,
    validated_with,
};

/// Negative control: with one rule table entry deliberately wrong (pasture's second tone another colour) the readback changes in
/// exactly the pixels that show that tone, and in no other.
#[test]
fn a_wrong_rule_table_entry_changes_exactly_the_pixels_it_colours() {
    let (_loader, instance, log) = rig!();
    let fixture = the_fixture();
    let wrong = fixture.with_other_pasture_second_tone();
    let input = input_of(&wrong, 1);
    let second = fixture.terrains[2].style.second.0;
    let mut changed = 0;
    for scenario in fixture::Fixture::scenarios() {
        let map = map_at(&input, scenario.step, scenario.top_left, scenario.view, 1);
        let drawn = readback_map(
            &instance,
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
                want == second,
                "{}: pixel {index} (reference {want:?}, drawn {got:?})",
                scenario.name
            );
            changed += usize::from(got != want);
        }
    }
    assert!(changed > 0, "the wrong entry changed something");
    assert_log_clean(&log);
    destroy(instance);
    assert_log_clean(&log);
}

/// A view that is not the crop's shape (5 x 3 over 7 x 5), one larger than the crop and a one-pixel view read the same cells.
#[test]
fn views_of_other_shapes_read_the_same_cells() {
    let (_loader, instance, log) = rig!();
    let input = input_with(1);
    for view in [[1, 1], [5, 3], [9, 7], [7, 5], [2, 9]] {
        let top_left = at(-1, -1);
        let map = map_of(&input, top_left, view, 1);
        let drawn = readback_map(&instance, view[0] * 4, view[1] * 4, CLEAR, Some(&map), None)
            .expect("the readback works");
        assert_eq!(
            drawn.target.expect("a map target"),
            expected_target(top_left, view),
            "view {view:?}"
        );
    }
    assert_log_clean(&log);
    destroy(instance);
    assert_log_clean(&log);
}

/// The enlarged map: at scales 1 and 2 every drawable pixel equals the map pixel whose point rectangle contains its centre. A window
/// smaller than `view x 4` points crops the partial right and bottom map pixel, never stretches it.
#[test]
fn the_enlarged_map_is_the_map_pixel_whose_point_rectangle_holds_each_pixels_centre() {
    let (_loader, instance, log) = rig!();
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
        let drawn = readback_map(&instance, width, height, CLEAR, Some(&map), None)
            .expect("the readback works");
        for py in 0..height {
            for px in 0..width {
                let (mx, my) = (px / (4 * scale), py / (4 * scale));
                assert_eq!(
                    bgra_at(&drawn.window, width, px, py),
                    map_pixel(mx, my),
                    "scale {scale}: drawable pixel ({px}, {py}) is map pixel ({mx}, {my})"
                );
            }
        }
    }
    // A window of 18 x 10 pixels (scale 1) is 4.5 x 2.5 map pixels: the destination is clipped and the source trimmed in proportion.
    let cropped = VulkanMap::new(
        Arc::clone(&input),
        STEP,
        top_left,
        view,
        rect(0, 0, 18, 10),
        source(0.0, 0.0, 4.5, 2.5),
    )
    .expect("a valid map");
    let drawn =
        readback_map(&instance, 24, 16, CLEAR, Some(&cropped), None).expect("the readback works");
    let clear = clear_rgba(CLEAR);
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
    assert_log_clean(&log);
    destroy(instance);
    assert_log_clean(&log);
}

/// The map is drawn between the clear and the legacy quad: a quad over part of the enlarged map hides it there.
#[test]
fn the_map_is_below_the_legacy_quad() {
    let (_loader, instance, log) = rig!();
    let input = input_with(1);
    let view = [5, 3];
    let top_left = corner();
    let map = map_of(&input, top_left, view, 1);
    let picture = Arc::new(Bytes([255, 255, 0, 255].repeat(4)));
    let quad = VulkanQuad::new(
        picture,
        2,
        2,
        rect(4, 4, 12, 8),
        source(0.0, 0.0, 2.0, 2.0),
        VulkanFilter::Nearest,
    )
    .expect("a valid quad");
    let drawn = readback_map(&instance, 20, 12, CLEAR, Some(&map), Some(&quad))
        .expect("the readback works");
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
    assert_log_clean(&log);
    destroy(instance);
    assert_log_clean(&log);
}

/// Negative control: with no map the frame is exactly the frame without one, whatever else it draws.
#[test]
fn with_no_map_the_frame_is_the_scene_only_result() {
    let (_loader, instance, log) = rig!();
    let drawn = readback_map(&instance, 16, 8, CLEAR, None, None).expect("the readback works");
    assert!(drawn.target.is_none());
    assert_eq!(
        drawn.window,
        readback_quad(&instance, 16, 8, CLEAR, None).expect("the readback works"),
        "the clear alone"
    );
    let picture = Arc::new(Bytes([9, 90, 190, 255, 1, 2, 3, 255].repeat(2)));
    let quad = VulkanQuad::new(
        picture,
        2,
        2,
        rect(2, 1, 10, 7),
        source(0.0, 0.0, 2.0, 2.0),
        VulkanFilter::Nearest,
    )
    .expect("a valid quad");
    let with_quad =
        readback_map(&instance, 16, 8, CLEAR, None, Some(&quad)).expect("the readback works");
    assert_eq!(
        with_quad.window,
        readback_quad(&instance, 16, 8, CLEAR, Some(&quad)).expect("the readback works"),
        "the scene-only result"
    );
    assert_log_clean(&log);
    assert_eq!(instance.retained_readbacks(), 0);
    destroy(instance);
    assert_log_clean(&log);
}

/// A map the GPU would be handed in a shape it cannot read never reaches it.
#[test]
fn the_types_refuse_what_the_gpu_cannot_read() {
    let fixture = the_fixture();
    let grid: Arc<[u8]> = vec![0; 24 * 16 * 4].into();
    let rules = rules_of(fixture);
    let make = |origin: [i32; 2], size: [u32; 2], grid_b: &Arc<[u8]>, rules: &VulkanMapRules| {
        VulkanMapInput::new(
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
        VulkanMapError::Size
    );
    assert_eq!(
        make(ORIGIN, [25, 16], &grid, &rules).expect_err("refused"),
        VulkanMapError::GridLength {
            expected: 25 * 16 * 4,
            actual: 24 * 16 * 4
        }
    );
    let short: Arc<[u8]> = vec![0; 8].into();
    assert_eq!(
        make(ORIGIN, CROP, &short, &rules).expect_err("refused"),
        VulkanMapError::GridLength {
            expected: 24 * 16 * 4,
            actual: 8
        }
    );
    // The crop must lie in the non-negative world and leave room for a map pixel past its far edge.
    for origin in [[-1, 0], [0, -1], [i32::MAX / 32_768, 0], [0, 65_500]] {
        assert_eq!(
            make(origin, CROP, &grid, &rules).expect_err("refused"),
            VulkanMapError::Crop,
            "{origin:?}"
        );
    }
    // The rule table must be one the shader can read.
    let rules_error = |change: &dyn Fn(&mut VulkanMapRules)| {
        let mut broken = rules.clone();
        change(&mut broken);
        match make(ORIGIN, CROP, &grid, &broken).expect_err("refused") {
            VulkanMapError::Rules(reason) => reason,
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
    assert!(rules_error(&|rules| rules.terrains[2].solid[3] = 0).contains("terrain 2"));
    assert!(rules_error(&|rules| rules.terrains[2].mix_percent = 101).contains("101 percent"));
    assert!(rules_error(&|rules| rules.terrains[2].relief = [10, 10]).contains("must rise"));
    assert!(rules_error(&|rules| rules.terrains[2].relief = [-11_001, 5]).contains("out of range"));
    assert!(rules_error(&|rules| rules.terrains[6].cap_heights = [900, 500]).contains("must rise"));
    assert!(rules_error(&|rules| rules.terrains[6].cap[3] = 0).contains("terrain 6"));
    assert!(rules_error(&|rules| rules.steps[5] = 0).contains("step 5"));
    // Water ignores the fields it does not read: an unusable style on the sea is not a fault.
    let mut sloppy = rules.clone();
    sloppy.terrains[0].relief = [9, 1];
    assert!(make(ORIGIN, CROP, &grid, &sloppy).is_ok());
}

/// A step, a view, a destination or a source the pass cannot draw never reaches it.
#[test]
fn the_camera_types_refuse_what_the_pass_cannot_draw() {
    let input = input_with(1);
    let map = |step: u8,
               top_left: [i32; 2],
               view: [u32; 2],
               destination: DestinationRect,
               source: SourceRect| {
        VulkanMap::new(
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
        VulkanMapError::Size
    );
    assert_eq!(
        map(76, [0, 0], [5, 3], rect(0, 0, 20, 12), whole).expect_err("refused"),
        VulkanMapError::Step(76)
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
        VulkanMapError::Camera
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
        VulkanMapError::Camera
    );
    assert_eq!(
        map(STEP, [0, 0], [5, 3], rect(0, 0, 0, 12), whole).expect_err("refused"),
        VulkanMapError::Destination
    );
    for bad in [
        source(0.0, 0.0, 5.5, 3.0),
        source(-1.0, 0.0, 5.0, 3.0),
        source(2.0, 0.0, 2.0, 3.0),
        source(0.0, 0.0, f32::NAN, 3.0),
    ] {
        assert_eq!(
            map(STEP, [0, 0], [5, 3], rect(0, 0, 20, 12), bad).expect_err("refused"),
            VulkanMapError::Source,
            "{bad:?}"
        );
    }
}
