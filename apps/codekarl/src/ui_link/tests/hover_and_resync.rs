//! Tests for hover conversion redelivery, overlap/scroll/cancel routing and overflow/reset resync.

use super::*;

/// Through delivery: the same raw hover, delivered at two conversions (the display goes from 2 pixels a point to 1 with the points
/// unchanged), reaches `game.on_hover` twice, the second time with the new coordinates.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end witness: a pixels window's hover, the link, two deliveries"
)]
fn the_same_hover_reaches_the_ui_again_with_new_coordinates_when_the_conversion_changes() {
    struct Null;
    impl ck_render_2d::QuadSink for Null {
        fn publish(&self, snapshot: ck_render_2d::Snapshot) -> Option<ck_render_2d::Snapshot> {
            Some(snapshot)
        }
    }
    let seen: Arc<std::sync::Mutex<Vec<f64>>> = Arc::default();
    let record: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |arguments| {
            let left = match arguments.first().and_then(Option::as_ref) {
                Some(ConfigValue::Table(fields)) => match fields.get("left") {
                    Some(ConfigValue::Float(left)) => *left,
                    other => panic!("a hover left that is not a number: {other:?}"),
                },
                _ => f64::NAN,
            };
            seen.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(left);
            Ok(Vec::new())
        })
    };
    let time_registered = Arc::new(AtomicBool::new(false));
    let hover_registered = Arc::new(AtomicBool::new(false));
    let harness = Harness::new(
        "game.on_hover(function(h) window.record(h) end)\nframe.on_update(function() end)",
        Extras {
            functions: vec![("record", record)],
            extensions: vec![
                frame_extension(),
                game_api::extension(
                    Arc::clone(&time_registered),
                    Arc::clone(&hover_registered),
                    Arc::new(|| {}),
                    crate::game::controls::SimControls::new(std::sync::mpsc::channel().0),
                ),
            ],
            ..Extras::default()
        },
    );
    // A window opened in pixels, 400x240 points at 2 pixels a point (800x480 pixels, the scale 1: a unit is half a point).
    harness
        .bridge
        .attach(
            &ck_window::WindowDesc {
                title: "t".to_owned(),
                width: 400,
                height: 240,
                pixel_request: Some(ck_window::PixelRequest {
                    size: (1280, 800),
                    min: Some((1280, 800)),
                }),
                ..ck_window::WindowDesc::default()
            },
            PixelSize {
                width: 800,
                height: 480,
            },
            Arc::new(Null),
        )
        .expect("attached");
    let map = crate::map_app::shared(crate::map_app::tests::window_case_hover_controller());
    let slot = SimSlot::new(Arc::new(|| {}));
    let (sender, _receiver) = std::sync::mpsc::channel();
    let mut link = CodekarlUi::with_map(harness.ui.slot.clone(), Arc::clone(&map))
        .with_scene_bridge(Arc::clone(&harness.bridge))
        .with_sim(SimLink {
            views: Arc::default(),
            controls: crate::game::controls::SimControls::new(sender),
            slot,
            time_registered,
            hover_registered,
            select_registered: Arc::new(AtomicBool::new(false)),
        });
    let pointer = PointerPosition {
        x: 200 * 256,
        y: 120 * 256,
    };
    let tick_at = |pixels: (u32, u32)| {
        let mut tick = known_tick();
        tick.metrics.points = (400, 240);
        tick.metrics.pixels = PixelSize {
            width: pixels.0,
            height: pixels.1,
        };
        tick.input.pointer_position = Some(pointer);
        tick.input.pointer_events = Vec::new();
        tick
    };
    // Put the hover on the marker (as the existing hover cases do), then let the link see the pointer so that it is the map's latest.
    let mut set_up = tick_at((800, 480));
    set_up.input.pointer_events = vec![
        PointerEvent::Scroll {
            position: pointer,
            amount: 15 * 256,
            unit: ScrollUnit::Points,
        },
        PointerEvent::Move(pointer),
    ];
    crate::map_app::lock(&map)
        .update(&set_up)
        .expect("the controller replay succeeds");
    let raw = crate::map_app::lock(&map)
        .hover()
        .expect("the pointer is over the fixture town");
    let wait_for = |link: &mut CodekarlUi, count: usize| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
            < count
            || link.outstanding() > 0
        {
            let _ = link.take_answer();
            assert!(Instant::now() < deadline, "delivery {count} never finished");
            thread::yield_now();
        }
    };
    // The first conversion: 800 pixels over 400 points at the scale 1 doubles a coordinate.
    link.input(&tick_at((800, 480))).expect("a tick");
    link.deliver_hover();
    wait_for(&mut link, 1);
    let first = *seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .last()
        .expect("a delivery");
    assert!((first - f64::from(2 * i32::try_from(raw.left).expect("small"))).abs() < 0.01);
    let delivered = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len();
    // The display goes to 1 pixel a point: the same raw hover, a conversion of 1 to 1.
    harness.bridge.set_metrics(
        (400, 240),
        PixelSize {
            width: 400,
            height: 240,
        },
    );
    link.input(&tick_at((400, 240))).expect("a tick");
    link.deliver_hover();
    wait_for(&mut link, delivered + 1);
    let values = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    assert_eq!(values.len(), delivered + 1, "one more delivery: {values:?}");
    let second = *values.last().expect("a delivery");
    assert!(
        (second - f64::from(i32::try_from(raw.left).expect("small"))).abs() < 0.01,
        "the same raw hover (left {}) now converts to {second}, not {first}",
        raw.left
    );
}

#[test]
fn a_hover_is_delivered_again_when_only_the_conversion_changes() {
    use ck_render_2d::ui_scale::UnitMap;
    let hover = Some(crate::map_app::Hover {
        location_index: 0,
        id: "town".to_owned(),
        name: "Town".to_owned(),
        left: 100,
        right: 160,
        y: 50,
    });
    // The points stay 960x600 and the display goes from 2 pixels a point to 1: the scale falls from 1.5 (k 3) to 1 (k 2), and the
    // same raw bounds are 133.33 units at one and 100 at the other.
    let at = |pixels: (u32, u32), k: u32| {
        Some(UnitMap {
            pixels: PixelSize {
                width: pixels.0,
                height: pixels.1,
            },
            points: (960, 600),
            k,
        })
    };
    let (before, after) = (at((1920, 1200), 3), at((960, 600), 2));
    let delivered = DeliveredHover::Sent(hover.clone(), before);
    assert!(
        delivered.is_current(hover.as_ref(), before),
        "nothing changed"
    );
    assert!(
        !delivered.is_current(hover.as_ref(), after),
        "the converted bounds changed, so they are posted again"
    );
    assert!(!delivered.is_current(None, before), "a different hover");
    // No hover has nothing converted: a change of conversion alone posts nothing.
    let none = DeliveredHover::Sent(None, before);
    assert!(none.is_current(None, after));
    assert!(!DeliveredHover::Unsent.is_current(None, after));
    // A window opened in points has no conversion at all.
    let points = DeliveredHover::Sent(hover.clone(), None);
    assert!(points.is_current(hover.as_ref(), None));
}

#[test]
fn the_hover_the_map_hands_the_ui_is_in_units_in_a_window_opened_in_pixels() {
    use ck_render_2d::ui_scale::UnitMap;
    let hover = crate::map_app::Hover {
        location_index: 0,
        id: "town".to_owned(),
        name: "Town".to_owned(),
        left: 100,
        right: 160,
        y: 50,
    };
    let value = |arguments: &[ConfigValue], key: &str| match &arguments[0] {
        ConfigValue::Table(fields) => fields[key].clone(),
        other => panic!("{other:?}"),
    };
    let points = game_api::hover_arguments(Some(&hover), None);
    assert_eq!(value(&points, "left"), ConfigValue::Integer(100));
    let units = Some(UnitMap {
        pixels: PixelSize {
            width: 1920,
            height: 1200,
        },
        points: (960, 600),
        k: 3,
    });
    let converted = game_api::hover_arguments(Some(&hover), units);
    // 100 points are 34133/256 units (133.33203125), 160 are 54613/256 (213.33203125) and 50 are 17066/256 (66.6640625), as numbers: the
    // pointer's conversion at its 1/256 precision.
    assert_eq!(
        value(&converted, "left"),
        ConfigValue::Float(34133.0 / 256.0)
    );
    assert_eq!(
        value(&converted, "right"),
        ConfigValue::Float(54613.0 / 256.0)
    );
    assert_eq!(value(&converted, "y"), ConfigValue::Float(17066.0 / 256.0));
}

#[test]
fn overlap_scroll_cancel_overflow_and_lost_down_follow_the_router_owner() {
    let regions = hit_regions(&[
        ("lower", 0.0, 0.0, 30.0, 30.0),
        ("upper", 5.0, 5.0, 20.0, 20.0),
    ]);
    let inside = PointerPosition {
        x: 10 * 256,
        y: 10 * 256,
    };
    let mut owner = GestureOwner::Idle;
    let top = route_pointer(
        &mut owner,
        &pointer_input(vec![PointerEvent::Down(inside)], Some(inside), true),
        Some(&regions),
    );
    assert_eq!(top.ui[0].key.as_deref(), Some("upper"));
    let scroll = route_pointer(
        &mut owner,
        &pointer_input(
            vec![PointerEvent::Scroll {
                position: inside,
                amount: 256,
                unit: ScrollUnit::Lines,
            }],
            Some(inside),
            true,
        ),
        Some(&regions),
    );
    assert_eq!(scroll.ui[0].kind, "scroll");
    assert_eq!(scroll.ui[0].key.as_deref(), Some("upper"));
    let overflow = route_pointer(
        &mut owner,
        &{
            let mut input = pointer_input(Vec::new(), Some(inside), true);
            input.pointer_overflow = true;
            input
        },
        Some(&regions),
    );
    assert_eq!(overflow.ui.len(), 1);
    assert_eq!(overflow.ui[0].kind, "move");

    let removed = hit_regions(&[("lower", 0.0, 0.0, 30.0, 30.0)]);
    let cancel = route_pointer(
        &mut owner,
        &pointer_input(
            vec![PointerEvent::Move(inside), PointerEvent::Up(inside)],
            Some(inside),
            false,
        ),
        Some(&removed),
    );
    assert_eq!(
        cancel.ui.iter().map(|event| event.kind).collect::<Vec<_>>(),
        ["cancel"]
    );
    assert!(cancel.map.is_empty());
    assert_eq!(owner, GestureOwner::Idle, "the up snapshot ends Nobody");
    let after_cancel = route_pointer(
        &mut owner,
        &pointer_input(
            vec![PointerEvent::Move(inside), PointerEvent::Up(inside)],
            Some(inside),
            false,
        ),
        Some(&regions),
    );
    assert_eq!(
        after_cancel
            .ui
            .iter()
            .map(|event| event.kind)
            .collect::<Vec<_>>(),
        ["move"]
    );
    assert!(after_cancel.map.is_empty());
    assert_eq!(owner, GestureOwner::Idle);
    let next_gesture = route_pointer(
        &mut owner,
        &pointer_input(vec![PointerEvent::Down(inside)], Some(inside), true),
        Some(&regions),
    );
    assert_eq!(next_gesture.ui[0].kind, "down");
    assert_eq!(next_gesture.ui[0].key.as_deref(), Some("upper"));

    let mut lost = GestureOwner::Idle;
    let no_down = route_pointer(
        &mut lost,
        &pointer_input(Vec::new(), Some(inside), true),
        Some(&regions),
    );
    assert!(no_down.map.is_empty() && no_down.ui.is_empty());
    assert_eq!(lost, GestureOwner::Nobody);
    let lost_move = route_pointer(
        &mut lost,
        &pointer_input(vec![PointerEvent::Move(inside)], Some(inside), true),
        Some(&regions),
    );
    assert!(lost_move.map.is_empty() && lost_move.ui.is_empty());
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one ordered sequence covers reset, overflow cancellation, release, and the next routed input"
)]
fn reset_and_overflow_cancel_captures_but_idle_and_released_nobody_route_again() {
    use crate::map_app::RoutedMapEvent as MapEvent;
    let regions = hit_regions(&[("panel", 0.0, 0.0, 20.0, 20.0)]);
    let inside = PointerPosition {
        x: 5 * 256,
        y: 5 * 256,
    };
    let outside = PointerPosition {
        x: 40 * 256,
        y: 40 * 256,
    };

    let mut idle_owner = GestureOwner::Idle;
    let mut reset_idle = pointer_input(Vec::new(), Some(outside), false);
    reset_idle.reset = true;
    let reset = route_pointer(&mut idle_owner, &reset_idle, Some(&regions));
    assert!(reset.ui.is_empty() && reset.map.is_empty());
    assert_eq!(idle_owner, GestureOwner::Idle);
    let after_reset_map_scroll = route_pointer(
        &mut idle_owner,
        &pointer_input(
            vec![PointerEvent::Scroll {
                position: outside,
                amount: 256,
                unit: ScrollUnit::Lines,
            }],
            Some(outside),
            false,
        ),
        Some(&regions),
    );
    assert!(after_reset_map_scroll.ui.is_empty());
    assert!(matches!(
        after_reset_map_scroll.map.as_slice(),
        [MapEvent::Pointer(PointerEvent::Scroll {
            position,
            amount: 256,
            unit: ScrollUnit::Lines,
        })] if *position == outside
    ));
    let after_reset_ui_scroll = route_pointer(
        &mut idle_owner,
        &pointer_input(
            vec![PointerEvent::Scroll {
                position: inside,
                amount: 256,
                unit: ScrollUnit::Lines,
            }],
            Some(inside),
            false,
        ),
        Some(&regions),
    );
    assert!(after_reset_ui_scroll.map.is_empty());
    assert_eq!(after_reset_ui_scroll.ui[0].key.as_deref(), Some("panel"));

    let mut ui_owner = GestureOwner::Ui("panel".to_owned());
    let mut reset_capture = pointer_input(
        vec![PointerEvent::Move(outside), PointerEvent::Up(outside)],
        Some(outside),
        true,
    );
    reset_capture.reset = true;
    let cancelled = route_pointer(&mut ui_owner, &reset_capture, Some(&regions));
    assert_eq!(
        cancelled
            .ui
            .iter()
            .map(|event| event.kind)
            .collect::<Vec<_>>(),
        ["cancel"]
    );
    assert!(cancelled.map.is_empty());
    assert_eq!(ui_owner, GestureOwner::Nobody);

    let released = pointer_input(Vec::new(), Some(outside), false);
    let resumed = route_pointer(&mut ui_owner, &released, Some(&regions));
    assert!(resumed.ui.is_empty() && resumed.map.is_empty());
    assert_eq!(ui_owner, GestureOwner::Idle);
    let resumed_scroll = route_pointer(
        &mut ui_owner,
        &pointer_input(
            vec![PointerEvent::Scroll {
                position: outside,
                amount: 256,
                unit: ScrollUnit::Lines,
            }],
            Some(outside),
            false,
        ),
        Some(&regions),
    );
    assert_eq!(resumed_scroll.map.len(), 1);

    let mut overflow_owner = GestureOwner::Ui("panel".to_owned());
    let mut overflow_up = pointer_input(Vec::new(), Some(inside), false);
    overflow_up.pointer_overflow = true;
    let overflow_cancel = route_pointer(&mut overflow_owner, &overflow_up, Some(&regions));
    assert_eq!(
        overflow_cancel
            .ui
            .iter()
            .map(|event| event.kind)
            .collect::<Vec<_>>(),
        ["cancel"]
    );
    assert_eq!(overflow_owner, GestureOwner::Idle);
}

#[test]
fn reset_cancels_map_drag_and_scroll_routes_by_position_except_during_ui_capture() {
    use crate::map_app::RoutedMapEvent as MapEvent;
    let regions = hit_regions(&[("panel", 0.0, 0.0, 20.0, 20.0)]);
    let inside = PointerPosition {
        x: 5 * 256,
        y: 5 * 256,
    };
    let outside = PointerPosition {
        x: 40 * 256,
        y: 40 * 256,
    };

    let mut map_owner = GestureOwner::Map;
    let mut reset_map = pointer_input(Vec::new(), Some(outside), true);
    reset_map.reset = true;
    assert!(matches!(
        route_pointer(&mut map_owner, &reset_map, Some(&regions))
            .map
            .as_slice(),
        [MapEvent::EndDrag]
    ));
    assert_eq!(map_owner, GestureOwner::Nobody);

    let mut idle_owner = GestureOwner::Idle;
    let scroll_in = route_pointer(
        &mut idle_owner,
        &pointer_input(
            vec![PointerEvent::Scroll {
                position: inside,
                amount: 256,
                unit: ScrollUnit::Lines,
            }],
            Some(inside),
            false,
        ),
        Some(&regions),
    );
    assert_eq!(scroll_in.ui[0].kind, "scroll");
    assert_eq!(scroll_in.ui[0].key.as_deref(), Some("panel"));

    let mut map_owner = GestureOwner::Map;
    let map_scroll_in = route_pointer(
        &mut map_owner,
        &pointer_input(
            vec![PointerEvent::Scroll {
                position: inside,
                amount: 256,
                unit: ScrollUnit::Lines,
            }],
            Some(inside),
            true,
        ),
        Some(&regions),
    );
    assert_eq!(map_scroll_in.ui[0].key.as_deref(), Some("panel"));
    assert!(map_scroll_in.map.is_empty());
    assert_eq!(map_owner, GestureOwner::Map);

    let map_scroll_out = route_pointer(
        &mut map_owner,
        &pointer_input(
            vec![PointerEvent::Scroll {
                position: outside,
                amount: 256,
                unit: ScrollUnit::Lines,
            }],
            Some(outside),
            true,
        ),
        Some(&regions),
    );
    assert!(matches!(
        map_scroll_out.map.as_slice(),
        [MapEvent::Pointer(PointerEvent::Scroll {
            position,
            amount: 256,
            unit: ScrollUnit::Lines
        })] if *position == outside
    ));

    let mut ui_owner = GestureOwner::Ui("panel".to_owned());
    let captured_scroll_out = route_pointer(
        &mut ui_owner,
        &pointer_input(
            vec![PointerEvent::Scroll {
                position: outside,
                amount: 256,
                unit: ScrollUnit::Lines,
            }],
            Some(outside),
            true,
        ),
        Some(&regions),
    );
    assert_eq!(captured_scroll_out.ui[0].key.as_deref(), Some("panel"));
    assert!(captured_scroll_out.map.is_empty());
}

#[test]
fn a_new_ui_down_ends_a_map_drag_at_its_position_before_overflow_resync() {
    use crate::map_app::RoutedMapEvent::EndDrag;
    let regions = hit_regions(&[("panel", 0.0, 0.0, 20.0, 20.0)]);
    let outside = PointerPosition {
        x: 40 * 256,
        y: 40 * 256,
    };
    let inside = PointerPosition {
        x: 5 * 256,
        y: 5 * 256,
    };
    let mut owner = GestureOwner::Map;
    let mut input = pointer_input(vec![PointerEvent::Down(inside)], Some(inside), true);
    input.pointer_overflow = true;
    let routed = route_pointer(&mut owner, &input, Some(&regions));
    assert!(matches!(routed.map.as_slice(), [EndDrag]));
    assert_eq!(routed.ui[0].kind, "down");
    assert_eq!(owner, GestureOwner::Ui("panel".to_owned()));

    let mut map_owner = GestureOwner::Map;
    let moved = route_pointer(
        &mut map_owner,
        &pointer_input(
            vec![PointerEvent::Down(outside), PointerEvent::Move(inside)],
            Some(inside),
            true,
        ),
        Some(&regions),
    );
    assert!(matches!(
        moved.map.as_slice(),
        [
            EndDrag,
            crate::map_app::RoutedMapEvent::Pointer(PointerEvent::Down(_)),
            crate::map_app::RoutedMapEvent::Pointer(PointerEvent::Move(_))
        ]
    ));
    assert_eq!(moved.ui.len(), 1);
    assert_eq!(moved.ui[0].kind, "map_down");
    assert_eq!(moved.ui[0].position, outside);
}
