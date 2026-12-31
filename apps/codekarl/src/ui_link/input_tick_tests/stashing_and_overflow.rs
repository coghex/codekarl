//! Held-UI input stashing, 256-transition overflow, full-queue retry, and callbackless map pan tests.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one held-UI scenario, read top to bottom: ticks while held, the release, the next post"
)]
fn the_map_and_the_time_controls_take_the_input_at_each_tick_while_the_ui_is_held_and_the_ui_gets_all_of_it_after()
 {
    let held = held_ui();
    let (mut link, map, receiver, pointer) = mapped_link(&held);
    // The first update is accepted, and its callback holds the UI VM.
    link.input(&tick(idle())).expect("the first tick");
    link.post(update(1)).expect("the first update");
    wait_entered(&held.entered);
    assert_eq!(link.outstanding(), 1);

    // Hover follows the pointer at the tick, and a pause press reaches the simulation once, at its tick.
    let mut hover = with(idle(), "time_pause", false, true, false);
    hover.transitions = vec![edge("time_pause", Edge::Press)];
    hover.pointer_position = Some(pointer);
    hover.pointer_events = vec![PointerEvent::Move(pointer)];
    link.input(&tick(hover)).expect("a hover tick");
    assert!(
        crate::map_app::lock(&map).hover().is_some(),
        "the hover followed the pointer while the UI was held"
    );
    assert_eq!(
        receiver.try_iter().collect::<Vec<_>>(),
        [Message::Control(Control::TogglePause)],
        "the pause press reached the simulation once, at its tick"
    );

    // Held pan keys move the camera at the tick.
    let before = camera_of(&map);
    let mut pan = with(idle(), "map_pan_left", true, true, false);
    pan.transitions = vec![edge("map_pan_left", Edge::Press)];
    link.input(&tick(pan)).expect("a pan tick");
    let panned = camera_of(&map);
    assert_ne!(
        panned, before,
        "the held pan key moved the camera while the UI was held"
    );

    // A pointer drag pans.
    let moved = PointerPosition {
        x: pointer.x + 40 * 256,
        y: pointer.y,
    };
    let mut drag = with(idle(), "map_pan_left", false, false, true);
    drag.transitions = vec![edge("map_pan_left", Edge::Release)];
    drag.pointer_held = true;
    drag.pointer_position = Some(moved);
    drag.pointer_events = vec![PointerEvent::Down(pointer), PointerEvent::Move(moved)];
    link.input(&tick(drag)).expect("a drag tick");
    let dragged = camera_of(&map);
    assert_ne!(
        dragged, panned,
        "the drag moved the camera while the UI was held"
    );

    // A scroll zooms: one line out, anchored at the pointer.
    let mut scroll = idle();
    scroll.pointer_position = Some(moved);
    scroll.pointer_events = vec![PointerEvent::Scroll {
        position: moved,
        amount: -256,
        unit: ScrollUnit::Lines,
    }];
    link.input(&tick(scroll)).expect("a scroll tick");
    let scrolled = camera_of(&map);
    assert_ne!(
        scrolled, dragged,
        "the scroll zoomed the view while the UI was held"
    );

    // A zoom key changes the view (and the tick carries a reset).
    let mut zoom = with(idle(), "map_zoom_in", true, true, false);
    zoom.transitions = vec![edge("map_zoom_in", Edge::Press)];
    zoom.reset = true;
    link.input(&tick(zoom)).expect("a zoom tick");
    assert_ne!(
        camera_of(&map),
        scrolled,
        "the zoom key changed the view while the UI was held"
    );
    assert_eq!(
        link.outstanding(),
        1,
        "the UI VM is still held, with nothing new posted"
    );

    // The release: the held callback returns, and the next accepted update carries everything the ticks stashed, in order.
    held.gate.open();
    let first = answer(&mut link);
    assert_eq!(first.answer, Answer::Returned);
    link.post(update(2)).expect("the second update");
    let second = answer(&mut link);
    assert_eq!(second.answer, Answer::Returned);
    let tables = held
        .tables
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    assert_eq!(tables.len(), 2);
    assert_eq!(
        transitions_of(&tables[1]),
        [
            ("time_pause".to_owned(), "press".to_owned()),
            ("map_pan_left".to_owned(), "press".to_owned()),
            ("map_pan_left".to_owned(), "release".to_owned()),
            ("map_zoom_in".to_owned(), "press".to_owned()),
        ],
        "every stashed transition, in order, once"
    );
    assert_eq!(flags_of(&tables[1], "map_pan_left"), (false, true, true));
    assert_eq!(flags_of(&tables[1], "map_zoom_in"), (true, true, false));
    assert_eq!(flags_of(&tables[1], "time_pause"), (false, true, false));
    assert!(flag(&tables[1], "reset"), "reset is OR-ed");
    assert!(!flag(&tables[1], "overflow"));

    // The next one carries only new input: no transitions, no latches; the held state stays.
    link.input(&tick(with(idle(), "map_zoom_in", true, false, false)))
        .expect("a quiet tick");
    link.post(update(3)).expect("the third update");
    let _ = answer(&mut link);
    let tables = held
        .tables
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    assert!(transitions_of(&tables[2]).is_empty());
    assert_eq!(flags_of(&tables[2], "map_zoom_in"), (true, false, false));
    assert!(!flag(&tables[2], "reset"));
    assert!(
        receiver.try_iter().next().is_none(),
        "the posts acted on nothing: the time controls took their input at the ticks"
    );
}

#[test]
fn three_hundred_transitions_while_held_keep_the_newest_256_and_set_overflow() {
    let held = held_ui();
    let mut link = held.harness.ui.clone();
    link.input(&tick(idle())).expect("the first tick");
    link.post(update(1)).expect("the first update");
    wait_entered(&held.entered);
    for block in 0..3 {
        let mut input = idle();
        input.transitions = (0..100)
            .map(|index| edge(&format!("t{:03}", block * 100 + index), Edge::Press))
            .collect();
        link.input(&tick(input)).expect("a tick");
    }
    held.gate.open();
    let _ = answer(&mut link);
    link.post(update(2)).expect("the second update");
    let _ = answer(&mut link);
    let tables = held
        .tables
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let kept = transitions_of(&tables[1]);
    assert_eq!(kept.len(), 256);
    assert_eq!(kept[0].0, "t044", "the oldest 44 were dropped");
    assert_eq!(kept[255].0, "t299");
    assert!(flag(&tables[1], "overflow"));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the single scenario verifies refused then accepted posts deliver the same tick exactly once"
)]
fn a_post_refused_as_full_and_then_accepted_delivers_the_stash_once_and_the_controllers_saw_it_once()
 {
    let gate = Gate::new();
    let hold: HostFunction = {
        let gate = Arc::clone(&gate);
        Arc::new(move |_| {
            gate.wait();
            Ok(Vec::new())
        })
    };
    let tables: Tables = Arc::default();
    let record: HostFunction = {
        let tables = Arc::clone(&tables);
        Arc::new(move |arguments| {
            if let Some(Some(value)) = arguments.first() {
                tables
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(value.clone());
            }
            Ok(Vec::new())
        })
    };
    let harness = Harness::new(
        &format!(
            "{WINDOW}\nrender.set_hit(\"panel\", {{{{x=0, y=0, width=40, height=40}}}})\nwindow.on_opened(function() window.hold() end)\nframe.on_update(function(f) window.record(f) end)"
        ),
        Extras {
            functions: vec![("hold", hold), ("record", record)],
            extensions: vec![frame_extension()],
            ..Extras::default()
        },
    );
    let (sender, receiver) = mpsc::channel();
    let mut link = harness
        .ui
        .clone()
        .with_scene_bridge(Arc::clone(&harness.bridge))
        .with_sim(SimLink {
            views: Arc::default(),
            controls: SimControls::new(sender),
            slot: SimSlot::new(Arc::new(|| {})),
            time_registered: Arc::new(AtomicBool::new(false)),
            hover_registered: Arc::new(AtomicBool::new(false)),
            select_registered: Arc::new(AtomicBool::new(false)),
        });
    // Three calls in flight leave only the place reserved for lifecycle posts: an update is refused.
    for _ in 0..3 {
        link.post(UiEvent::Opened).expect("within the limit");
    }
    let mut input = with(idle(), "time_pause", false, true, false);
    input.transitions = vec![edge("time_pause", Edge::Press)];
    let pointer = PointerPosition {
        x: 10 * 256,
        y: 12 * 256,
    };
    input.pointer_position = Some(pointer);
    input.pointer_events = vec![PointerEvent::Down(pointer), PointerEvent::Up(pointer)];
    link.input(&tick(input)).expect("the tick");
    assert_eq!(link.post(update(1)), Err(PostError::Full));
    assert_eq!(
        receiver.try_iter().count(),
        1,
        "the press acted at its tick, though the post was refused"
    );
    gate.open();
    for _ in 0..3 {
        let _ = answer(&mut link);
    }
    link.post(update(2)).expect("accepted");
    let _ = answer(&mut link);
    let tables = tables
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    assert_eq!(tables.len(), 1);
    assert_eq!(
        transitions_of(&tables[0]),
        [("time_pause".to_owned(), "press".to_owned())],
        "the stash arrived once, with the accepted post"
    );
    let ConfigValue::Array(pointer_events) = field(field(&tables[0], "pointer"), "events") else {
        panic!("pointer events array: {:?}", field(&tables[0], "pointer"));
    };
    assert_eq!(
        pointer_events.len(),
        2,
        "the pointer pair is delivered once"
    );
    let kinds: Vec<_> = pointer_events
        .iter()
        .map(|event| match field(event, "kind") {
            ConfigValue::String(kind) => kind.as_str(),
            other => panic!("event kind string: {other:?}"),
        })
        .collect();
    assert_eq!(kinds, ["down", "up"]);
    assert!(pointer_events.iter().all(|event| matches!(
        field(event, "key"),
        ConfigValue::String(key) if key == "panel"
    )));
    assert_eq!(
        receiver.try_iter().count(),
        0,
        "the accepted post acted on nothing more"
    );
}

#[test]
fn with_no_callback_registered_the_map_still_pans_by_keys_and_by_drag() {
    // The UI VM registered no `frame_update`; the registration says so (never published), and the stash keeps nothing but held state.
    let held = held_ui();
    let registration = FrameRegistration::default();
    let (link, map, _receiver, pointer) = mapped_link(&held);
    let mut link = link.with_registration(registration);
    let before = camera_of(&map);
    let mut pan = with(idle(), "map_pan_left", true, true, false);
    pan.transitions = vec![edge("map_pan_left", Edge::Press)];
    link.input(&tick(pan)).expect("a pan tick");
    let panned = camera_of(&map);
    assert_ne!(panned, before, "keys pan without a UI callback");
    let mut drag = idle();
    drag.pointer_held = true;
    drag.pointer_position = Some(PointerPosition {
        x: pointer.x + 40 * 256,
        y: pointer.y,
    });
    drag.pointer_events = vec![
        PointerEvent::Down(pointer),
        PointerEvent::Move(PointerPosition {
            x: pointer.x + 40 * 256,
            y: pointer.y,
        }),
    ];
    link.input(&tick(drag)).expect("a drag tick");
    assert_ne!(camera_of(&map), panned, "a drag pans without a UI callback");
    // Nothing of the events is stashed for a UI that has no callback; the held state is.
    let stash = link.state.stash.borrow();
    assert_eq!(stash.transitions().count(), 0);
    assert!(!stash.overflow() && !stash.reset());
}
