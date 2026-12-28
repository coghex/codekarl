//! Tests for pointer hit-testing, capture ownership, map-drag isolation and pixel-window unit conversion.

use super::*;

#[test]
fn a_button_event_carries_the_tag_of_the_region_it_was_hit_tested_against() {
    let bridge = ck_render_2d::SceneBridge::new(ck_render_2d::Filter::Nearest);
    let mut writer = bridge.take_writer().expect("writer");
    for (key, tag) in [("under", Some("g1")), ("over", Some("g2")), ("plain", None)] {
        let x = match key {
            "plain" => 60.0,
            _ => 0.0,
        };
        writer
            .set_hit(
                key,
                Some(vec![ck_render_2d::PointRect::new(x, 0.0, 20.0, 20.0)]),
                None,
            )
            .expect("valid hit key");
        writer.set_hit_tag(key, tag).expect("the key has regions");
    }
    assert!(writer.publish());
    let regions = bridge.hit_regions().expect("published regions");
    let over_both = PointerPosition {
        x: 10 * 256,
        y: 10 * 256,
    };
    let on_plain = PointerPosition {
        x: 70 * 256,
        y: 10 * 256,
    };
    let nowhere = PointerPosition {
        x: 40 * 256,
        y: 40 * 256,
    };
    let mut owner = GestureOwner::Idle;
    let routed = route_pointer(
        &mut owner,
        &pointer_input(
            vec![
                PointerEvent::ButtonDown {
                    button: ck_window::PointerButton::Right,
                    position: over_both,
                },
                PointerEvent::ButtonUp {
                    button: ck_window::PointerButton::Right,
                    position: on_plain,
                },
                PointerEvent::ButtonDown {
                    button: ck_window::PointerButton::Right,
                    position: nowhere,
                },
                PointerEvent::Down(over_both),
            ],
            Some(over_both),
            false,
        ),
        Some(&regions),
    );
    let seen: Vec<(&str, Option<&str>, Option<&str>)> = routed
        .ui
        .iter()
        .map(|event| (event.kind, event.key.as_deref(), event.tag.as_deref()))
        .collect();
    assert_eq!(
        seen,
        [
            ("button_down", Some("over"), Some("g2")),
            ("button_up", Some("plain"), None),
            ("button_down", None, None),
            ("down", Some("over"), Some("g2")),
        ],
        "the topmost region tag is captured for left and other button presses"
    );
}

#[test]
fn pointer_routing_captures_clicks_and_drags_and_keeps_map_drags_outside() {
    let regions = hit_regions(&[("panel", 0.0, 0.0, 20.0, 20.0)]);
    let inside = PointerPosition {
        x: 5 * 256,
        y: 5 * 256,
    };
    let outside = PointerPosition {
        x: 40 * 256,
        y: 40 * 256,
    };
    let mut owner = GestureOwner::Idle;
    let click = route_pointer(
        &mut owner,
        &pointer_input(
            vec![PointerEvent::Down(inside), PointerEvent::Up(inside)],
            Some(inside),
            false,
        ),
        Some(&regions),
    );
    assert!(matches!(click.map.as_slice(), []));
    assert_eq!(
        click.ui.iter().map(|event| event.kind).collect::<Vec<_>>(),
        ["down", "up"]
    );
    assert!(
        click
            .ui
            .iter()
            .all(|event| event.key.as_deref() == Some("panel"))
    );
    assert_eq!(owner, GestureOwner::Idle);

    let drag = route_pointer(
        &mut owner,
        &pointer_input(vec![PointerEvent::Down(inside)], Some(outside), true),
        Some(&regions),
    );
    assert_eq!(drag.ui[0].kind, "down");
    let move_out = route_pointer(
        &mut owner,
        &pointer_input(
            vec![PointerEvent::Move(outside), PointerEvent::Up(outside)],
            Some(outside),
            false,
        ),
        Some(&regions),
    );
    assert_eq!(
        move_out
            .ui
            .iter()
            .map(|event| event.kind)
            .collect::<Vec<_>>(),
        ["move", "up"]
    );
    assert!(move_out.map.is_empty());

    let map_drag = route_pointer(
        &mut owner,
        &pointer_input(vec![PointerEvent::Down(outside)], Some(outside), true),
        Some(&regions),
    );
    assert!(matches!(
        map_drag.map.as_slice(),
        [crate::map_app::RoutedMapEvent::Pointer(PointerEvent::Down(
            _
        ))]
    ));
    assert_eq!(map_drag.ui.len(), 1);
    assert_eq!(map_drag.ui[0].kind, "map_down");
    assert_eq!(map_drag.ui[0].key, None);
    assert_eq!(map_drag.ui[0].position, outside);
    assert!(!map_drag.ui[0].inside);
    let crossing = route_pointer(
        &mut owner,
        &pointer_input(vec![PointerEvent::Move(inside)], Some(inside), true),
        Some(&regions),
    );
    assert!(matches!(
        crossing.map.as_slice(),
        [crate::map_app::RoutedMapEvent::Pointer(PointerEvent::Move(
            _
        ))]
    ));
    assert!(crossing.ui.is_empty());
}

#[test]
fn middle_and_right_buttons_are_ui_events_without_claiming_a_gesture_or_reaching_the_map() {
    use ck_window::PointerButton;

    let regions = hit_regions(&[("panel", 0.0, 0.0, 20.0, 20.0)]);
    let inside = PointerPosition {
        x: 5 * 256,
        y: 5 * 256,
    };
    let outside = PointerPosition {
        x: 40 * 256,
        y: 40 * 256,
    };
    let mut owner = GestureOwner::Idle;
    let routed = route_pointer(
        &mut owner,
        &pointer_input(
            vec![
                PointerEvent::ButtonDown {
                    button: PointerButton::Middle,
                    position: inside,
                },
                PointerEvent::ButtonUp {
                    button: PointerButton::Middle,
                    position: inside,
                },
                PointerEvent::ButtonDown {
                    button: PointerButton::Right,
                    position: outside,
                },
                PointerEvent::ButtonUp {
                    button: PointerButton::Right,
                    position: outside,
                },
            ],
            Some(outside),
            false,
        ),
        Some(&regions),
    );

    assert!(
        routed.map.is_empty(),
        "non-left buttons never reach map routing"
    );
    assert_eq!(
        owner,
        GestureOwner::Idle,
        "button edges do not claim a gesture"
    );
    assert_eq!(
        routed.ui,
        [
            crate::input_stash::PointerViewEvent {
                kind: "button_down",
                position: inside,
                key: Some("panel".to_owned()),
                inside: true,
                button: Some("middle"),
                amount: None,
                unit: None,
                tag: None,
            },
            crate::input_stash::PointerViewEvent {
                kind: "button_up",
                position: inside,
                key: Some("panel".to_owned()),
                inside: true,
                button: Some("middle"),
                amount: None,
                unit: None,
                tag: None,
            },
            crate::input_stash::PointerViewEvent {
                kind: "button_down",
                position: outside,
                key: None,
                inside: false,
                button: Some("right"),
                amount: None,
                unit: None,
                tag: None,
            },
            crate::input_stash::PointerViewEvent {
                kind: "button_up",
                position: outside,
                key: None,
                inside: false,
                button: Some("right"),
                amount: None,
                unit: None,
                tag: None,
            },
        ]
    );
}

#[test]
fn non_left_buttons_leave_ui_capture_and_map_drag_ownership_untouched() {
    use ck_window::PointerButton;

    let regions = hit_regions(&[("panel", 0.0, 0.0, 20.0, 20.0)]);
    let inside = PointerPosition {
        x: 5 * 256,
        y: 5 * 256,
    };
    let outside = PointerPosition {
        x: 40 * 256,
        y: 40 * 256,
    };
    let mut owner = GestureOwner::Ui("panel".to_owned());
    let ui_capture = route_pointer(
        &mut owner,
        &pointer_input(
            vec![
                PointerEvent::ButtonDown {
                    button: PointerButton::Middle,
                    position: inside,
                },
                PointerEvent::Up(inside),
            ],
            Some(inside),
            false,
        ),
        Some(&regions),
    );
    assert!(ui_capture.map.is_empty());
    assert_eq!(
        ui_capture
            .ui
            .iter()
            .map(|event| (event.kind, event.key.as_deref()))
            .collect::<Vec<_>>(),
        [("button_down", Some("panel")), ("up", Some("panel"))]
    );
    assert_eq!(owner, GestureOwner::Idle);

    let mut owner = GestureOwner::Map;
    let map_drag = route_pointer(
        &mut owner,
        &pointer_input(
            vec![
                PointerEvent::ButtonDown {
                    button: PointerButton::Right,
                    position: inside,
                },
                PointerEvent::ButtonUp {
                    button: PointerButton::Right,
                    position: inside,
                },
            ],
            Some(inside),
            true,
        ),
        Some(&regions),
    );
    assert!(map_drag.map.is_empty());
    assert_eq!(
        owner,
        GestureOwner::Map,
        "middle/right edges neither end nor replace map ownership"
    );

    let left_release = route_pointer(
        &mut owner,
        &pointer_input(vec![PointerEvent::Up(outside)], Some(outside), false),
        Some(&regions),
    );
    assert!(matches!(
        left_release.map.as_slice(),
        [crate::map_app::RoutedMapEvent::Pointer(PointerEvent::Up(position))] if *position == outside
    ));
    assert_eq!(owner, GestureOwner::Idle);
}

#[test]
fn ending_a_capture_ends_a_map_drag_and_cancels_a_widget_gesture_and_the_rest_reaches_nobody() {
    let regions = hit_regions(&[("backdrop", 0.0, 0.0, 400.0, 300.0)]);
    let at = |x: i32| PointerPosition {
        x: x * 256,
        y: 50 * 256,
    };
    // Control: a map drag goes on (the backdrop alone does not stop a drag the map already owns).
    let mut owner = GestureOwner::Map;
    let kept = route_pointer_with(
        &mut owner,
        &pointer_input(vec![PointerEvent::Move(at(60))], Some(at(60)), true),
        Some(&regions),
        None,
        false,
        None,
    );
    assert!(matches!(
        kept.map.as_slice(),
        [crate::map_app::RoutedMapEvent::Pointer(PointerEvent::Move(
            _
        ))]
    ));
    assert_eq!(owner, GestureOwner::Map);

    // The tick the menu's block turns on: the map's drag ends, and the move that tick carried goes nowhere.
    let ended = route_pointer_with(
        &mut owner,
        &pointer_input(vec![PointerEvent::Move(at(80))], Some(at(80)), true),
        Some(&regions),
        None,
        true,
        None,
    );
    assert!(matches!(
        ended.map.as_slice(),
        [crate::map_app::RoutedMapEvent::EndDrag]
    ));
    assert!(ended.ui.is_empty());
    assert_eq!(owner, GestureOwner::Nobody);
    // The held button's later moves and its release reach neither the map nor the UI; then the pointer is idle again.
    for (events, held) in [
        (vec![PointerEvent::Move(at(100))], true),
        (vec![PointerEvent::Up(at(100))], false),
    ] {
        let routed = route_pointer_with(
            &mut owner,
            &pointer_input(events, Some(at(100)), held),
            Some(&regions),
            None,
            false,
            None,
        );
        assert!(routed.map.is_empty() && routed.ui.is_empty());
    }
    assert_eq!(owner, GestureOwner::Idle);

    // A widget's gesture is cancelled, with its key, instead.
    let mut owner = GestureOwner::Ui("backdrop".to_owned());
    let cancelled = route_pointer_with(
        &mut owner,
        &pointer_input(Vec::new(), Some(at(80)), true),
        Some(&regions),
        None,
        true,
        None,
    );
    assert!(cancelled.map.is_empty());
    assert_eq!(cancelled.ui.len(), 1);
    assert_eq!(cancelled.ui[0].kind, "cancel");
    assert_eq!(cancelled.ui[0].key.as_deref(), Some("backdrop"));
    assert_eq!(owner, GestureOwner::Nobody);

    // With nothing captured, ending a capture changes nothing, and a press on the backdrop is the UI's, not the map's.
    let mut owner = GestureOwner::Idle;
    let pressed = route_pointer_with(
        &mut owner,
        &pointer_input(vec![PointerEvent::Down(at(80))], Some(at(80)), true),
        Some(&regions),
        None,
        true,
        None,
    );
    assert!(pressed.map.is_empty());
    assert_eq!(pressed.ui.len(), 1);
    assert_eq!(pressed.ui[0].kind, "down");
    assert_eq!(pressed.ui[0].key.as_deref(), Some("backdrop"));
}

#[test]
fn positions_on_fullscreen_bars_cannot_hit_regions_that_extend_past_the_picture() {
    let regions = hit_regions(&[
        ("left_chrome", -4.0, 40.0, 6.0, 20.0),
        ("right_chrome", 1280.0, 40.0, 10.0, 20.0),
    ]);
    for position in [
        PointerPosition {
            x: -256,
            y: 50 * 256,
        },
        PointerPosition {
            x: 1280 * 256,
            y: 50 * 256,
        },
    ] {
        let mut owner = GestureOwner::Idle;
        let down = route_pointer_with(
            &mut owner,
            &pointer_input(vec![PointerEvent::Down(position)], Some(position), true),
            Some(&regions),
            None,
            false,
            Some((1280, 800)),
        );
        assert!(matches!(
            down.map.as_slice(),
            [crate::map_app::RoutedMapEvent::Pointer(PointerEvent::Down(p))] if *p == position
        ));
        assert_eq!(down.ui.len(), 1);
        assert_eq!(down.ui[0].kind, "map_down");
        assert_eq!(down.ui[0].key, None);
        assert!(!down.ui[0].inside);

        let moved = route_pointer_with(
            &mut owner,
            &pointer_input(vec![PointerEvent::Move(position)], Some(position), true),
            Some(&regions),
            None,
            false,
            Some((1280, 800)),
        );
        assert!(moved.ui.iter().all(|event| event.key.is_none()));
    }
}

#[test]
fn fullscreen_viewport_keeps_in_rectangle_ui_hits_with_and_without_unit_conversion() {
    use ck_render_2d::ui_scale::UnitMap;

    let viewport_points = (1728, 1080);
    let samples = [
        ("points", None),
        (
            "1280x800 drawable at UI scale 2",
            Some(UnitMap {
                pixels: PixelSize {
                    width: 1280,
                    height: 800,
                },
                points: viewport_points,
                k: ck_render_2d::ui_scale::K_TWO,
            }),
        ),
        (
            "2560x1600 drawable at two pixels per point",
            Some(UnitMap {
                pixels: PixelSize {
                    width: 2560,
                    height: 1600,
                },
                points: viewport_points,
                k: ck_render_2d::ui_scale::K_ONE,
            }),
        ),
    ];

    for (label, units) in samples {
        let point = PointerPosition {
            x: 800 * 256,
            y: 500 * 256,
        };
        let ui_point = units.map_or(point, |map| map.position(point));
        let left = f64::from(ui_point.x) / 256.0 - 5.0;
        let top = f64::from(ui_point.y) / 256.0 - 5.0;
        let regions = hit_regions(&[("panel", left, top, 10.0, 10.0)]);

        let mut down_owner = GestureOwner::Idle;
        let down = route_pointer_with(
            &mut down_owner,
            &pointer_input(vec![PointerEvent::Down(point)], Some(point), true),
            Some(&regions),
            units,
            false,
            Some(viewport_points),
        );
        assert!(
            down.map.is_empty(),
            "{label}: inside press belongs to the UI"
        );
        assert_eq!(down.ui.len(), 1, "{label}: one press event");
        assert_eq!(down.ui[0].kind, "down", "{label}");
        assert_eq!(down.ui[0].key.as_deref(), Some("panel"), "{label}");
        assert!(down.ui[0].inside, "{label}: press is inside the hit region");

        let mut move_owner = GestureOwner::Idle;
        let moved = route_pointer_with(
            &mut move_owner,
            &pointer_input(vec![PointerEvent::Move(point)], Some(point), false),
            Some(&regions),
            units,
            false,
            Some(viewport_points),
        );
        assert!(
            moved.map.is_empty(),
            "{label}: inside idle move belongs to the UI"
        );
        assert_eq!(moved.ui.len(), 1, "{label}: one move event");
        assert_eq!(moved.ui[0].kind, "move", "{label}");
        assert_eq!(moved.ui[0].key.as_deref(), Some("panel"), "{label}");
        assert!(moved.ui[0].inside, "{label}: move is inside the hit region");

        let right = PointerPosition {
            x: i32::try_from(viewport_points.0).expect("viewport width fits in points") * 256,
            y: point.y,
        };
        let mut outside_owner = GestureOwner::Idle;
        let outside = route_pointer_with(
            &mut outside_owner,
            &pointer_input(vec![PointerEvent::Down(right)], Some(right), true),
            Some(&regions),
            units,
            false,
            Some(viewport_points),
        );
        assert_eq!(outside.ui.len(), 1, "{label}: map-down notification only");
        assert_eq!(outside.ui[0].kind, "map_down", "{label}");
        assert_eq!(
            outside.ui[0].key, None,
            "{label}: right of picture does not hit the panel"
        );
        assert!(
            !outside.ui[0].inside,
            "{label}: right of picture is outside"
        );
        assert!(matches!(
            outside.map.as_slice(),
            [crate::map_app::RoutedMapEvent::Pointer(PointerEvent::Down(position))]
                if *position == right
        ));
    }
}

#[test]
fn non_left_button_positions_are_converted_to_ui_units_in_pixel_windows() {
    use ck_render_2d::ui_scale::UnitMap;
    use ck_window::PointerButton;

    let units = Some(UnitMap {
        pixels: PixelSize {
            width: 1280,
            height: 800,
        },
        points: (640, 400),
        k: 2,
    });
    let point_position = PointerPosition {
        x: 10 * 256,
        y: 7 * 256,
    };
    let regions = hit_regions(&[("panel", 19.0, 13.0, 2.0, 2.0)]);
    let mut owner = GestureOwner::Idle;
    let routed = route_pointer_in(
        &mut owner,
        &pointer_input(
            vec![PointerEvent::ButtonDown {
                button: PointerButton::Middle,
                position: point_position,
            }],
            Some(point_position),
            false,
        ),
        Some(&regions),
        units,
    );
    assert!(routed.map.is_empty());
    assert_eq!(routed.ui.len(), 1);
    assert_eq!(
        routed.ui[0].position,
        PointerPosition {
            x: 20 * 256,
            y: 14 * 256
        }
    );
    assert_eq!(routed.ui[0].key.as_deref(), Some("panel"));
    assert_eq!(routed.ui[0].button, Some("middle"));
    assert!(routed.ui[0].inside);
}

#[test]
fn in_a_window_opened_in_pixels_the_ui_gets_units_and_the_map_keeps_points() {
    use ck_render_2d::ui_scale::UnitMap;
    // The scale 1.5 on a 2x display: 1920x1200 pixels, 960x600 points.
    let units = Some(UnitMap {
        pixels: PixelSize {
            width: 1920,
            height: 1200,
        },
        points: (960, 600),
        k: 3,
    });
    // A region at units (130, 60) sized 4 by 7.
    let regions = hit_regions(&[("probe", 130.0, 60.0, 4.0, 7.0)]);
    let inside = PointerPosition {
        x: 100 * 256,
        y: 50 * 256,
    };
    // 100.5 points is unit 134.0 exactly: on the half-open right edge.
    let edge = PointerPosition {
        x: 100 * 256 + 128,
        y: 50 * 256,
    };
    let mut owner = GestureOwner::Idle;
    let down = route_pointer_in(
        &mut owner,
        &pointer_input(vec![PointerEvent::Down(inside)], Some(inside), true),
        Some(&regions),
        units,
    );
    assert_eq!(down.ui.len(), 1, "inside the region in units");
    assert_eq!(down.ui[0].key.as_deref(), Some("probe"));
    assert_eq!(
        down.ui[0].position,
        PointerPosition { x: 34133, y: 17066 },
        "133.33203125 and 66.6640625 units"
    );
    assert!(down.map.is_empty(), "a UI gesture is not the map's");
    let mut owner = GestureOwner::Idle;
    let outside = route_pointer_in(
        &mut owner,
        &pointer_input(vec![PointerEvent::Down(edge)], Some(edge), true),
        Some(&regions),
        units,
    );
    assert_eq!(outside.ui.len(), 1, "the map press is reported to the UI");
    assert_eq!(outside.ui[0].kind, "map_down");
    assert_eq!(
        outside.ui[0].position,
        PointerPosition {
            x: 134 * 256,
            y: 17_066
        }
    );
    // The map's event keeps its position in points.
    assert!(matches!(
        outside.map.as_slice(),
        [crate::map_app::RoutedMapEvent::Pointer(PointerEvent::Down(position))] if *position == edge
    ));
    // Point scrolls are converted toward zero, line scrolls are not.
    let mut owner = GestureOwner::Idle;
    let scrolled = route_pointer_in(
        &mut owner,
        &pointer_input(
            vec![
                PointerEvent::Scroll {
                    position: inside,
                    amount: 15 * 256,
                    unit: ScrollUnit::Points,
                },
                PointerEvent::Scroll {
                    position: inside,
                    amount: -256,
                    unit: ScrollUnit::Points,
                },
                PointerEvent::Scroll {
                    position: inside,
                    amount: 256,
                    unit: ScrollUnit::Lines,
                },
            ],
            Some(inside),
            false,
        ),
        Some(&regions),
        units,
    );
    assert_eq!(
        scrolled
            .ui
            .iter()
            .map(|event| event.amount)
            .collect::<Vec<_>>(),
        [Some(20 * 256), Some(-341), Some(256)]
    );
}

#[test]
fn an_update_in_a_window_opened_in_pixels_carries_the_view_in_units_and_the_drawable_in_pixels() {
    let UiEvent::Update(event) = update(3) else {
        unreachable!();
    };
    let stash = InputStash::default();
    let fields = |view: Option<(u32, u32)>| {
        let ConfigValue::Table(fields) = update_table_in(&event, &stash, view).expect("table")
        else {
            panic!("a table");
        };
        fields
    };
    // The window's points and pixels are the same metrics' either way; `width` and `height` are the view the UI lays out in.
    let points = fields(None);
    assert_eq!(points["width"], integer(event.metrics.points.0));
    let units = fields(Some((1280, 800)));
    assert_eq!(units["width"], ConfigValue::Integer(1280));
    assert_eq!(units["height"], ConfigValue::Integer(800));
    assert_eq!(units["pixel_width"], integer(event.metrics.pixels.width));
    assert_eq!(units["pixel_height"], integer(event.metrics.pixels.height));
}
