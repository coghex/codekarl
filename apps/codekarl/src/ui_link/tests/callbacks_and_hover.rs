//! Tests for callback answers, step markers, hover delivery, `game_select` and call-limit full refusal.

use super::*;

#[test]
fn a_close_request_result_is_accepted_only_by_a_first_value_of_true() {
    for (values, wanted) in [
        (vec![Some(ConfigValue::Bool(true))], Answer::Accept),
        (vec![Some(ConfigValue::Bool(false))], Answer::Decline),
        (vec![], Answer::Decline),
        (vec![None], Answer::Decline),
        (
            vec![Some(ConfigValue::String("true".to_owned()))],
            Answer::Decline,
        ),
        (vec![Some(ConfigValue::Integer(1))], Answer::Decline),
        (
            vec![
                Some(ConfigValue::Bool(false)),
                Some(ConfigValue::Bool(true)),
            ],
            Answer::Decline,
        ),
    ] {
        assert_eq!(
            answer_of(&CLOSE, returned(values.clone())),
            wanted,
            "{values:?}"
        );
    }
    assert_eq!(
        answer_of(&CLOSE, CallOutcome::NotRegistered),
        Answer::NotRegistered
    );
    // `opened` maps the same way (the loop ignores Accept and Decline there).
    assert_eq!(
        answer_of(
            &UiEvent::Opened,
            returned(vec![Some(ConfigValue::Bool(true))])
        ),
        Answer::Accept
    );
    assert_eq!(
        answer_of(&UiEvent::Opened, CallOutcome::NotRegistered),
        Answer::NotRegistered
    );
}

#[test]
fn a_failed_callback_keeps_its_name_message_and_traceback() {
    let failed = |event: &UiEvent| {
        answer_of(
            event,
            CallOutcome::Failed {
                message: "main.lua:3: boom".to_owned(),
                traceback: "stack traceback:\n\t[C]: in ?".to_owned(),
            },
        )
    };
    assert_eq!(
        failed(&CLOSE),
        Answer::Failed {
            message:
                "ui callback close_request failed: main.lua:3: boom\nstack traceback:\n\t[C]: in ?"
                    .to_owned()
        }
    );
    assert_eq!(
        failed(&UiEvent::Opened),
        Answer::Failed {
            message: "ui callback opened failed: main.lua:3: boom\nstack traceback:\n\t[C]: in ?"
                .to_owned()
        }
    );
}

#[test]
fn every_event_is_a_posted_call_with_its_arguments() {
    let none = InputStash::default();
    assert_eq!(call_of(&UiEvent::Opened, &none), Ok(("opened", Vec::new())));
    for (source, text) in [(CloseSource::Button, "button"), (CloseSource::Key, "key")] {
        assert_eq!(
            call_of(&UiEvent::CloseRequested { source }, &none),
            Ok(("close_request", vec![ConfigValue::String(text.to_owned())]))
        );
    }
}

/// The next answer, within a bound.
pub(super) fn answer(link: &mut CodekarlUi) -> UiAnswer {
    let give_up = Instant::now() + crate::testing::VM_WAIT;
    loop {
        if let Some(answer) = link.take_answer() {
            return answer;
        }
        assert!(Instant::now() < give_up, "no answer in time");
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_real_vm_accepts_declines_and_defaults_through_the_link() {
    let harness = Harness::new(
        "window.on_close_request(function(source) return source == 'key' end)\n\
         window.on_opened(function() error('opened failed') end)",
        Extras::default(),
    );
    let mut link = harness.ui.clone();
    let button = UiEvent::CloseRequested {
        source: CloseSource::Button,
    };
    let key = UiEvent::CloseRequested {
        source: CloseSource::Key,
    };
    for (event, wanted) in [(button, Answer::Decline), (key, Answer::Accept)] {
        link.post(event.clone()).expect("posted");
        let got = answer(&mut link);
        assert_eq!((got.event, got.answer), (event, wanted));
    }
    link.post(UiEvent::Opened).expect("posted");
    let got = answer(&mut link);
    assert_eq!(got.event, UiEvent::Opened);
    let Answer::Failed { message } = got.answer else {
        panic!("opened should have failed");
    };
    assert!(
        message.starts_with("ui callback opened failed: "),
        "{message}"
    );
    assert!(message.contains("opened failed"), "{message}");
    assert!(message.contains("stack traceback"), "{message}");
    assert_eq!(link.outstanding(), 0);
    assert!(
        !link.is_disconnected(),
        "a failed callback leaves the VM serving"
    );
}

#[test]
fn a_close_callback_step_marker_is_emitted_only_on_the_following_update() {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let record: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |arguments| {
            if let Some(Some(ConfigValue::String(value))) = arguments.first() {
                seen.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(value.clone());
            }
            Ok(Vec::new())
        })
    };
    let harness = Harness::new(
        "local close_pending = false\n\
         window.on_close_request(function()\n\
           window.record('close-callback')\n\
           close_pending = true\n\
           return false\n\
         end)\n\
         frame.on_update(function()\n\
           if close_pending then\n\
             window.record('step-marker')\n\
             close_pending = false\n\
           end\n\
         end)",
        Extras {
            functions: vec![("record", record)],
            extensions: vec![frame_extension()],
            ..Extras::default()
        },
    );
    let mut link = harness.ui.clone();
    let close = UiEvent::CloseRequested {
        source: CloseSource::Key,
    };
    link.post(close.clone()).expect("close request posted");
    let closed = answer(&mut link);
    assert_eq!((closed.event, closed.answer), (close, Answer::Decline));
    assert_eq!(
        &*seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        &["close-callback"],
        "the close callback returned without emitting the driver's next-step marker"
    );

    let update = update(1);
    link.post(update.clone()).expect("following update posted");
    let updated = answer(&mut link);
    assert_eq!((updated.event, updated.answer), (update, Answer::Returned));
    assert_eq!(
        &*seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        &["close-callback", "step-marker"],
        "the marker is emitted only when the next frame update runs"
    );
}

#[test]
fn no_callback_registered_is_the_default_answer() {
    let harness = Harness::new("", Extras::default());
    let mut link = harness.ui.clone();
    link.post(CLOSE).expect("posted");
    assert_eq!(answer(&mut link).answer, Answer::NotRegistered);
}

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

#[test]
fn game_select_delivers_the_latest_current_selection_once_on_registration() {
    let seen: Arc<std::sync::Mutex<Vec<BTreeMap<String, ConfigValue>>>> = Arc::default();
    let record: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |arguments| {
            let Some(Some(ConfigValue::Table(fields))) = arguments.first() else {
                return Err("game_select did not receive its selection table".to_owned());
            };
            seen.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(fields.clone());
            Ok(Vec::new())
        })
    };
    let time_registered = Arc::new(AtomicBool::new(false));
    let hover_registered = Arc::new(AtomicBool::new(false));
    let select_registered = Arc::new(AtomicBool::new(false));
    let harness = Harness::new(
        "game.on_select(function(selection) window.record(selection) end)",
        Extras {
            functions: vec![("record", record)],
            extensions: vec![game_api::extension_with_select(
                Arc::clone(&time_registered),
                Arc::clone(&hover_registered),
                Arc::clone(&select_registered),
                Arc::new(|| {}),
                crate::game::controls::SimControls::new(std::sync::mpsc::channel().0),
            )],
            ..Extras::default()
        },
    );
    let mut controller = crate::map_app::tests::hover_controller();
    crate::map_app::tests::select_fixture(&mut controller);
    assert_eq!(
        controller
            .selection()
            .as_ref()
            .map(|selection| selection.seq),
        Some(1)
    );
    crate::map_app::tests::select_fixture(&mut controller);
    assert_eq!(
        controller
            .selection()
            .as_ref()
            .map(|selection| selection.seq),
        Some(2)
    );
    let map = crate::map_app::shared(controller);
    let (sender, _receiver) = std::sync::mpsc::channel();
    let mut link = CodekarlUi::with_map(harness.ui.slot.clone(), map).with_sim(SimLink {
        views: Arc::default(),
        controls: crate::game::controls::SimControls::new(sender),
        slot: SimSlot::new(Arc::new(|| {})),
        time_registered,
        hover_registered,
        select_registered: Arc::clone(&select_registered),
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    while !select_registered.load(Ordering::SeqCst) {
        let _ = link.take_answer();
        assert!(
            Instant::now() < deadline,
            "on_select registration was not observed"
        );
        thread::yield_now();
    }
    assert!(link.deliver_select());
    while seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_empty()
    {
        let _ = link.take_answer();
        assert!(Instant::now() < deadline, "game_select was not delivered");
        thread::yield_now();
    }
    let calls = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].get("seq"), Some(&ConfigValue::Integer(2)));
    assert_eq!(
        calls[0].get("id"),
        Some(&ConfigValue::String("fixture-town".to_owned()))
    );
    assert_eq!(
        calls[0].get("name"),
        Some(&ConfigValue::String("Fixture Town".to_owned()))
    );
    assert_eq!(
        calls[0].get("kind"),
        Some(&ConfigValue::String("test".to_owned()))
    );
    assert_eq!(calls[0].get("size"), Some(&ConfigValue::Integer(1)));
    assert!(
        !link.deliver_select(),
        "an unchanged sequence is not reposted"
    );
}

#[test]
fn game_select_retries_after_full_and_posts_only_the_latest_selection() {
    let gate = Gate::new();
    let hold: HostFunction = {
        let gate = Arc::clone(&gate);
        Arc::new(move |_| {
            gate.wait();
            Ok(Vec::new())
        })
    };
    let seen = Arc::new(std::sync::Mutex::new(Vec::<i64>::new()));
    let record: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |arguments| {
            let Some(Some(ConfigValue::Table(fields))) = arguments.first() else {
                return Err("game_select did not receive a sequence".to_owned());
            };
            let Some(ConfigValue::Integer(seq)) = fields.get("seq") else {
                return Err("game_select did not receive an integer sequence".to_owned());
            };
            seen.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(*seq);
            Ok(Vec::new())
        })
    };
    let select_registered = Arc::new(AtomicBool::new(false));
    let time_registered = Arc::new(AtomicBool::new(false));
    let hover_registered = Arc::new(AtomicBool::new(false));
    let (sender, _receiver) = std::sync::mpsc::channel();
    let harness = Harness::new(
        "game.on_select(function(selection) window.record(selection) end)\nwindow.on_opened(function() window.hold() end)",
        Extras {
            functions: vec![("hold", hold), ("record", record)],
            extensions: vec![game_api::extension_with_select(
                Arc::clone(&time_registered),
                Arc::clone(&hover_registered),
                Arc::clone(&select_registered),
                Arc::new(|| {}),
                crate::game::controls::SimControls::new(sender.clone()),
            )],
            ..Extras::default()
        },
    );
    let mut controller = crate::map_app::tests::hover_controller();
    crate::map_app::tests::select_fixture(&mut controller);
    crate::map_app::tests::select_fixture(&mut controller);
    let map = crate::map_app::shared(controller);
    let mut link = CodekarlUi::with_map(harness.ui.slot.clone(), map).with_sim(SimLink {
        views: Arc::default(),
        controls: crate::game::controls::SimControls::new(sender),
        slot: SimSlot::new(Arc::new(|| {})),
        time_registered,
        hover_registered,
        select_registered: Arc::clone(&select_registered),
    });

    // Observe callback registration through the public post path, then fill all call places
    // with held callbacks. Selection seq 2 must be retained for a later retry.
    link.post(update(1)).expect("registration update posted");
    for _ in 0..UI_CALL_LIMIT - 1 {
        link.post(UiEvent::Opened)
            .expect("held lifecycle call fits");
    }
    assert_eq!(link.outstanding(), UI_CALL_LIMIT);
    assert!(
        !link.deliver_select(),
        "Full defers, but does not consume, selection"
    );
    gate.open();
    let deadline = Instant::now() + Duration::from_secs(10);
    while link.outstanding() != 0 {
        let _ = link.take_answer();
        assert!(Instant::now() < deadline, "held calls did not drain");
        thread::yield_now();
    }
    while seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_empty()
    {
        let _ = link.take_answer();
        assert!(
            Instant::now() < deadline,
            "retried game_select was not delivered"
        );
        thread::yield_now();
    }
    assert_eq!(
        *seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        [2],
        "only the latest sequence is delivered after Full"
    );
    assert!(
        !link.deliver_select(),
        "the delivered sequence is not duplicated"
    );
}

#[test]
fn posting_beyond_the_call_limit_is_full_and_nothing_is_sent() {
    let gate = Gate::new();
    let hold: HostFunction = {
        let gate = Arc::clone(&gate);
        Arc::new(move |_| {
            gate.wait();
            Ok(Vec::new())
        })
    };
    let harness = Harness::new(
        &format!("{WINDOW}\nwindow.on_opened(function() window.hold() end)"),
        Extras {
            functions: vec![("hold", hold)],
            after_wake: None,
            ..Extras::default()
        },
    );
    let mut link = harness.ui.clone();
    // The limit is 4 calls in flight (a call counts until its result is taken).
    for _ in 0..4 {
        link.post(UiEvent::Opened).expect("within the limit");
    }
    assert_eq!(link.post(UiEvent::Opened), Err(PostError::Full));
    assert_eq!(link.outstanding(), 4, "the refused call was not sent");
    gate.open();
    for _ in 0..4 {
        let _ = answer(&mut link);
    }
    link.post(UiEvent::Opened).expect("room again");
    let _ = answer(&mut link);
}
