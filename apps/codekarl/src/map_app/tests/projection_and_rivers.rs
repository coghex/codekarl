use super::*;

#[test]
fn expedition_projection_follows_camera_and_ui_scale() {
    let mut controller = expanded_controller();
    for step in [20, 60] {
        controller.camera.as_mut().unwrap().step = step;
        let camera = controller.camera.unwrap();
        let top = camera.top_left();
        let size = i64::from(STEP_SIZE[usize::from(step)]);
        let point = [
            (i64::from(top.x) + 10) * size,
            (i64::from(top.y) + 20) * size,
        ];
        controller.set_ui_units(None);
        assert_eq!(controller.project_ui(point), Some([40.0, 80.0]));
        controller.set_ui_units(Some(ck_render_2d::ui_scale::UnitMap {
            points: (400, 320),
            pixels: PixelSize {
                width: 800,
                height: 640,
            },
            k: 2,
        }));
        assert_eq!(controller.project_ui(point), Some([80.0, 160.0]));
    }
}

#[test]
fn the_rule_table_carries_each_terrains_ten_tones_and_the_ice_of_the_shipped_map() {
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/map/ireland");
    let loaded = ck_map::load_map(&directory).expect("Ireland's map loads");
    let rules = rules(&loaded, &[]);
    assert_eq!(rules.terrains.len(), loaded.terrain_types.len());
    for (rule, terrain) in rules.terrains.iter().zip(&loaded.terrain_types) {
        if let Some(index) = terrain.style_index {
            let style = loaded.data.terrains[usize::from(index)];
            // The ends of the ten tones are the data's four colours: the dark and full colours, the second tone at the top of the
            // shadow side and the lit-dark tone at the bottom of the lit side.
            assert_eq!(
                (rule.tone[0], rule.tone[3], rule.shadow[2], rule.lit[0]),
                (
                    rgba(style.dark),
                    rgba(style.solid),
                    rgba(style.second),
                    rgba(style.dark_lit)
                )
            );
            let shades = TerrainShades::of(&style);
            assert_eq!(rule.tone, shades.tone.map(rgba));
            assert_eq!(rule.shadow, shades.shadow.map(rgba));
            assert_eq!(rule.lit, shades.lit.map(rgba));
        }
    }
    // The shipped data: the ice colour is the old snow cap's, with its own second tone; the sea and rivers are as before.
    assert_eq!(rules.ice, [0xe8, 0xe9, 0xed, 255]);
    assert_ne!(rules.ice_second, rules.ice);
    assert_eq!(rules.river, rgba(loaded.data.river));
    // The lane accepts the shipped map's grid A: fertility ÷ 4 in G (255 for a glacier) and the strength + 128 in B.
    let input = MapInput::new(
        MAP_INPUT_GENERATION,
        [loaded.data.crop.origin.x, loaded.data.crop.origin.y],
        [loaded.data.crop.width, loaded.data.crop.height],
        flatten(&loaded.grid_a.pixels),
        flatten(&loaded.grid_b.pixels),
        rules,
    );
    assert!(input.is_ok(), "{:?}", input.err());
    assert!(
        loaded.grid_a.pixels.iter().any(|pixel| pixel[2] != 128),
        "the shipped map has hillsides"
    );
    assert!(
        loaded
            .grid_a
            .pixels
            .iter()
            .any(|pixel| pixel[1] > 0 && pixel[1] <= 250),
        "and fertility"
    );
}

#[test]
fn initial_step_is_the_coarsest_one_that_fits_the_whole_crop() {
    let crop = Crop {
        origin: ck_map::Cell { x: 100, y: 100 },
        width: 60,
        height: 40,
    };
    let view = ViewSize {
        width: 20,
        height: 20,
    };
    let step = initial_step(crop, view);
    assert!(
        i64::from(crop.width) * ck_map::FIXED_PER_CELL
            <= i64::from(view.width) * i64::from(STEP_SIZE[usize::from(step)])
    );
    if step > 0 {
        let coarser = step - 1;
        assert!(
            i64::from(crop.width) * ck_map::FIXED_PER_CELL
                > i64::from(view.width) * i64::from(STEP_SIZE[usize::from(coarser)])
                || i64::from(crop.height) * ck_map::FIXED_PER_CELL
                    > i64::from(view.height) * i64::from(STEP_SIZE[usize::from(coarser)])
        );
    }
}

#[test]
fn initial_view_uses_step_zero_and_centres_a_crop_that_cannot_fit() {
    let crop = Crop {
        origin: ck_map::Cell { x: 100, y: 200 },
        width: 2_000,
        height: 2_000,
    };
    let view = ViewSize {
        width: 20,
        height: 20,
    };

    let camera = initial_camera(crop, view).expect("initial camera is valid");

    assert_eq!(camera.step, 0);
    assert_eq!(
        camera.center,
        FixedPoint {
            x: i32::try_from(1_100 * ck_map::FIXED_PER_CELL).unwrap(),
            y: i32::try_from(1_200 * ck_map::FIXED_PER_CELL).unwrap(),
        }
    );
}

#[test]
fn zoom_step_clamps_at_both_limits() {
    let crop = Crop {
        origin: ck_map::Cell { x: 10, y: 10 },
        width: 2,
        height: 2,
    };
    let view = ViewSize {
        width: 8,
        height: 8,
    };
    let mut camera = Camera::new(
        0,
        FixedPoint {
            x: 10 * 32768,
            y: 10 * 32768,
        },
        view,
        crop,
    )
    .unwrap();
    assert!(!change_step(&mut camera, -1));
    camera.set_step(75);
    assert!(!change_step(&mut camera, 1));
}

#[test]
fn initial_camera_is_coarse_and_centred_on_the_loaded_crop() {
    let controller = controller(4, 20);
    let camera = controller.camera().expect("initial camera");
    assert_eq!(camera.center.x, 23883 * 32_768);
    assert_eq!(camera.center.y, 23883 * 32_768);
    assert_eq!(camera.step, initial_step(controller.crop, camera.view));
}

#[test]
fn format_two_controller_publishes_network_overlays_and_extended_palette() {
    let scenario = ck_map::fixture::location_scenario();
    let bridge = SceneBridge::new(ck_render_2d::Filter::Nearest);
    let mut controller = MapController::from_scenario(&scenario, bridge, 1, 20, 24)
        .expect("format-2 scenario loads into the map lane");
    controller
        .open(&WindowDesc {
            title: "format-2 map controller test".to_owned(),
            width: 400,
            height: 320,
            clear: [0.0; 3],
            ..WindowDesc::default()
        })
        .expect("initial format-2 camera is valid");
    assert_eq!(controller.layers, ck_sim::MapLayers::default());
    controller
        .set_layers(ck_sim::MapLayers {
            rivers: true,
            roads: false,
            expeditions: false,
        })
        .unwrap();
    let check_camera = |controller: &mut MapController, camera: Camera| {
        let snapshot = controller
            .snapshot(camera, controller.bridge.metrics_generation())
            .expect("format-2 snapshot composes overlays");
        let mut expected_rivers = PreparedRivers::for_map(&scenario.map);
        let expected_locations = PreparedLocations::new(
            scenario.locations.clone(),
            scenario.location_kinds.clone(),
            scenario.map.data.crop,
        )
        .select_view(camera.step, camera.top_left(), camera.view)
        .expect("expected location view")
        .into_iter()
        .map(|(xy, index)| [xy[0], xy[1], u32::from(index)])
        .collect::<Vec<_>>();
        let mut expected = expected_rivers
            .select_map_view(
                camera.step,
                camera.top_left(),
                camera.view,
                &expected_locations,
                scenario.location_kinds.overlay_palette().len(),
            )
            .expect("expected format-2 view");
        expected.lift_markers(&expected_locations, &scenario.location_kinds);
        assert_eq!(snapshot.rivers().as_ref(), expected.rivers.as_slice());
        assert_eq!(snapshot.locations().as_ref(), expected.indexed.as_slice());
        expected
    };

    let mut panned = at_step(&mut controller, 14);
    panned.pan(3, 2, controller.crop);
    controller.camera = Some(panned);
    check_camera(&mut controller, panned);

    let mut zoomed = panned;
    assert!(zoomed.set_step(15), "cross the tier-2 visibility step");
    controller.camera = Some(zoomed);
    let zoomed_draw = check_camera(&mut controller, zoomed);
    let lake_index = u32::try_from(scenario.location_kinds.overlay_palette().len()).unwrap();
    assert!(
        !zoomed_draw.rivers.is_empty()
            || zoomed_draw
                .indexed
                .iter()
                .any(|pixel| pixel[2] == lake_index),
        "the zoomed view contains visible network content"
    );

    let mut palette = scenario.location_kinds.overlay_palette();
    palette.push(scenario.map.data.lake);
    palette.extend(
        scenario
            .map
            .data
            .terrains
            .iter()
            .map(|terrain| terrain.solid),
    );
    let expected_palette: Vec<_> = palette.iter().map(|colour| rgba(*colour)).collect();
    assert_eq!(controller.overlay_palette, palette);
    assert_eq!(
        rules(&scenario.map, &controller.overlay_palette).overlay_palette,
        expected_palette
    );
}

#[test]
fn format_two_palette_overflow_is_refused_with_the_existing_message() {
    let mut scenario = ck_map::fixture::location_scenario();
    let location_colours = scenario.location_kinds.overlay_palette().len();
    let terrain_count = 256 - location_colours;
    let style = scenario.map.data.terrains[0];
    scenario.map.data.terrains.resize(terrain_count, style);
    let bridge = SceneBridge::new(ck_render_2d::Filter::Nearest);
    let Err(error) = MapController::from_scenario(&scenario, bridge, 1, 20, 24) else {
        panic!("257 overlay colours must be refused");
    };
    assert!(
        error.contains("overlay palette has more than 256 colours"),
        "{error}"
    );
}

#[test]
fn hidden_network_matches_locations_alone_at_multiple_cameras_and_roads_change_nothing() {
    let scenario = ck_map::fixture::location_scenario();
    let bridge = SceneBridge::new(ck_render_2d::Filter::Nearest);
    let mut controller = MapController::from_scenario(&scenario, bridge, 1, 20, 24).unwrap();
    controller
        .open(&WindowDesc {
            title: "layers".into(),
            width: 400,
            height: 320,
            clear: [0.0; 3],
            ..WindowDesc::default()
        })
        .unwrap();
    for step in [5, 14, 15, 45] {
        let camera = at_step(&mut controller, step);
        let expected = PreparedLocations::new(
            scenario.locations.clone(),
            scenario.location_kinds.clone(),
            scenario.map.data.crop,
        )
        .select_view(camera.step, camera.top_left(), camera.view)
        .unwrap()
        .into_iter()
        .map(|(xy, index)| [xy[0], xy[1], u32::from(index)])
        .collect::<Vec<_>>();
        let mut previous = None;
        for rivers in [false, true] {
            for roads in [false, true] {
                controller.layers = ck_sim::MapLayers {
                    rivers,
                    roads,
                    expeditions: false,
                };
                let snapshot = controller
                    .snapshot(camera, controller.bridge.metrics_generation())
                    .unwrap();
                if !rivers {
                    assert!(snapshot.rivers().is_empty());
                    assert_eq!(snapshot.locations().as_ref(), expected.as_slice());
                }
                let image = (snapshot.rivers().to_vec(), snapshot.locations().to_vec());
                if roads {
                    assert_eq!(previous.take().unwrap(), image);
                } else {
                    previous = Some(image);
                }
            }
        }
    }
}

#[test]
fn layer_change_republishes_the_same_camera_without_rivers() {
    let (mut controller, _bridge, sink) = river_test_controller();
    let before = controller.camera().unwrap();
    assert!(!sink.latest().map.unwrap().camera.rivers().is_empty());
    controller.set_layers(ck_sim::MapLayers::default()).unwrap();
    let hidden = sink.latest().map.unwrap();
    assert!(hidden.camera.rivers().is_empty());
    assert_eq!(controller.camera().unwrap(), before);
    controller
        .set_layers(ck_sim::MapLayers {
            rivers: true,
            roads: true,
            expeditions: false,
        })
        .unwrap();
    assert!(!sink.latest().map.unwrap().camera.rivers().is_empty());
}

#[test]
fn river_selection_reuses_step_coverage_and_publishes_visible_pixels() {
    let (mut controller, _bridge, sink) = river_test_controller();
    assert_eq!(
        controller.rivers.preparations, 1,
        "opening prepares its step"
    );

    let initial = controller.camera().expect("opened camera");
    let initial_frame = sink.latest();
    let initial_map = initial_frame.map.expect("map frame is published");
    assert_eq!(
        initial_map.camera.rivers().as_ref(),
        [expected_center_river(initial)],
        "the camera snapshot carries the expected river pixel in view coordinates"
    );

    assert!(
        controller
            .update(&update(
                &[(PAN_RIGHT, true, true)],
                Duration::from_millis(16)
            ))
            .expect("pan publishes")
    );
    assert_eq!(controller.rivers.preparations, 1, "panning reuses coverage");

    at_step(&mut controller, 10);
    assert!(
        controller
            .update(&update(&[(ZOOM_IN, true, true)], Duration::from_millis(16)))
            .expect("step change publishes")
    );
    assert_eq!(
        controller.rivers.preparations, 2,
        "the new step prepares once"
    );

    let second_read = controller.camera().expect("camera remains open");
    controller
        .publish_for_generation(second_read, controller.bridge.metrics_generation())
        .expect("second read at the new step publishes");
    assert_eq!(
        controller.rivers.preparations, 2,
        "a second read at the new step reuses the prepared coverage"
    );
    let current = controller.camera().expect("camera remains open");
    let published = sink.latest().map.expect("map frame is published");
    assert_eq!(
        published.camera.rivers().as_ref(),
        [expected_center_river(current)]
    );
}

#[test]
fn each_pan_direction_moves_the_configured_map_pixels() {
    for (name, dx, dy) in [
        (PAN_LEFT, -1, 0),
        (PAN_RIGHT, 1, 0),
        (PAN_UP, 0, -1),
        (PAN_DOWN, 0, 1),
    ] {
        let mut controller = controller(3, 20);
        let before = at_step(&mut controller, 75);
        assert!(
            controller
                .update(&update(&[(name, true, true)], Duration::from_millis(16)))
                .expect("pan publishes")
        );
        let after = controller.camera().expect("camera remains open");
        let pixels = i64::from(STEP_SIZE[75]) * 3;
        assert_eq!(
            i64::from(after.center.x) - i64::from(before.center.x),
            i64::from(dx) * pixels
        );
        assert_eq!(
            i64::from(after.center.y) - i64::from(before.center.y),
            i64::from(dy) * pixels
        );
    }
}

#[test]
fn manual_generation_changes_for_pan_and_zoom_but_not_go_to() {
    let mut map = controller(3, 20);
    let camera = at_step(&mut map, 40);
    let initial = map.manual_generation();
    map.go_to(camera.center, false).unwrap();
    assert_eq!(map.manual_generation(), initial);
    map.update(&update(&[(PAN_RIGHT, true, false)], Duration::ZERO))
        .unwrap();
    let after_pan = map.manual_generation();
    assert_ne!(after_pan, initial);
    map.update(&update(&[(ZOOM_IN, true, true)], Duration::ZERO))
        .unwrap();
    assert_ne!(map.manual_generation(), after_pan);
}

#[test]
fn changed_controls_take_effect_on_the_next_input_tick() {
    let mut pan = controller(1, 20);
    let before = at_step(&mut pan, 75);
    pan.set_controls(5, 20, 24);
    pan.update(&update(&[(PAN_RIGHT, true, false)], Duration::ZERO))
        .expect("updated pan publishes");
    let after = pan.camera().expect("camera remains open");
    assert_eq!(
        i64::from(after.center.x) - i64::from(before.center.x),
        i64::from(STEP_SIZE[75]) * 5
    );

    let mut zoom = controller(4, 20);
    at_step(&mut zoom, 10);
    zoom.set_controls(4, 1, 24);
    zoom.update(&update(&[(ZOOM_IN, true, false)], Duration::from_secs(1)))
        .expect("updated zoom publishes");
    assert_eq!(zoom.camera().expect("camera remains open").step, 11);

    let mut scroll = expanded_controller();
    let before = scroll.camera().expect("camera remains open").step;
    scroll.set_controls(4, 20, 1);
    scroll
        .update(&pointer_update(
            vec![PointerEvent::Scroll {
                position: PointerPosition {
                    x: 160 * 256,
                    y: 120 * 256,
                },
                amount: 256,
                unit: ScrollUnit::Points,
            }],
            Some(PointerPosition {
                x: 160 * 256,
                y: 120 * 256,
            }),
            false,
            false,
        ))
        .expect("updated scroll publishes");
    assert_eq!(
        scroll.camera().expect("camera remains open").step,
        before + 1
    );
}
