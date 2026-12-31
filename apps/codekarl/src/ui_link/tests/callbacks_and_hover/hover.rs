//! Change-only hover delivery, camera tracking, and leave-to-nil tests.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the callback delivery sequence is one end-to-end behavior"
)]
fn hover_delivery_is_change_only_tracks_camera_and_publishes_nil_on_leave() {
    let seen: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let record: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |arguments| {
            let value = match arguments.first().and_then(Option::as_ref) {
                Some(ConfigValue::Table(fields)) => match fields.get("name") {
                    Some(ConfigValue::String(name)) => name.clone(),
                    _ => "missing-name".to_owned(),
                },
                _ => "nil".to_owned(),
            };
            seen.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(value);
            Ok(Vec::new())
        })
    };
    let registered = Arc::new(AtomicBool::new(false));
    let hover_registered = Arc::new(AtomicBool::new(false));
    let harness = Harness::new(
        "game.on_hover(function(h) window.record(h) end)\nframe.on_update(function() end)",
        Extras {
            functions: vec![("record", record)],
            extensions: vec![
                frame_extension(),
                game_api::extension(
                    Arc::clone(&registered),
                    Arc::clone(&hover_registered),
                    Arc::new(|| {}),
                    crate::game::controls::SimControls::new(std::sync::mpsc::channel().0),
                ),
            ],
            ..Extras::default()
        },
    );
    let map = crate::map_app::tests::window_case_hover_controller();
    // The Cocoa helper injects at the fixture marker's center in window coordinates.
    // The window adapter reports top-left coordinates to the map controller.
    let pointer = PointerPosition {
        x: 200 * 256,
        y: 120 * 256,
    };
    let map = crate::map_app::shared(map);
    let scene = ck_render_2d::SceneBridge::new(ck_render_2d::Filter::Nearest);
    let mut writer = scene.take_writer().expect("a scene writer");
    writer
        .set_hit(
            "panel",
            Some(vec![ck_render_2d::PointRect::new(300.0, 10.0, 40.0, 40.0)]),
            None,
        )
        .expect("a valid UI hit region");
    assert!(writer.publish());
    let slot = SimSlot::new(Arc::new(|| {}));
    let (sender, _receiver) = std::sync::mpsc::channel();
    let mut link = CodekarlUi::with_map(harness.ui.slot.clone(), Arc::clone(&map))
        .with_scene_bridge(Arc::clone(&scene))
        .with_sim(SimLink {
            views: Arc::default(),
            controls: crate::game::controls::SimControls::new(sender),
            slot,
            time_registered: registered,
            hover_registered,
            select_registered: Arc::new(AtomicBool::new(false)),
        });
    let wait_for_count = |link: &mut CodekarlUi, wanted: usize| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let _ = link.take_answer();
            if seen
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .len()
                >= wanted
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "hover callback {wanted} was not delivered"
            );
            thread::sleep(Duration::from_millis(1));
        }
    };
    let mut first = update(1);
    let mut first_input = known_input();
    let UiEvent::Update(first) = &mut first else {
        unreachable!();
    };
    first.metrics.points = (400, 240);
    first.metrics.pixels = PixelSize {
        width: 800,
        height: 480,
    };
    first_input.pointer_position = Some(pointer);
    first_input.pointer_events = vec![
        PointerEvent::Scroll {
            position: pointer,
            amount: 15 * 256,
            unit: ScrollUnit::Points,
        },
        PointerEvent::Move(pointer),
    ];
    first_input.actions = vec![action("map_pan_left", false, true, true)];
    first_input.transitions = vec![
        Transition {
            action: "map_pan_left".to_owned(),
            edge: Edge::Press,
        },
        Transition {
            action: "map_pan_left".to_owned(),
            edge: Edge::Release,
        },
    ];
    post_after_tick(&mut link, UiEvent::Update(first.clone()), first_input)
        .expect("first update posted");

    // Model more dropped owner input arriving after the pointer move, before the link gets a
    // chance to publish the controller's hover to the UI VM.
    let mut interleaved_keys = update(2);
    let mut interleaved_keys_input = known_input();
    let UiEvent::Update(interleaved_keys) = &mut interleaved_keys else {
        unreachable!();
    };
    interleaved_keys.metrics.points = (400, 240);
    interleaved_keys.metrics.pixels = PixelSize {
        width: 800,
        height: 480,
    };
    interleaved_keys_input.pointer_position = Some(pointer);
    interleaved_keys_input.actions = vec![action("map_zoom_out", false, true, true)];
    interleaved_keys_input.transitions = vec![
        Transition {
            action: "map_zoom_out".to_owned(),
            edge: Edge::Press,
        },
        Transition {
            action: "map_zoom_out".to_owned(),
            edge: Edge::Release,
        },
    ];
    post_after_tick(
        &mut link,
        UiEvent::Update(interleaved_keys.clone()),
        interleaved_keys_input,
    )
    .expect("interleaved key update posted");

    let _ = answer(&mut link);
    wait_for_count(&mut link, 1);
    assert_eq!(seen.lock().unwrap().as_slice(), ["Fixture Town"]);

    // A middle press and release at the already-hovered position are ordinary position updates: they neither suppress the map
    // hover nor post another game.on_hover change.
    for event in [
        PointerEvent::ButtonDown {
            button: ck_window::PointerButton::Middle,
            position: pointer,
        },
        PointerEvent::ButtonUp {
            button: ck_window::PointerButton::Middle,
            position: pointer,
        },
    ] {
        let mut input = known_input();
        input.pointer_position = Some(pointer);
        input.pointer_events = vec![event];
        let mut tick = known_tick();
        tick.metrics.points = (400, 240);
        tick.metrics.pixels = PixelSize {
            width: 800,
            height: 480,
        };
        tick.input = input;
        link.input(&tick)
            .expect("the same-place button event is consumed");
        link.deliver_hover();
        let deadline = Instant::now() + Duration::from_secs(5);
        while link.outstanding() > 0 {
            let _ = link.take_answer();
            assert!(
                Instant::now() < deadline,
                "button hover intake did not settle"
            );
            thread::yield_now();
        }
        assert_eq!(
            crate::map_app::lock(&map)
                .hover()
                .as_ref()
                .map(|hover| hover.name.as_str()),
            Some("Fixture Town"),
            "button events keep the map's existing hover"
        );
    }
    assert_eq!(seen.lock().unwrap().as_slice(), ["Fixture Town"]);

    // At a new position over UI, right-down and Move produce the same `over` and map-hover suppression result.
    let ui_position = PointerPosition {
        x: 310 * 256,
        y: 20 * 256,
    };
    let mut observed = None;
    for event in [
        PointerEvent::ButtonDown {
            button: ck_window::PointerButton::Right,
            position: ui_position,
        },
        PointerEvent::Move(ui_position),
    ] {
        let mut input = known_input();
        input.pointer_position = Some(ui_position);
        input.pointer_events = vec![event];
        let mut tick = known_tick();
        tick.metrics.points = (400, 240);
        tick.metrics.pixels = PixelSize {
            width: 800,
            height: 480,
        };
        tick.input = input;
        link.input(&tick)
            .expect("the UI-position event is consumed");
        let pointer_over = link
            .state
            .stash
            .borrow()
            .pointer()
            .and_then(|pointer| pointer.over.clone());
        let map_hover = crate::map_app::lock(&map).hover();
        assert_eq!(pointer_over.as_deref(), Some("panel"));
        let current = (pointer_over, map_hover);
        if let Some(previous) = observed {
            assert_eq!(
                current, previous,
                "a button edge is an ordinary pointer-position update"
            );
        }
        observed = Some(current);
    }
    assert_eq!(seen.lock().unwrap().as_slice(), ["Fixture Town"]);

    let mut still = update(3);
    let mut still_input = known_input();
    let UiEvent::Update(still) = &mut still else {
        unreachable!();
    };
    still.metrics.points = (400, 240);
    still.metrics.pixels = PixelSize {
        width: 800,
        height: 480,
    };
    still_input.pointer_position = Some(pointer);
    post_after_tick(&mut link, UiEvent::Update(still.clone()), still_input)
        .expect("still update posted");
    let _ = answer(&mut link);
    for _ in 0..5 {
        let _ = link.take_answer();
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(seen.lock().unwrap().as_slice(), ["Fixture Town"]);

    let mut pan = update(4);
    let mut pan_input = known_input();
    let UiEvent::Update(pan) = &mut pan else {
        unreachable!();
    };
    pan.metrics.points = (400, 240);
    pan.metrics.pixels = PixelSize {
        width: 800,
        height: 480,
    };
    pan_input.actions = vec![action("map_pan_right", true, false, false)];
    pan_input.pointer_position = Some(pointer);
    post_after_tick(&mut link, UiEvent::Update(pan.clone()), pan_input).expect("pan update posted");
    let _ = answer(&mut link);
    wait_for_count(&mut link, 2);
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        ["Fixture Town", "Fixture Town"]
    );

    let mut leave = update(5);
    let mut leave_input = known_input();
    let UiEvent::Update(leave) = &mut leave else {
        unreachable!();
    };
    leave.metrics.points = (400, 240);
    leave.metrics.pixels = PixelSize {
        width: 800,
        height: 480,
    };
    leave_input.pointer_position = Some(PointerPosition {
        x: 401 * 256,
        y: 12 * 256,
    });
    post_after_tick(&mut link, UiEvent::Update(leave.clone()), leave_input)
        .expect("leave update posted");
    let _ = answer(&mut link);
    wait_for_count(&mut link, 3);
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        ["Fixture Town", "Fixture Town", "nil"]
    );
}
