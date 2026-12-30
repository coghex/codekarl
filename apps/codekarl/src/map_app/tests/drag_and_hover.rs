use super::*;

#[test]
fn fullscreen_in_rectangle_keeps_map_press_and_hover_at_one_x_and_two_x() {
    for pixels_per_point in [1, 2] {
        let mut click = hover_controller();
        click.camera.as_mut().expect("camera is open").set_step(46);
        let marker = hover_pointer(&mut click);
        let mut click_tick = pointer_update_in_view(
            400,
            320,
            vec![PointerEvent::Down(marker), PointerEvent::Up(marker)],
            Some(marker),
            false,
            false,
        );
        click_tick.mode = ck_window::WindowMode::Fullscreen;
        click_tick.metrics.pixels = PixelSize {
            width: 400 * pixels_per_point,
            height: 320 * pixels_per_point,
        };
        assert!(pointer_in_view(marker, click_tick.metrics.points));
        click
            .update(&click_tick)
            .expect("fullscreen marker press is valid");
        assert_eq!(
            click
                .selection()
                .as_ref()
                .map(|selection| selection.id.as_str()),
            Some("fixture-town"),
            "the in-rectangle press selects at {pixels_per_point}x"
        );

        let mut hover = hover_controller();
        hover.camera.as_mut().expect("camera is open").set_step(46);
        let marker = hover_pointer(&mut hover);
        let mut hover_tick =
            pointer_update_in_view(400, 320, Vec::new(), Some(marker), false, false);
        hover_tick.mode = ck_window::WindowMode::Fullscreen;
        hover_tick.metrics.pixels = PixelSize {
            width: 400 * pixels_per_point,
            height: 320 * pixels_per_point,
        };
        assert!(pointer_in_view(marker, hover_tick.metrics.points));
        hover
            .update(&hover_tick)
            .expect("fullscreen marker hover is valid");
        assert_eq!(
            hover.hover().as_ref().map(|hover| hover.id.as_str()),
            Some("fixture-town"),
            "the in-rectangle hover reaches the map at {pixels_per_point}x"
        );
    }
}

#[test]
fn a_marker_hover_carries_the_name_the_place_name_choice_shows() {
    let mut controller = window_case_hover_controller();
    controller
        .camera
        .as_mut()
        .expect("windowed camera is open")
        .set_step(15);
    let names = crate::place_names::PlaceNameSetting::default();
    controller.set_place_names(names.clone());
    controller.location_names.rows[0].2 = Some("English Town".to_owned());
    let marker = PointerPosition {
        x: 200 * 256,
        y: 120 * 256,
    };
    let hovered = |controller: &mut MapController| {
        hover_at(
            &mut controller.markers,
            &controller.location_names,
            controller.camera.expect("windowed camera is open"),
            marker,
        )
        .expect("the marker is hovered")
    };
    let english = hovered(&mut controller);
    assert_eq!(english.name, "English Town");
    assert_eq!(english.id, "fixture_town", "the id never changes");
    // The same controller, after the choice changed: no restart and no update of the map.
    names.set(crate::place_names::LOCAL);
    let local = hovered(&mut controller);
    assert_eq!(local.name, "Fixture Town");
    assert_eq!(local.id, "fixture_town");
}

#[test]
fn windowed_view_keeps_center_map_hover_and_click_hits() {
    let mut controller = window_case_hover_controller();
    controller
        .camera
        .as_mut()
        .expect("windowed camera is open")
        .set_step(15);
    let marker = PointerPosition {
        x: 200 * 256,
        y: 120 * 256,
    };
    assert_eq!(
        hover_at(
            &mut controller.markers,
            &controller.location_names,
            controller.camera.expect("windowed camera is open"),
            marker,
        )
        .as_ref()
        .map(|hover| hover.id.as_str()),
        Some("fixture_town"),
        "the windowed fixture marker is hittable at the center of its 400x240 view"
    );

    controller
        .update(&pointer_update_in_view(
            400,
            240,
            vec![PointerEvent::Move(marker)],
            Some(marker),
            false,
            false,
        ))
        .expect("windowed map hover is valid");
    assert_eq!(
        controller.hover().as_ref().map(|hover| hover.id.as_str()),
        Some("fixture_town")
    );

    controller
        .update(&pointer_update_in_view(
            400,
            240,
            vec![PointerEvent::Down(marker), PointerEvent::Up(marker)],
            Some(marker),
            false,
            false,
        ))
        .expect("windowed map click is valid");
    assert_eq!(
        controller
            .selection()
            .as_ref()
            .map(|selection| selection.id.as_str()),
        Some("fixture_town")
    );
}

#[test]
fn windowed_map_hits_survive_missing_points_with_a_two_x_drawable() {
    let mut controller = window_case_hover_controller();
    controller
        .camera
        .as_mut()
        .expect("windowed camera is open")
        .set_step(15);
    let marker = PointerPosition {
        x: 200 * 256,
        y: 120 * 256,
    };

    let mut hover = pointer_update(vec![PointerEvent::Move(marker)], Some(marker), false, false);
    hover.metrics.points = (0, 0);
    hover.metrics.pixels = PixelSize {
        width: 800,
        height: 480,
    };
    controller
        .update(&hover)
        .expect("a missing windowed points report is harmless");
    assert_eq!(
        controller.hover().as_ref().map(|hover| hover.id.as_str()),
        Some("fixture_town")
    );

    let mut click = pointer_update(
        vec![PointerEvent::Down(marker), PointerEvent::Up(marker)],
        Some(marker),
        false,
        false,
    );
    click.metrics.points = (0, 0);
    click.metrics.pixels = PixelSize {
        width: 800,
        height: 480,
    };
    controller
        .update(&click)
        .expect("a missing windowed points report is harmless");
    assert_eq!(
        controller
            .selection()
            .as_ref()
            .map(|selection| selection.id.as_str()),
        Some("fixture_town")
    );
}

#[test]
fn an_ownership_end_drops_the_old_drag_without_panning_on_later_ticks() {
    let mut controller = expanded_controller();
    let before = controller.camera().expect("initial camera");
    let anchor = PointerPosition {
        x: 40 * 256,
        y: 40 * 256,
    };
    let moved = PointerPosition {
        x: 48 * 256,
        y: 40 * 256,
    };
    let mut active = pointer_update(vec![], Some(moved), true, false);
    active.input.pointer_events.clear();
    controller
        .update_routed(
            &active,
            &[
                RoutedMapEvent::Pointer(PointerEvent::Down(anchor)),
                RoutedMapEvent::Pointer(PointerEvent::Move(moved)),
            ],
            None,
            true,
            false,
        )
        .expect("map gesture pans before ownership changes");
    let after_map_gesture = controller.camera().expect("camera after map drag");
    assert_ne!(after_map_gesture, before);

    let ended = pointer_update(Vec::new(), None, false, false);
    controller
        .update_routed(&ended, &[RoutedMapEvent::EndDrag], None, true, false)
        .expect("ending ownership does not pan");
    let later = pointer_update(Vec::new(), Some(moved), true, false);
    controller
        .update_routed(&later, &[], None, true, false)
        .expect("later UI-owned movement does not reach map");
    assert_eq!(controller.camera(), Some(after_map_gesture));
}

#[test]
fn drag_keeps_fractional_remainders_and_returns_exactly_to_its_anchor() {
    let mut controller = expanded_controller();
    let before = at_step(&mut controller, 74);
    let anchor = PointerPosition {
        x: 40 * 256,
        y: 40 * 256,
    };
    controller
        .update(&pointer_update(
            vec![PointerEvent::Down(anchor)],
            Some(anchor),
            true,
            false,
        ))
        .expect("drag starts at its anchor");
    for x in [41, 42, 43, 44] {
        controller
            .update(&pointer_update(
                vec![PointerEvent::Move(PointerPosition {
                    x: x * 256,
                    y: anchor.y,
                })],
                Some(PointerPosition {
                    x: x * 256,
                    y: anchor.y,
                }),
                true,
                false,
            ))
            .expect("small drag move succeeds");
    }
    let moved = controller.camera().expect("moved camera");
    let pixel = i64::from(STEP_SIZE[usize::from(before.step)]);
    assert_eq!(
        i64::from(moved.center.x) - i64::from(before.center.x),
        -pixel
    );
    controller
        .update(&pointer_update(
            vec![PointerEvent::Move(anchor), PointerEvent::Up(anchor)],
            Some(anchor),
            false,
            false,
        ))
        .expect("drag back to anchor succeeds");
    assert_eq!(controller.camera(), Some(before));
}

#[test]
fn several_moves_before_the_first_update_keep_the_down_anchor() {
    let mut controller = expanded_controller();
    let before = at_step(&mut controller, 74);
    let anchor = PointerPosition {
        x: 40 * 256,
        y: 40 * 256,
    };
    let final_position = PointerPosition {
        x: 52 * 256,
        y: 40 * 256,
    };
    controller
        .update(&pointer_update(
            vec![
                PointerEvent::Down(anchor),
                PointerEvent::Move(PointerPosition {
                    x: 43 * 256,
                    y: anchor.y,
                }),
                PointerEvent::Move(PointerPosition {
                    x: 47 * 256,
                    y: anchor.y,
                }),
                PointerEvent::Move(final_position),
                PointerEvent::Up(final_position),
            ],
            Some(final_position),
            false,
            false,
        ))
        .expect("whole gesture succeeds");
    let after = controller.camera().expect("camera remains open");
    assert_eq!(
        after.center.x,
        before.center.x - 3 * STEP_SIZE[usize::from(before.step)]
    );
}

#[test]
fn cursor_world_pixel_stays_fixed_at_steps_zero_fifteen_forty_and_seventy_four() {
    let mut controller = expanded_controller_with(401, 321, 24);
    for step in [0, 15, 40, 74] {
        for cursor in [
            PointerPosition {
                x: 160 * 256,
                y: 120 * 256,
            },
            PointerPosition {
                x: 200 * 256,
                y: 160 * 256,
            },
            PointerPosition {
                x: 240 * 256,
                y: 200 * 256,
            },
        ] {
            let before = at_step(&mut controller, step);
            let world = world_pixel_under(before, cursor);
            controller
                .update(&pointer_update_in_view(
                    401,
                    321,
                    vec![PointerEvent::Scroll {
                        position: cursor,
                        amount: 256,
                        unit: ScrollUnit::Lines,
                    }],
                    Some(cursor),
                    false,
                    false,
                ))
                .expect("anchored zoom succeeds");
            let after = controller.camera().expect("camera remains open");
            assert_eq!(after.step, step + 1);
            let new_size = i64::from(STEP_SIZE[usize::from(after.step)]);
            let cursor_x = i64::from(cursor.x).div_euclid(4 * 256);
            let cursor_y = i64::from(cursor.y).div_euclid(4 * 256);
            let top_left = after.top_left();
            assert_eq!(
                i64::from(top_left.x) + cursor_x,
                world.0.div_euclid(new_size),
                "step={step}, cursor={cursor:?}, x"
            );
            assert_eq!(
                i64::from(top_left.y) + cursor_y,
                world.1.div_euclid(new_size),
                "step={step}, cursor={cursor:?}, y"
            );
        }
    }
}

#[test]
fn precise_scroll_uses_the_default_and_configured_point_thresholds() {
    for threshold in [24, 40] {
        let mut controller = expanded_controller_with(400, 320, threshold);
        let before = controller.camera().expect("initial camera");
        let cursor = PointerPosition {
            x: 160 * 256,
            y: 120 * 256,
        };
        assert!(
            controller
                .update(&pointer_update(
                    vec![PointerEvent::Scroll {
                        position: cursor,
                        amount: i32::try_from(threshold * 256).expect("point threshold fits"),
                        unit: ScrollUnit::Points,
                    }],
                    Some(cursor),
                    false,
                    false,
                ))
                .expect("precise scroll publishes")
        );
        assert_eq!(
            controller.camera().expect("camera remains open").step,
            before.step + 1
        );
    }
}

#[test]
fn scroll_uses_its_position_when_a_later_move_shares_the_snapshot() {
    let mut controller = expanded_controller_with(401, 321, 24);
    let before = at_step(&mut controller, 40);
    let anchor = PointerPosition {
        x: 160 * 256,
        y: 120 * 256,
    };
    let later = PointerPosition {
        x: 300 * 256,
        y: 220 * 256,
    };
    let world = world_pixel_under(before, anchor);

    controller
        .update(&pointer_update_in_view(
            401,
            321,
            vec![
                PointerEvent::Scroll {
                    position: anchor,
                    amount: 256,
                    unit: ScrollUnit::Lines,
                },
                PointerEvent::Move(later),
            ],
            Some(later),
            false,
            false,
        ))
        .expect("scroll and later motion share one update");

    let after = controller.camera().expect("camera remains open");
    assert_eq!(after.step, before.step + 1);
    let new_size = i64::from(STEP_SIZE[usize::from(after.step)]);
    let cursor_x = i64::from(anchor.x).div_euclid(4 * 256);
    let cursor_y = i64::from(anchor.y).div_euclid(4 * 256);
    let top_left = after.top_left();
    assert_eq!(
        i64::from(top_left.x) + cursor_x,
        world.0.div_euclid(new_size)
    );
    assert_eq!(
        i64::from(top_left.y) + cursor_y,
        world.1.div_euclid(new_size)
    );
}

#[test]
fn known_drag_overflow_catches_up_and_lost_down_does_not_start_a_drag() {
    let mut known = expanded_controller();
    let before = at_step(&mut known, 74);
    let anchor = PointerPosition {
        x: 40 * 256,
        y: 40 * 256,
    };
    let first = PointerPosition {
        x: 44 * 256,
        y: anchor.y,
    };
    known
        .update(&pointer_update(
            vec![PointerEvent::Down(anchor), PointerEvent::Move(first)],
            Some(first),
            true,
            false,
        ))
        .expect("initial drag moves");
    let latest = PointerPosition {
        x: 52 * 256,
        y: anchor.y,
    };
    known
        .update(&pointer_update(Vec::new(), Some(latest), false, true))
        .expect("overflow catches up and releases");
    let after = known.camera().expect("camera remains open");
    assert_eq!(
        after.center.x,
        before.center.x - 3 * STEP_SIZE[usize::from(before.step)]
    );

    let mut lost = expanded_controller();
    let before = at_step(&mut lost, 74);
    assert!(
        !lost
            .update(&pointer_update(Vec::new(), Some(latest), true, true))
            .expect("overflow without a known Down is ignored")
    );
    assert_eq!(lost.camera(), Some(before));
}
