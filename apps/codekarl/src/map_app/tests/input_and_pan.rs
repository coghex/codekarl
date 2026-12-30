use super::*;

#[test]
fn settings_set_and_reset_change_all_map_controls_on_the_next_tick() {
    let dir = crate::testing::Dir::new();
    let config_path = dir.0.join("config.toml");
    std::fs::write(
        &config_path,
        "[map]\ndirectory = 'fixture'\npan_pixels_per_frame = 2\nzoom_steps_per_second = 3\nscroll_points_per_step = 2\n",
    )
    .expect("write config");
    let config = crate::config::load(&config_path).expect("load config and settings");
    let mut map = controller_with_controls(
        config.map_settings.pan_pixels_per_frame,
        config.map_settings.zoom_steps_per_second,
        config.map_settings.scroll_points_per_step,
    );
    at_step(&mut map, 30);
    let shared = shared(map);
    let runtime = crate::settings::Runtime::new(&config, Some(Arc::clone(&shared)))
        .expect("settings runtime with a map");
    let map_for_tick = Arc::clone(&shared);
    let map_tick = Extension::new("map_test").function(
        "tick",
        Arc::new(move |args| {
            let Some(Some(ConfigValue::String(control))) = args.first() else {
                return Err("map_test.tick: expected a control name".to_owned());
            };
            let mut map = lock(&map_for_tick);
            match control.as_str() {
                "pan" => {
                    at_step(&mut map, 75);
                }
                "zoom" => {
                    at_step(&mut map, 10);
                }
                "scroll" => {
                    at_step(&mut map, 30);
                }
                _ => return Err(format!("map_test.tick: unknown control `{control}`")),
            }
            let before = map.camera().ok_or("map_test.tick: no camera")?;
            let input = match control.as_str() {
                "pan" => update(&[(PAN_RIGHT, true, false)], Duration::ZERO),
                "zoom" => update(&[(ZOOM_IN, true, false)], Duration::from_secs(1)),
                "scroll" => pointer_update(
                    vec![PointerEvent::Scroll {
                        position: PointerPosition {
                            x: 160 * 256,
                            y: 120 * 256,
                        },
                        amount: 512,
                        unit: ScrollUnit::Points,
                    }],
                    Some(PointerPosition {
                        x: 160 * 256,
                        y: 120 * 256,
                    }),
                    false,
                    false,
                ),
                _ => unreachable!("control was validated above"),
            };
            map.update(&input)?;
            let after = map
                .camera()
                .ok_or("map_test.tick: no camera after update")?;
            let amount = if control == "pan" {
                (i64::from(after.center.x) - i64::from(before.center.x))
                    / i64::from(STEP_SIZE[usize::from(before.step)])
            } else {
                i64::from(after.step) - i64::from(before.step)
            };
            Ok(vec![ConfigValue::Integer(amount)])
        }),
    );
    let script = r#"
settings.set("map.pan_pixels_per_frame", 7)
local pan_set = map_test.tick("pan")
assert(pan_set == 7, "set pan used " .. tostring(pan_set))
settings.set("map.zoom_steps_per_second", 5)
local zoom_set = map_test.tick("zoom")
assert(zoom_set == 5, "set zoom used " .. tostring(zoom_set))
settings.set("map.scroll_points_per_step", 1)
local scroll_set = map_test.tick("scroll")
assert(scroll_set == 2, "set scroll used " .. tostring(scroll_set))
settings.reset("map")
local pan_reset = map_test.tick("pan")
assert(pan_reset == 2, "reset pan used " .. tostring(pan_reset))
local zoom_reset = map_test.tick("zoom")
assert(zoom_reset == 3, "reset zoom used " .. tostring(zoom_reset))
local scroll_reset = map_test.tick("scroll")
assert(scroll_reset == 1, "reset scroll used " .. tostring(scroll_reset))
"#;
    let _harness = crate::testing::Harness::new(
        script,
        crate::testing::Extras {
            extensions: vec![runtime.extension(), map_tick],
            ..Default::default()
        },
    );
}

#[test]
fn zoom_press_and_repeat_keep_the_exact_centre() {
    let mut controller = controller(4, 20);
    let before = at_step(&mut controller, 10);
    assert!(
        controller
            .update(&update(&[(ZOOM_IN, true, true)], Duration::from_millis(16)))
            .expect("zoom press publishes")
    );
    let pressed = controller.camera().expect("camera remains open");
    assert_eq!(pressed.step, 11);
    assert_eq!(pressed.center, before.center);
    assert!(
        controller
            .update(&update(
                &[(ZOOM_IN, true, false)],
                Duration::from_millis(100)
            ))
            .expect("held zoom publishes")
    );
    let repeated = controller.camera().expect("camera remains open");
    assert_eq!(
        repeated.step, 13,
        "20 steps per second repeats twice in 100 ms"
    );
    assert_eq!(repeated.center, before.center);
}

#[test]
fn zoom_limits_and_crop_edges_are_clamped() {
    let mut controller = controller(32, 20);
    at_step(&mut controller, 0);
    assert!(
        !controller
            .update(&update(&[(ZOOM_OUT, true, true)], Duration::ZERO))
            .expect("clamped zoom is harmless")
    );
    at_step(&mut controller, 75);
    assert!(
        !controller
            .update(&update(&[(ZOOM_IN, true, true)], Duration::ZERO))
            .expect("clamped zoom is harmless")
    );

    let crop = controller.crop;
    controller
        .update(&update(&[(PAN_LEFT, true, true)], Duration::ZERO))
        .expect("pan is valid");
    let edge = controller.camera().expect("camera remains open");
    assert_eq!(edge.center.x, crop.origin.x * 32_768);
    controller
        .update(&update(&[(PAN_LEFT, true, false)], Duration::ZERO))
        .expect("repeated edge pan is valid");
    assert_eq!(
        controller.camera().expect("camera remains open").center.x,
        edge.center.x
    );
}

#[test]
fn drag_replays_a_complete_gesture_and_applies_exact_whole_pixel_deltas() {
    let mut controller = expanded_controller();
    let before = controller.camera().expect("initial camera");
    let anchor = PointerPosition {
        x: 40 * 256,
        y: 40 * 256,
    };
    let end = PointerPosition {
        x: 46 * 256,
        y: 31 * 256,
    };
    assert!(
        !controller
            .update(&pointer_update(
                vec![
                    PointerEvent::ButtonDown {
                        button: ck_window::PointerButton::Middle,
                        position: anchor,
                    },
                    PointerEvent::ButtonUp {
                        button: ck_window::PointerButton::Right,
                        position: end,
                    },
                ],
                Some(end),
                false,
                false,
            ))
            .expect("non-left buttons are ignored by the map"),
        "non-left button edges do not begin, move, end or select a map gesture"
    );
    assert_eq!(controller.camera(), Some(before));
    assert_eq!(controller.selection(), None);
    assert!(
        controller
            .update(&pointer_update(
                vec![
                    PointerEvent::Down(anchor),
                    PointerEvent::Move(end),
                    PointerEvent::Up(end)
                ],
                Some(end),
                false,
                false,
            ))
            .expect("complete drag publishes")
    );
    let after = controller.camera().expect("camera remains open");
    let pixel = i64::from(STEP_SIZE[usize::from(before.step)]);
    assert_eq!(
        i64::from(after.center.x) - i64::from(before.center.x),
        -pixel
    );
    assert_eq!(
        i64::from(after.center.y) - i64::from(before.center.y),
        2 * pixel
    );
    assert!(
        !controller
            .update(&pointer_update(Vec::new(), Some(end), false, false))
            .expect("consumed pointer is idle")
    );
}

#[test]
fn only_a_retained_map_click_selects_a_marker_and_each_selection_advances_seq() {
    let mut controller = hover_controller();
    let marker = hover_pointer(&mut controller);
    for seq in [1, 2] {
        controller
            .update(&pointer_update(
                vec![PointerEvent::Down(marker), PointerEvent::Up(marker)],
                Some(marker),
                false,
                false,
            ))
            .expect("marker click is accepted");
        assert_eq!(
            controller.selection(),
            Some(Selection {
                seq,
                id: "fixture-town".to_owned(),
                name: "Fixture Town".to_owned(),
                kind: "test".to_owned(),
                size: 1,
                abandoned: false,
            })
        );
    }
}

#[test]
fn a_map_gesture_that_crosses_a_pixel_is_never_a_click_even_when_it_returns() {
    let mut controller = hover_controller();
    let marker = hover_pointer(&mut controller);
    let moved = PointerPosition {
        x: marker.x + 4 * 256,
        y: marker.y,
    };
    controller
        .update(&pointer_update(
            vec![
                PointerEvent::Down(marker),
                PointerEvent::Move(moved),
                PointerEvent::Move(marker),
                PointerEvent::Up(marker),
            ],
            Some(marker),
            false,
            false,
        ))
        .expect("out and back gesture is valid");
    assert_eq!(controller.selection(), None);
}

#[test]
fn a_leftward_or_upward_gesture_pans_only_after_four_whole_points() {
    for (dx, dy, pixels) in [(4 * 256 - 1, 4 * 256 - 1, 0), (4 * 256, 0, 1)] {
        let mut controller = hover_controller();
        let before = controller.camera().expect("opened camera");
        let marker = hover_pointer(&mut controller);
        // One map pixel inside the marker's corner, so both releases are still on the marker.
        let start = PointerPosition {
            x: marker.x + 4 * 256,
            y: marker.y + 4 * 256,
        };
        let end = PointerPosition {
            x: start.x - dx,
            y: start.y - dy,
        };
        controller
            .update(&pointer_update(
                vec![
                    PointerEvent::Down(start),
                    PointerEvent::Move(end),
                    PointerEvent::Up(end),
                ],
                Some(end),
                false,
                false,
            ))
            .expect("gesture is valid");
        let mut expected = before;
        expected.center.x += pixels * STEP_SIZE[usize::from(before.step)];
        assert_eq!(controller.camera(), Some(expected));
        assert_eq!(controller.selection().is_some(), pixels == 0);
    }
}

#[test]
fn empty_reset_replaced_up_and_crop_clamped_gestures_do_not_select() {
    assert_empty_map_click_does_not_select();

    let mut reset = hover_controller();
    let marker = hover_pointer(&mut reset);
    reset
        .update(&pointer_update(
            vec![PointerEvent::Down(marker)],
            Some(marker),
            true,
            false,
        ))
        .expect("map gesture starts");
    // CK-207 routes a reset as an ownership-aware EndDrag before replaying any later input.
    reset.end_drag();
    reset
        .update(&pointer_update(
            vec![PointerEvent::Up(marker)],
            Some(marker),
            false,
            false,
        ))
        .expect("late up after reset is harmless");
    assert_eq!(reset.selection(), None, "reset makes the click ineligible");

    let mut replaced = hover_controller();
    let marker = hover_pointer(&mut replaced);
    replaced
        .update(&pointer_update(
            vec![PointerEvent::Down(marker)],
            Some(marker),
            true,
            false,
        ))
        .expect("old gesture starts");
    replaced.end_drag(); // CK-207's lost-Up ownership end before the replacement Down.
    replaced
        .update(&pointer_update(
            vec![PointerEvent::Down(marker)],
            Some(marker),
            true,
            false,
        ))
        .expect("replacement Down starts a distinct gesture");
    assert_eq!(
        replaced.selection(),
        None,
        "a Down cannot complete a lost-Up gesture"
    );

    let mut clamped = hover_controller();
    assert_crop_clamped_drag_does_not_select(&mut clamped);
}

#[test]
fn empty_click_signal_uses_the_map_gesture_rule() {
    let mut map = hover_controller();
    let a = PointerPosition { x: 0, y: 0 };
    let b = PointerPosition { x: 8 * 256, y: 0 };
    map.update(&pointer_update(
        vec![
            PointerEvent::Down(a),
            PointerEvent::Move(b),
            PointerEvent::Up(b),
        ],
        Some(b),
        false,
        false,
    ))
    .unwrap();
    assert_eq!(map.take_empty_clicks(), vec![false]);
    map.update(&pointer_update(
        vec![PointerEvent::Down(a), PointerEvent::Up(a)],
        Some(a),
        false,
        false,
    ))
    .unwrap();
    assert_eq!(map.take_empty_clicks(), vec![true]);
    let marker = hover_pointer(&mut map);
    map.update(&pointer_update(
        vec![PointerEvent::Down(marker), PointerEvent::Up(marker)],
        Some(marker),
        false,
        false,
    ))
    .unwrap();
    assert_eq!(map.take_empty_clicks(), vec![false]);
}

#[test]
fn raw_overflow_disqualifies_the_whole_map_gesture_including_an_up_tick() {
    let mut controller = hover_controller();
    let marker = hover_pointer(&mut controller);
    controller
        .update(&pointer_update(
            vec![PointerEvent::Down(marker)],
            Some(marker),
            true,
            false,
        ))
        .expect("map gesture starts");
    controller
        .update(&pointer_update(
            vec![PointerEvent::Up(marker)],
            Some(marker),
            false,
            true,
        ))
        .expect("overflow tick ends gesture without selecting");
    assert_eq!(controller.selection(), None);

    controller
        .update(&pointer_update(
            vec![PointerEvent::Down(marker), PointerEvent::Up(marker)],
            Some(marker),
            false,
            true,
        ))
        .expect("same tick loss is conservative");
    assert_eq!(controller.selection(), None);
}

#[test]
fn a_marker_is_not_selectable_before_the_prepared_hit_step() {
    let mut controller = hover_controller();
    let marker_at_step_46 = hover_pointer(&mut controller);
    let initial = controller.camera.expect("opened camera");
    controller.camera = Some(
        Camera::new(14, initial.center, initial.view, controller.crop)
            .expect("step 14 fixture camera is valid"),
    );
    controller
        .update(&pointer_update(
            vec![
                PointerEvent::Down(marker_at_step_46),
                PointerEvent::Up(marker_at_step_46),
            ],
            Some(marker_at_step_46),
            false,
            false,
        ))
        .expect("pre-marker click is valid");
    assert_eq!(controller.selection(), None);
}

#[test]
fn fullscreen_bars_do_not_select_or_start_a_map_drag() {
    fn place_marker_just_left_of_view(controller: &mut MapController) -> PointerPosition {
        let marker = hover_pointer(controller);
        let mut camera = controller.camera.expect("camera is open");
        let map_x = marker.x.div_euclid(4 * 256);
        let shift = map_x.saturating_add(1);
        camera.pan(shift, 0, controller.crop);
        controller.camera = Some(camera);
        PointerPosition { x: -1, y: marker.y }
    }

    let mut click = hover_controller();
    let outside = place_marker_just_left_of_view(&mut click);
    assert!(
        hover_at(
            &mut click.markers,
            &click.location_names,
            click.camera.expect("camera is open"),
            outside,
        )
        .is_some(),
        "the fixture marker sits under the bar position in map coordinates"
    );
    let mut click_update = pointer_update_in_view(
        400,
        320,
        vec![PointerEvent::Down(outside), PointerEvent::Up(outside)],
        Some(outside),
        false,
        false,
    );
    click_update.mode = ck_window::WindowMode::Fullscreen;
    click.update(&click_update).expect("bar click is valid");
    assert_eq!(
        click.selection(),
        None,
        "a bar click cannot select a hidden marker"
    );

    let mut drag = hover_controller();
    let outside = place_marker_just_left_of_view(&mut drag);
    let before = drag.camera();
    let moved = PointerPosition {
        x: outside.x - 4 * 256,
        y: outside.y,
    };
    let mut drag_update = pointer_update_in_view(
        400,
        320,
        vec![
            PointerEvent::Down(outside),
            PointerEvent::Move(moved),
            PointerEvent::Up(moved),
        ],
        Some(moved),
        false,
        false,
    );
    drag_update.mode = ck_window::WindowMode::Fullscreen;
    drag.update(&drag_update).expect("bar drag is valid");
    assert_eq!(
        drag.camera(),
        before,
        "a drag from a bar cannot pan the map"
    );
}
