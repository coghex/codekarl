//! Full-place re-arming, hover starvation fairness, and post-loop late failure tests.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end regression proves a busy call drain rearms the changed hover"
)]
fn a_hover_changed_with_full_places_is_rearmed_when_the_drain_also_returns_a_frame_answer() {
    let gate = Gate::new();
    let entered = Arc::new(AtomicBool::new(false));
    let hold: HostFunction = {
        let gate = Arc::clone(&gate);
        let entered = Arc::clone(&entered);
        Arc::new(move |_| {
            entered.store(true, Ordering::SeqCst);
            gate.wait();
            Ok(Vec::new())
        })
    };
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
    let time_registered = Arc::new(AtomicBool::new(false));
    let hover_registered = Arc::new(AtomicBool::new(false));
    let reports = Arc::new(AtomicUsize::new(0));
    let harness = Harness::new(
        "game.on_time(function() window.hold() end)\n\
         game.on_hover(function(h) window.record(h) end)\n\
         frame.on_update(function() end)",
        Extras {
            functions: vec![("hold", hold), ("record", record)],
            extensions: vec![
                frame_extension(),
                game_api::extension(
                    Arc::clone(&time_registered),
                    Arc::clone(&hover_registered),
                    Arc::new(|| {}),
                    crate::game::controls::SimControls::new(std::sync::mpsc::channel().0),
                ),
            ],
            after_wake: Some({
                let reports = Arc::clone(&reports);
                Arc::new(move || {
                    reports.fetch_add(1, Ordering::SeqCst);
                })
            }),
            ..Extras::default()
        },
    );
    let map = crate::map_app::shared(crate::map_app::tests::window_case_hover_controller());
    let slot = SimSlot::new(Arc::new(|| {}));
    let (sender, _receiver) = std::sync::mpsc::channel();
    let mut link =
        CodekarlUi::with_map(harness.ui.slot.clone(), Arc::clone(&map)).with_sim(SimLink {
            views: Arc::default(),
            controls: crate::game::controls::SimControls::new(sender),
            slot: Arc::clone(&slot),
            time_registered,
            hover_registered,
            select_registered: Arc::new(AtomicBool::new(false)),
        });

    // Establish the unchanged nil delivery so the later marker hover is a distinct latest value.
    link.deliver_hover();
    let deadline = Instant::now() + Duration::from_secs(5);
    while seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_empty()
    {
        let _ = link.take_answer();
        assert!(
            Instant::now() < deadline,
            "the baseline nil hover was not delivered"
        );
        thread::yield_now();
    }
    while link.outstanding() > 0 {
        let _ = link.take_answer();
        assert!(
            Instant::now() < deadline,
            "the baseline hover result was not drained"
        );
        thread::yield_now();
    }
    seen.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();

    // Put the frame answer first in the result queue, then use the remaining two places for
    // held game_time calls. Change the controller hover only after those places are full, so
    // time and hover will both be waiting for the one place freed by the frame answer.
    link.post(update(1)).expect("frame update is posted first");
    slot.publish(snapshot_at(1, 1, None));
    link.deliver_updates();
    slot.publish(snapshot_at(2, 1, None));
    link.deliver_updates();
    assert_eq!(link.outstanding(), 3);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !entered.load(Ordering::SeqCst) {
        assert!(
            Instant::now() < deadline,
            "game_time did not enter the hold"
        );
        thread::yield_now();
    }
    let result_baseline = reports.load(Ordering::SeqCst);

    let pointer = PointerPosition {
        x: 200 * 256,
        y: 120 * 256,
    };
    let mut tick = known_tick();
    tick.metrics.points = (400, 240);
    tick.metrics.pixels = PixelSize {
        width: 800,
        height: 480,
    };
    tick.input.pointer_position = Some(pointer);
    tick.input.pointer_events = vec![
        PointerEvent::Scroll {
            position: pointer,
            amount: 15 * 256,
            unit: ScrollUnit::Points,
        },
        PointerEvent::Move(pointer),
    ];
    crate::map_app::lock(&map)
        .update(&tick)
        .expect("the direct controller replay succeeds");
    assert_eq!(
        crate::map_app::lock(&map)
            .hover()
            .as_ref()
            .map(|hover| hover.name.as_str()),
        Some("Fixture Town")
    );
    slot.publish(snapshot_at(3, 1, None));
    assert_eq!(link.outstanding(), 3);

    // No link polling while the owner completes the frame and blocks in game_time.
    gate.open();
    let deadline = Instant::now() + Duration::from_secs(5);
    while reports.load(Ordering::SeqCst) < result_baseline + 2 {
        assert!(
            Instant::now() < deadline,
            "the held game_time calls did not finish"
        );
        thread::yield_now();
    }

    // This intake returns the first frame answer while both time calls remain outstanding.
    // The newer time snapshot and changed hover now compete for exactly one freed place.
    let answer = link
        .take_answer()
        .expect("the first frame update answer is ready");
    assert!(matches!(answer.event, UiEvent::Update(_)));
    let rearmed = link.outstanding_names();
    gate.open();
    assert_eq!(
        rearmed,
        [
            game_api::GAME_TIME,
            game_api::GAME_TIME,
            game_api::GAME_HOVER,
        ],
        "a steady stream of fresh time snapshots must not take the only place ahead of hover"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_empty()
    {
        assert!(
            Instant::now() < deadline,
            "the waiting hover was stranded after intake"
        );
        thread::yield_now();
    }
    assert_eq!(
        seen.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_slice(),
        ["Fixture Town"]
    );
}

#[test]
fn a_stream_of_hover_changes_cannot_starve_a_waiting_game_time_delivery() {
    let time_registered = Arc::new(AtomicBool::new(false));
    let hover_registered = Arc::new(AtomicBool::new(false));
    let harness = Harness::new(
        "game.on_time(function() end)\n\
         game.on_hover(function() end)\n\
         frame.on_update(function() end)",
        Extras {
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
    let map = crate::map_app::shared(crate::map_app::tests::window_case_hover_controller());
    let slot = SimSlot::new(Arc::new(|| {}));
    let (sender, _receiver) = std::sync::mpsc::channel();
    let mut link =
        CodekarlUi::with_map(harness.ui.slot.clone(), Arc::clone(&map)).with_sim(SimLink {
            views: Arc::default(),
            controls: crate::game::controls::SimControls::new(sender),
            slot: Arc::clone(&slot),
            time_registered,
            hover_registered,
            select_registered: Arc::new(AtomicBool::new(false)),
        });

    // The first frame is the ready answer at the head of the VM queue. A marker hover is
    // delivered after it, making time the next fair choice when that frame frees one place.
    link.post(update(1)).expect("first frame is posted");
    let pointer = PointerPosition {
        x: 200 * 256,
        y: 120 * 256,
    };
    let mut marker = known_tick();
    marker.metrics.points = (400, 240);
    marker.metrics.pixels = PixelSize {
        width: 800,
        height: 480,
    };
    marker.input.pointer_position = Some(pointer);
    marker.input.pointer_events = vec![PointerEvent::Move(pointer)];
    crate::map_app::lock(&map)
        .update(&marker)
        .expect("the marker hover is produced");
    link.deliver_updates();
    assert_eq!(link.outstanding_names(), ["frame_update", "game_hover"]);

    link.post(update(3))
        .expect("second frame fills the last place");
    slot.publish(snapshot_at(1, 1, None));

    // Keep changing the latest hover while all places are occupied. The already-posted hover
    // remains in flight, so the latest hover cannot be sent until that result is drained.
    let mut latest = known_tick();
    latest.metrics.points = (400, 240);
    latest.metrics.pixels = PixelSize {
        width: 800,
        height: 480,
    };
    for position in [
        PointerPosition {
            x: 700 * 256,
            y: 400 * 256,
        },
        pointer,
        PointerPosition {
            x: 700 * 256,
            y: 400 * 256,
        },
    ] {
        latest.input.pointer_position = Some(position);
        latest.input.pointer_events = vec![PointerEvent::Move(position)];
        crate::map_app::lock(&map)
            .update(&latest)
            .expect("the latest hover change is valid");
    }
    assert!(crate::map_app::lock(&map).hover().is_none());
    assert_eq!(link.outstanding(), 3);

    let deadline = Instant::now() + Duration::from_secs(5);
    let answer = loop {
        if let Some(answer) = link.take_answer() {
            break answer;
        }
        assert!(
            Instant::now() < deadline,
            "the ready frame answer did not arrive"
        );
        thread::yield_now();
    };
    assert!(matches!(answer.event, UiEvent::Update(_)));
    assert_eq!(
        link.outstanding_names(),
        ["frame_update", game_api::GAME_TIME, "game_hover"],
        "a stream of hover changes must not take the only place ahead of game_time"
    );
}

#[test]
fn a_game_time_failure_met_after_the_loop_is_returned_by_the_late_paths_and_nothing_new_is_posted()
{
    let mut timed = timed(
        "game.on_time(function(t) window.record(t.hour) error('late boom') end)",
        Extras::default(),
    );
    timed.slot.publish(snapshot_at(1, 1, None));
    let _ = timed.link.take_answer();
    let give_up = Instant::now() + Duration::from_secs(10);
    while timed.seen().is_empty() {
        assert!(Instant::now() < give_up, "the call did not run");
        thread::yield_now();
    }
    // The loop is over: a newer snapshot is not posted by the late paths, and the failure is returned once.
    timed.slot.publish(snapshot_at(2, 1, None));
    // The call's result may still be on its way: the fold is repeated until it has it.
    let mut failures = Vec::new();
    while failures.is_empty() {
        failures = timed.link.take_remaining_failures();
        assert!(Instant::now() < give_up, "the failure did not arrive");
        thread::yield_now();
    }
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].starts_with("ui callback game_time failed: "),
        "{failures:?}"
    );
    assert!(failures[0].contains("late boom"), "{failures:?}");
    assert_eq!(timed.link.outstanding(), 0);
    assert_eq!(timed.seen(), ["1"]);
    assert!(timed.link.take_remaining_failures().is_empty());
}
