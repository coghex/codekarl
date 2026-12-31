//! Debug action stepping, raw mapper overflow routing, scene hit routing, live scale, and hover suppression tests.

use super::*;

#[test]
fn debug_action_steps_the_persisted_setting_from_the_unfiltered_input_tick() {
    let dir = crate::testing::Dir::new();
    let path = dir.0.join("config.toml");
    std::fs::write(&path, "[debug]\nlevel = 0\n").unwrap();
    let config = crate::config::load(&path).unwrap();
    let settings = crate::settings::Runtime::new(&config, None).unwrap();
    let mut link = CodekarlUi::new(Rc::default()).with_debug_settings(Some(Arc::clone(&settings)));
    let settings_path = config.settings_file.clone().unwrap();
    let input = InputSnapshot {
        actions: vec![action("debug_layer", true, true, false)],
        typed: vec![ck_window::TypedEntry::Backspace],
        ..idle()
    };
    link.input(&tick(input)).expect("input tick is consumed");
    assert_eq!(settings.debug().level, 1);
    let saved = std::fs::read_to_string(&settings_path).unwrap();
    assert!(saved.contains("[debug]\nlevel = 1"));

    link.input(&tick(InputSnapshot {
        actions: vec![action("debug_layer", true, true, false)],
        typed: vec![ck_window::TypedEntry::Backspace],
        ..idle()
    }))
    .expect("second press is consumed");
    assert_eq!(settings.debug().level, 0);
    assert!(
        std::fs::read_to_string(&settings_path)
            .unwrap()
            .contains("[debug]\nlevel = 0")
    );

    link.input(&tick(InputSnapshot {
        actions: vec![action("debug_layer", true, true, false)],
        capture: Some(CaptureResult {
            id: "debug-layer-binding".to_owned(),
            outcome: CaptureOutcome::Binding("F3".to_owned()),
        }),
        ..idle()
    }))
    .expect("captured key is consumed");
    assert_eq!(
        settings.debug().level,
        0,
        "captured F3 is a binding, not an action"
    );
}

#[test]
fn debug_action_steps_with_the_pause_key_block_on_and_warns_once_without_a_layer() {
    let dir = crate::testing::Dir::new();
    let path = dir.0.join("config.toml");
    std::fs::write(&path, "[debug]\nlevel = 0\n").unwrap();
    let config = crate::config::load(&path).unwrap();
    let settings = crate::settings::Runtime::new(&config, None).unwrap();
    let settings_path = config.settings_file.clone().unwrap();
    let (sender, _receiver) = mpsc::channel();
    let controls = SimControls::new(sender);
    controls.set_keys_blocked(true);
    let mut link = CodekarlUi::new(Rc::default())
        .with_debug_settings(Some(Arc::clone(&settings)))
        .with_debug_layer(None)
        .with_sim(SimLink {
            controls,
            slot: SimSlot::new(Arc::new(|| {})),
            time_registered: Arc::new(AtomicBool::new(false)),
            hover_registered: Arc::new(AtomicBool::new(false)),
            select_registered: Arc::new(AtomicBool::new(false)),
            views: Arc::default(),
        });
    let pressed = || InputSnapshot {
        actions: vec![action("debug_layer", true, true, false)],
        typed: vec![ck_window::TypedEntry::Backspace],
        ..idle()
    };
    link.input(&tick(pressed()))
        .expect("F3 reaches the debug setting");
    assert_eq!(
        settings.debug().level,
        1,
        "pause block leaves the debug action"
    );
    assert!(link.state.warned_debug_missing.get());
    assert!(
        std::fs::read_to_string(&settings_path)
            .unwrap()
            .contains("[debug]\nlevel = 1")
    );
    let no_press = tick(idle());
    link.input(&no_press)
        .expect("an input without F3 is consumed");
    assert_eq!(settings.debug().level, 1);
    assert!(
        link.state.warned_debug_missing.get(),
        "missing-layer warning is once-only"
    );
}

#[test]
fn raw_mapper_loss_with_a_retained_up_is_not_a_map_click_after_routing_to_idle() {
    let held = held_ui();
    let (mut link, map, _receiver, marker) = mapped_link(&held);
    let mut mapper = Mapper::new(Bindings::from_entries(Vec::new()).expect("default bindings"));

    mapper.pointer(PointerEvent::Down(marker));
    let first = mapper.snapshot();
    let first_sequence = first.sequence;
    link.input(&tick(first))
        .expect("map Down routes through CK-207");
    mapper.acknowledge(first_sequence);

    // Alternate move/scroll records so the mapper cannot coalesce adjacent moves. The ring loses
    // earlier details while retaining the final Up at the marker.
    for index in 0..=POINTER_CAPACITY {
        let position = PointerPosition {
            x: marker.x + i32::try_from(index % 2).expect("small offset") * 256,
            y: marker.y,
        };
        mapper.pointer(PointerEvent::Move(position));
        mapper.pointer(PointerEvent::Scroll {
            position,
            amount: 0,
            unit: ScrollUnit::Lines,
        });
    }
    mapper.pointer(PointerEvent::Up(marker));
    let lost = mapper.snapshot();
    assert!(
        lost.pointer_overflow,
        "the real mapper reports raw pointer loss"
    );
    assert_eq!(lost.pointer_events.last(), Some(&PointerEvent::Up(marker)));
    let sequence = lost.sequence;
    link.input(&tick(lost))
        .expect("retained events route through CK-207");
    mapper.acknowledge(sequence);

    assert_eq!(
        *link.state.pointer_owner.borrow(),
        GestureOwner::Idle,
        "the final Up leaves no map owner, so CK-207 masks the resync flag"
    );
    assert_eq!(
        crate::map_app::lock(&map).selection(),
        None,
        "raw loss still reaches MapController separately and disqualifies the gesture"
    );
}

#[test]
fn a_published_scene_hit_routes_down_and_up_without_a_map_windowless() {
    let received: Tables = Arc::default();
    let record: HostFunction = {
        let received = Arc::clone(&received);
        Arc::new(move |arguments| {
            if let Some(Some(value)) = arguments.first() {
                received
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(value.clone());
            }
            Ok(Vec::new())
        })
    };
    let held = Harness::new(
        r#"
render.set_hit("fixture_panel", {{x=0, y=0, width=40, height=40}})
frame.on_update(function(update) window.record(update.pointer.events) end)
"#,
        Extras {
            functions: vec![("record", record)],
            extensions: vec![frame_extension()],
            ..Extras::default()
        },
    );
    let regions = held
        .bridge
        .hit_regions()
        .expect("startup completion published the set_hit region with the scene");
    let position = PointerPosition {
        x: 10 * 256,
        y: 12 * 256,
    };
    assert_eq!(regions.key_at(position), Some("fixture_panel"));

    let mut link =
        CodekarlUi::new(held.ui.slot.clone()).with_scene_bridge(Arc::clone(&held.bridge));
    let mut input = idle();
    input.pointer_position = Some(position);
    input.pointer_events = vec![PointerEvent::Down(position), PointerEvent::Up(position)];
    link.input(&tick(input))
        .expect("the pointer tick is consumed");
    link.post(update(1)).expect("the real UI update is posted");
    assert_eq!(answer(&mut link).answer, Answer::Returned);

    let received = received.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(received.len(), 1, "one real UI frame_update callback");
    let ConfigValue::Array(events) = &received[0] else {
        panic!("pointer events array: {:?}", received[0]);
    };
    let observed: Vec<_> = events
        .iter()
        .map(|event| {
            (
                match field(event, "kind") {
                    ConfigValue::String(kind) => kind.as_str(),
                    other => panic!("event kind string: {other:?}"),
                },
                match field(event, "key") {
                    ConfigValue::String(key) => key.as_str(),
                    other => panic!("event key string: {other:?}"),
                },
            )
        })
        .collect();
    assert_eq!(
        observed,
        [("down", "fixture_panel"), ("up", "fixture_panel")]
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one integration case checks scale, cancellation, and relayout together"
)]
fn a_live_scale_change_keeps_the_scene_hit_layout_and_pointer_in_one_update_generation() {
    #[derive(Default)]
    struct Sink(Mutex<Option<ck_render_2d::Snapshot>>);
    impl ck_render_2d::QuadSink for Sink {
        fn publish(&self, snapshot: ck_render_2d::Snapshot) -> Option<ck_render_2d::Snapshot> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .replace(snapshot)
        }
    }

    let received: Tables = Arc::default();
    let record: HostFunction = {
        let received = Arc::clone(&received);
        Arc::new(move |arguments| {
            if let Some(Some(value)) = arguments.first() {
                received
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(value.clone());
            }
            Ok(Vec::new())
        })
    };
    let harness = Harness::new(
        r#"
render.set_hit("probe", {{x=0, y=0, width=40, height=40}})
frame.on_update(function(f)
  if f.sequence == 1 then render.set_hit("probe", {{x=12, y=0, width=40, height=40}}) end
  window.record(f)
end)
"#,
        Extras {
            functions: vec![("record", record)],
            extensions: vec![frame_extension()],
            ..Default::default()
        },
    );
    let bridge = Arc::clone(&harness.bridge);
    let sink = Arc::new(Sink::default());
    bridge
        .attach(
            &WindowDesc {
                title: "scale change".into(),
                width: 640,
                height: 400,
                clear: [0.0; 3],
                unit: SizeUnit::Points,
                resizable: true,
                min: Some((640, 400)),
                pixel_request: Some(PixelRequest {
                    size: (1280, 800),
                    min: Some((1280, 800)),
                }),
            },
            PixelSize {
                width: 2560,
                height: 1600,
            },
            Arc::clone(&sink) as Arc<dyn ck_render_2d::QuadSink>,
        )
        .expect("attach the UI scene at scale 2");
    let mut link = CodekarlUi::new(harness.ui.slot.clone()).with_scene_bridge(Arc::clone(&bridge));
    let point = PointerPosition {
        x: 10 * 256,
        y: 12 * 256,
    };
    let mut down = idle();
    down.pointer_held = true;
    down.pointer_position = Some(point);
    down.pointer_events = vec![PointerEvent::Down(point)];
    let mut first_tick = tick(down);
    first_tick.metrics = WindowMetrics {
        points: (640, 400),
        pixels: PixelSize {
            width: 2560,
            height: 1600,
        },
    };
    link.input(&first_tick)
        .expect("capture the initial hit region");

    bridge.set_ui_scale_limit(Some(3));
    assert!(
        bridge.hit_regions().is_none(),
        "the old layout is retired at the scale boundary"
    );
    let mut transition = tick(idle());
    transition.metrics = first_tick.metrics;
    link.input(&transition).expect("cancel the old capture");
    assert!(
        link.state.awaiting_scene_layout.get(),
        "scale change waits for a relayout"
    );
    let mut before_relayout = idle();
    before_relayout.pointer_held = true;
    before_relayout.pointer_position = Some(point);
    before_relayout.pointer_events = vec![PointerEvent::Down(point)];
    let mut before_relayout_tick = tick(before_relayout);
    before_relayout_tick.metrics = first_tick.metrics;
    link.input(&before_relayout_tick)
        .expect("press before relayout has no current hit region");
    assert!(
        link.state.awaiting_scene_layout.get(),
        "the empty layout has not published since the scale boundary"
    );
    let mut before_relayout_up = idle();
    before_relayout_up.pointer_position = Some(point);
    before_relayout_up.pointer_events = vec![PointerEvent::Up(point)];
    let mut before_relayout_up_tick = tick(before_relayout_up);
    before_relayout_up_tick.metrics = first_tick.metrics;
    link.input(&before_relayout_up_tick)
        .expect("release before relayout has no current hit region");
    let UiEvent::Update(mut frame_update) = update(1) else {
        unreachable!()
    };
    frame_update.metrics = first_tick.metrics;
    link.post(UiEvent::Update(frame_update))
        .expect("deliver the new-scale frame");
    assert_eq!(answer(&mut link).answer, Answer::Returned);

    let tables = received.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(field(&tables[0], "width"), &ConfigValue::Integer(1706));
    let ConfigValue::Table(pointer) = field(&tables[0], "pointer") else {
        panic!("pointer table")
    };
    let ConfigValue::Array(events) = pointer.get("events").expect("pointer events") else {
        panic!("pointer event array")
    };
    assert!(events.iter().any(|event| {
        field(event, "kind") == &ConfigValue::String("down".into())
            && field(event, "key") == &ConfigValue::String("probe".into())
    }));
    assert_eq!(
        events
            .iter()
            .filter(|event| {
                matches!(
                    field(event, "kind"),
                    ConfigValue::String(kind) if kind == "down" || kind == "map_down"
                )
            })
            .count(),
        1,
        "the gap press is not added to the original probe press: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|event| field(event, "kind") == &ConfigValue::String("cancel".into()))
    );
    drop(tables);
    assert_eq!(
        sink.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .unwrap()
            .metrics
            .ui_scale_k,
        Some(3)
    );

    let mut second_down = idle();
    second_down.pointer_held = true;
    second_down.pointer_position = Some(point);
    second_down.pointer_events = vec![PointerEvent::Down(point)];
    let mut second_tick = tick(second_down);
    second_tick.metrics = first_tick.metrics;
    link.input(&second_tick)
        .expect("hit the relaid-out region with new units");
    let UiEvent::Update(mut frame_update) = update(2) else {
        unreachable!()
    };
    frame_update.metrics = first_tick.metrics;
    link.post(UiEvent::Update(frame_update))
        .expect("deliver input after relayout");
    assert_eq!(answer(&mut link).answer, Answer::Returned);
    let tables = received.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(field(&tables[1], "width"), &ConfigValue::Integer(1706));
    let ConfigValue::Table(pointer) = field(&tables[1], "pointer") else {
        panic!("pointer table")
    };
    let ConfigValue::Array(events) = pointer.get("events").expect("pointer events") else {
        panic!("pointer event array")
    };
    assert!(events.iter().any(|event| {
        field(event, "kind") == &ConfigValue::String("down".into())
            && field(event, "key") == &ConfigValue::String("probe".into())
    }));
}

#[test]
fn input_suppresses_map_hover_over_a_published_ui_region_and_restores_it_outside() {
    let mut probe = crate::map_app::tests::hover_controller();
    let pointer = crate::map_app::tests::hover_pointer(&mut probe);
    let left = f64::from(pointer.x) / 256.0;
    let top = f64::from(pointer.y) / 256.0;
    let held = Harness::new(
        &format!(
            "render.set_hit(\"fixture_panel\", {{{{x={left}, y={top}, width=2, height=2}}}})\n"
        ),
        Extras::default(),
    );
    let controller = crate::map_app::tests::hover_controller_with_bridge(Arc::clone(&held.bridge));
    let map = crate::map_app::shared(controller);
    let mut link = CodekarlUi::with_map(held.ui.slot.clone(), Arc::clone(&map))
        .with_scene_bridge(Arc::clone(&held.bridge));

    let mut over_region = idle();
    over_region.pointer_position = Some(pointer);
    over_region.pointer_events = vec![PointerEvent::Move(pointer)];
    link.input(&tick(over_region)).expect("UI hover is routed");
    assert!(
        crate::map_app::lock(&map).hover().is_none(),
        "a published UI region suppresses map hover through input()"
    );

    let mut down = idle();
    down.pointer_position = Some(pointer);
    down.pointer_held = true;
    down.pointer_events = vec![PointerEvent::Down(pointer)];
    link.input(&tick(down)).expect("UI capture starts");
    assert!(crate::map_app::lock(&map).hover().is_none());

    let mut release = idle();
    release.pointer_position = Some(pointer);
    release.pointer_events = vec![PointerEvent::Up(pointer)];
    link.input(&tick(release))
        .expect("UI capture releases over the marker");
    assert_eq!(
        crate::map_app::lock(&map).selection(),
        None,
        "a UI region over a marker owns the whole gesture"
    );

    let outside = PointerPosition {
        x: pointer.x + 3 * 256,
        y: pointer.y,
    };
    let mut leave = idle();
    leave.pointer_position = Some(outside);
    leave.pointer_events = vec![PointerEvent::Up(outside), PointerEvent::Move(outside)];
    link.input(&tick(leave))
        .expect("UI capture ends outside the region");
    assert!(
        crate::map_app::lock(&map).hover().is_some(),
        "map hover resumes after leaving the UI region"
    );
}
