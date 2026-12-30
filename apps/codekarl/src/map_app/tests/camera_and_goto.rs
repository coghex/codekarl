use super::*;

#[test]
fn scroll_zoom_clamps_at_steps_zero_and_seventy_five() {
    let cursor = PointerPosition {
        x: 160 * 256,
        y: 120 * 256,
    };
    let mut low = expanded_controller();
    at_step(&mut low, 0);
    assert!(
        !low.update(&pointer_update(
            vec![PointerEvent::Scroll {
                position: cursor,
                amount: -256,
                unit: ScrollUnit::Lines,
            }],
            Some(cursor),
            false,
            false
        ))
        .expect("low clamp is harmless")
    );
    assert_eq!(low.camera().expect("camera remains open").step, 0);

    let mut high = expanded_controller();
    at_step(&mut high, 75);
    assert!(
        !high
            .update(&pointer_update(
                vec![PointerEvent::Scroll {
                    position: cursor,
                    amount: 256,
                    unit: ScrollUnit::Lines,
                }],
                Some(cursor),
                false,
                false
            ))
            .expect("high clamp is harmless")
    );
    assert_eq!(high.camera().expect("camera remains open").step, 75);
}

#[test]
fn pointer_scroll_is_applied_before_keyboard_zoom_and_overlap_totals_two_steps() {
    let mut controller = expanded_controller();
    let before = at_step(&mut controller, 40);
    let cursor = PointerPosition {
        x: 180 * 256,
        y: 140 * 256,
    };
    let mut expected = before;
    zoom_at(&mut expected, 1, cursor, controller.crop);
    change_step(&mut expected, 1);
    let mut combined = pointer_update(
        vec![PointerEvent::Scroll {
            position: cursor,
            amount: 256,
            unit: ScrollUnit::Lines,
        }],
        Some(cursor),
        false,
        false,
    );
    combined.input.actions.push(ActionSnapshot {
        name: ZOOM_IN.to_owned(),
        held: true,
        pressed: true,
        released: false,
    });
    controller
        .update(&combined)
        .expect("ordered pointer and key zoom");
    assert_eq!(controller.camera(), Some(expected));

    let mut overlap = expanded_controller();
    let start = at_step(&mut overlap, 40);
    let scroll = PointerEvent::Scroll {
        position: cursor,
        amount: 256,
        unit: ScrollUnit::Lines,
    };
    let first_update = pointer_update(vec![scroll], Some(cursor), false, false);
    overlap
        .update(&first_update)
        .expect("first overlapped scroll");
    let second_update = pointer_update(vec![scroll], Some(cursor), false, false);
    overlap
        .update(&second_update)
        .expect("second overlapped scroll");
    assert_eq!(
        overlap.camera().expect("camera remains open").step,
        start.step + 2
    );
}

#[test]
fn scroll_accumulates_fractional_lines_and_zoom_steps_at_each_event_position() {
    let mut controller = expanded_controller();
    let before = controller.camera().expect("initial camera");
    let cursor = PointerPosition {
        x: 100 * 256,
        y: 80 * 256,
    };
    assert!(
        !controller
            .update(&pointer_update(
                vec![PointerEvent::Scroll {
                    position: cursor,
                    amount: 128,
                    unit: ScrollUnit::Lines
                },],
                Some(cursor),
                false,
                false
            ))
            .expect("fractional scroll is retained")
    );
    assert!(
        controller
            .update(&pointer_update(
                vec![PointerEvent::Scroll {
                    position: cursor,
                    amount: 128,
                    unit: ScrollUnit::Lines
                },],
                Some(cursor),
                false,
                false
            ))
            .expect("one line zooms")
    );
    assert_eq!(
        controller.camera().expect("camera remains open").step,
        before.step + 1
    );
    assert!(
        !controller
            .update(&pointer_update(
                vec![
                    PointerEvent::Scroll {
                        position: cursor,
                        amount: 128,
                        unit: ScrollUnit::Lines
                    },
                    PointerEvent::Scroll {
                        position: cursor,
                        amount: -128,
                        unit: ScrollUnit::Lines
                    },
                ],
                Some(cursor),
                false,
                false
            ))
            .expect("reversal clears line remainder")
    );
}

#[test]
fn an_idle_update_does_not_publish_or_change_the_camera() {
    let mut controller = controller(4, 20);
    let before = controller.camera().expect("initial camera");
    assert!(
        !controller
            .update(&update(&[], Duration::from_millis(16)))
            .expect("idle update succeeds")
    );
    assert_eq!(controller.camera(), Some(before));
}

#[test]
fn hover_tracks_marker_box_and_ends_on_reset_drag_or_outside_pointer() {
    let mut controller = hover_controller();
    let pointer = hover_pointer(&mut controller);
    controller
        .update(&pointer_update(Vec::new(), Some(pointer), false, false))
        .expect("hover update");
    let first = controller.hover().expect("marker is hovered");
    assert_eq!(
        (first.id.as_str(), first.name.as_str()),
        ("fixture-town", "Fixture Town")
    );
    assert_eq!(first.location_index, 0);
    assert!(first.right > first.left);

    controller
        .update(&pointer_update(Vec::new(), Some(pointer), false, false))
        .expect("unchanged cursor update");
    assert_eq!(controller.hover(), Some(first.clone()));

    let mut pan = update(&[(PAN_RIGHT, true, false)], Duration::ZERO);
    pan.input.pointer_position = Some(pointer);
    controller.update(&pan).expect("pan under cursor");
    let moved = controller.hover().expect("marker remains under cursor");
    assert_ne!(moved.left, first.left, "the tooltip box follows the camera");

    let mut reset = pointer_update(Vec::new(), Some(pointer), false, false);
    reset.input.reset = true;
    controller.update(&reset).expect("focus reset");
    assert_eq!(controller.hover(), None);

    controller
        .update(&pointer_update(Vec::new(), Some(pointer), false, false))
        .expect("hover again");
    controller
        .update(&pointer_update(Vec::new(), Some(pointer), true, false))
        .expect("held left button");
    assert_eq!(controller.hover(), None);

    let outside = PointerPosition {
        x: 401 * 256,
        y: 10 * 256,
    };
    controller
        .update(&pointer_update(Vec::new(), Some(outside), false, false))
        .expect("outside pointer");
    assert_eq!(controller.hover(), None);
}

#[test]
fn hover_box_is_in_window_points_at_two_steps_and_camera_positions() {
    let mut controller = hover_controller();
    let pointer = hover_pointer(&mut controller);
    controller
        .update(&pointer_update(Vec::new(), Some(pointer), false, false))
        .expect("step 46 hover");
    let at_center = controller.hover().expect("marker is hovered");
    assert_eq!(
        (at_center.left, at_center.right, at_center.y),
        (192, 208, 160)
    );

    let crop = controller.crop;
    let step = 15_u8;
    let pixel = i64::from(STEP_SIZE[usize::from(step)]);
    let center = FixedPoint {
        x: i32::try_from(
            i64::from(crop.origin.x + 100) * ck_map::FIXED_PER_CELL
                + ck_map::FIXED_PER_CELL / 2
                + pixel * 5,
        )
        .expect("offset center fits"),
        y: i32::try_from(
            i64::from(crop.origin.y + 80) * ck_map::FIXED_PER_CELL + ck_map::FIXED_PER_CELL / 2
                - pixel * 3,
        )
        .expect("offset center fits"),
    };
    controller.camera = Some(
        Camera::new(step, center, ViewSize::from_points(400, 320), crop)
            .expect("offset camera is valid"),
    );
    let pointer = hover_pointer(&mut controller);
    controller
        .update(&pointer_update(Vec::new(), Some(pointer), false, false))
        .expect("step 15 hover");
    let offset = controller.hover().expect("marker is hovered at step 15");
    assert_eq!((offset.left, offset.right, offset.y), (172, 188, 172));

    let mut odd_controller = hover_controller_with_glyph(vec![
        vec!['.', '#', '.'],
        vec!['#', 'd', '#'],
        vec!['.', '#', '.'],
    ]);
    let pointer = hover_pointer(&mut odd_controller);
    odd_controller
        .update(&pointer_update(Vec::new(), Some(pointer), false, false))
        .expect("step 46 odd-glyph hover");
    let odd_at_center = odd_controller.hover().expect("odd marker is hovered");
    assert_eq!(
        (odd_at_center.left, odd_at_center.right, odd_at_center.y),
        (192, 212, 162)
    );

    let crop = odd_controller.crop;
    let step = 15_u8;
    let pixel = i64::from(STEP_SIZE[usize::from(step)]);
    let center = FixedPoint {
        x: i32::try_from(
            i64::from(crop.origin.x + 100) * ck_map::FIXED_PER_CELL
                + ck_map::FIXED_PER_CELL / 2
                + pixel * 5,
        )
        .expect("odd offset center fits"),
        y: i32::try_from(
            i64::from(crop.origin.y + 80) * ck_map::FIXED_PER_CELL + ck_map::FIXED_PER_CELL / 2
                - pixel * 3,
        )
        .expect("odd offset center fits"),
    };
    odd_controller.camera = Some(
        Camera::new(step, center, ViewSize::from_points(400, 320), crop)
            .expect("odd offset camera is valid"),
    );
    let pointer = hover_pointer(&mut odd_controller);
    odd_controller
        .update(&pointer_update(Vec::new(), Some(pointer), false, false))
        .expect("step 15 odd-glyph hover");
    let odd_offset = odd_controller
        .hover()
        .expect("odd marker is hovered at step 15");
    assert_eq!(
        (odd_offset.left, odd_offset.right, odd_offset.y),
        (172, 192, 174)
    );
}

#[test]
fn a_window_opened_in_pixels_gives_the_map_the_resolved_points_view() {
    // 1600x900 pixels at 2 pixels a point resolve to 800x450 points; the map's initial camera is the one a points open of
    // 800x450 gives (not square, so a width taken for a height would show).
    let resolved = WindowDesc {
        title: "pixels".to_owned(),
        unit: ck_window::SizeUnit::Pixels,
        width: 1600,
        height: 900,
        resizable: true,
        ..WindowDesc::default()
    }
    .resolve(&ck_window::ScreenSnapshot {
        backing: 2.0,
        screen_points: (4000, 3000),
        visible_points: (4000, 3000),
    })
    .expect("resolves")
    .desc;
    assert_eq!((resolved.width, resolved.height), (800, 450));
    let open = |desc: &WindowDesc| {
        let bridge = SceneBridge::new(ck_render_2d::Filter::Nearest);
        let mut controller =
            MapController::new(&loaded_map(), bridge, 4, 20, 24).expect("map lane accepts fixture");
        controller.open(desc).expect("initial view is valid");
        controller.camera().expect("a camera")
    };
    let points = WindowDesc {
        title: "points".to_owned(),
        width: 800,
        height: 450,
        ..WindowDesc::default()
    };
    assert_eq!(open(&resolved), open(&points));
    assert_eq!(open(&resolved).view, ViewSize::from_points(800, 450));
}

#[test]
fn a_change_of_the_metrics_generation_alone_republishes_the_camera_and_the_bridge_adopts_it() {
    let (mut controller, bridge, sink) = river_test_controller();
    let opened = controller.camera().expect("a camera");
    let first = sink.latest().map.expect("the opening camera was adopted");
    // 4 points a map pixel at 2 pixels a point: 8 drawable pixels each.
    assert_eq!(
        (
            first.placement.expect("placed").destination.right,
            first.placement.expect("placed").destination.bottom
        ),
        (800, 640)
    );
    // A move to a 1x display: the points stay 400x320 and only the pixels move. The bridge's metrics are a newer generation, so
    // the old camera is no longer placed.
    let generation = bridge.metrics_generation();
    bridge.set_metrics(
        (400, 320),
        PixelSize {
            width: 400,
            height: 320,
        },
    );
    assert_eq!(bridge.metrics_generation(), generation + 1);
    assert!(sink.latest().map.is_none(), "a stale camera is not drawn");
    // The next update, with the view, pan and zoom unchanged, publishes the camera again for the new generation.
    let mut tick = update(&[], Duration::ZERO);
    tick.metrics.pixels = PixelSize {
        width: 400,
        height: 320,
    };
    assert_eq!(controller.update(&tick), Ok(true), "republished");
    assert_eq!(controller.camera(), Some(opened), "the view is unchanged");
    let after = sink.latest().map.expect("the camera was adopted");
    assert_eq!(after.camera.metrics_generation(), generation + 1);
    assert_eq!(
        (
            after.placement.expect("placed").destination.right,
            after.placement.expect("placed").destination.bottom
        ),
        (400, 320),
        "a map pixel is four drawable pixels at 1x: still four points"
    );
    // Nothing changed since: nothing is published again.
    assert_eq!(controller.update(&tick), Ok(false));
}

#[test]
fn a_go_to_centres_the_camera_on_the_point_in_one_step_and_keeps_the_zoom_without_the_flag() {
    let mut controller = expanded_controller();
    let before = controller.camera().expect("opened camera");
    assert!(before.step < 15, "the map starts below the markers' step");
    let point = expanded_point(30, 40);
    controller
        .go_to(point, false)
        .expect("the point is on the map");
    let after = controller.camera().expect("camera");
    assert_eq!(after.center, point, "the point is the centre of the view");
    assert_eq!(after.step, before.step, "no zoom flag keeps the step");
    assert_eq!(after.view, before.view);
}

#[test]
fn a_go_to_with_zoom_sets_the_go_to_step_and_never_zooms_out_from_a_closer_one() {
    let mut controller = expanded_controller();
    controller
        .go_to(expanded_point(30, 40), true)
        .expect("the point is on the map");
    assert_eq!(controller.camera().expect("camera").step, GO_TO_STEP);
    // A camera closer than the go-to step stays where it is.
    let closer = controller.camera().expect("camera");
    controller.camera = Some(
        Camera::new(GO_TO_STEP + 10, closer.center, closer.view, controller.crop).expect("camera"),
    );
    controller
        .go_to(expanded_point(60, 20), true)
        .expect("the point is on the map");
    let after = controller.camera().expect("camera");
    assert_eq!(
        after.step,
        GO_TO_STEP + 10,
        "going to a thing never zooms out"
    );
    assert_eq!(after.center, expanded_point(60, 20));
}

#[test]
fn the_go_to_centre_is_clamped_to_the_crop_as_panning_is() {
    let mut controller = expanded_controller();
    let crop = controller.crop;
    // Far beyond the bottom-right corner, and beyond the top-left one.
    controller
        .go_to(
            FixedPoint {
                x: i32::MAX,
                y: i32::MAX,
            },
            false,
        )
        .expect("a point beyond the crop clamps");
    let right = (i64::from(crop.origin.x) + i64::from(crop.width)) * ck_map::FIXED_PER_CELL;
    let bottom = (i64::from(crop.origin.y) + i64::from(crop.height)) * ck_map::FIXED_PER_CELL;
    let center = controller.camera().expect("camera").center;
    assert_eq!((i64::from(center.x), i64::from(center.y)), (right, bottom));
    controller
        .go_to(FixedPoint { x: 0, y: 0 }, false)
        .expect("a point before the crop clamps");
    let center = controller.camera().expect("camera").center;
    assert_eq!(
        (i64::from(center.x), i64::from(center.y)),
        (
            i64::from(crop.origin.x) * ck_map::FIXED_PER_CELL,
            i64::from(crop.origin.y) * ck_map::FIXED_PER_CELL
        )
    );
}

#[test]
fn a_go_to_publishes_the_camera_to_the_lane_and_an_unopened_map_refuses_it() {
    let mut controller = expanded_controller();
    let point = expanded_point(70, 10);
    controller
        .go_to(point, true)
        .expect("the point is on the map");
    let camera = controller.camera().expect("camera");
    assert_eq!((camera.center, camera.step), (point, GO_TO_STEP));
    assert_eq!(
        controller.published_generation,
        controller.bridge.metrics_generation(),
        "the camera was published for the current metrics"
    );
    let loaded = expanded_map();
    let bridge = SceneBridge::new(ck_render_2d::Filter::Nearest);
    let mut unopened =
        MapController::new(&loaded, bridge, 4, 20, 24).expect("map lane accepts fixture");
    assert_eq!(
        unopened.go_to(point, true),
        Err("the map is not open".to_owned())
    );
    assert_eq!(unopened.camera(), None);
}
