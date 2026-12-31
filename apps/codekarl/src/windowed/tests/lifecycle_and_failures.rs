//! Lazy backend forwarding, startup/close lifecycle, presenter failure, and simulation error tests.

use super::*;

#[test]
fn lazy_forwards_mode_resize_and_text_input_calls_after_window_creation() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let backend_calls = Rc::clone(&calls);
    let latch = ResourceLatch::new();
    let mut lazy = Lazy {
        make: Some(move || Ok(RecordingBackend(backend_calls))),
        backend: None,
        latch: &latch,
        deadline: false,
    };

    lazy.create_window(&WindowDesc::default()).unwrap();
    let screen = ScreenSnapshot {
        backing: 1.0,
        screen_points: (1920, 1080),
        visible_points: (1920, 1040),
    };
    let mode = screen.mode_layout(WindowMode::Fullscreen, (1280, 720));
    lazy.set_mode(mode);
    lazy.resize_window((800, 600));
    let pixels = PixelSize {
        width: 2560,
        height: 1440,
    };
    lazy.resize_window_pixels((1280, 720), pixels);
    lazy.set_text_input(true);
    lazy.set_text_input(false);

    assert_eq!(
        *calls.borrow(),
        [
            ForwardedCall::SetMode(mode),
            ForwardedCall::ResizePoints((800, 600)),
            ForwardedCall::ResizePixels((1280, 720), pixels),
            ForwardedCall::SetTextInput(true),
            ForwardedCall::SetTextInput(false),
        ]
    );
}

#[test]
fn a_run_where_the_ui_never_opens_a_window_creates_nothing_and_never_sets_the_latch() {
    let harness = Harness::new("", Extras::default());
    let latch = ResourceLatch::new();
    let outcome = ok_run(&harness, &latch);
    assert_eq!(outcome.end, RunEnd::Finished);
    assert_eq!(
        outcome.latch_during_make, None,
        "the backend was never made"
    );
    assert!(
        outcome
            .events
            .iter()
            .all(|event| event == "presenter dropped"),
        "{:?}",
        outcome.events
    );
    assert!(!latch.is_set());
    assert!(!harness.notes.unproven.get());
}

#[test]
fn an_open_and_a_close_in_the_first_batch_touch_no_backend() {
    let harness = Harness::new(&format!("{WINDOW}\nwindow.close()"), Extras::default());
    let latch = ResourceLatch::new();
    let outcome = ok_run(&harness, &latch);
    assert_eq!(outcome.end, RunEnd::Finished);
    assert_eq!(outcome.latch_during_make, None);
    assert!(!latch.is_set());
}

#[test]
fn a_window_closed_by_the_script_sets_the_latch_before_the_backend_exists_and_clears_it_after_a_proven_end()
 {
    let harness = Harness::new(
        &format!("{WINDOW}\nwindow.on_opened(function() window.close() end)"),
        Extras::default(),
    );
    let latch = ResourceLatch::new();
    let outcome = ok_run(&harness, &latch);
    assert_eq!(outcome.end, RunEnd::Finished, "{:?}", outcome.events);
    assert_eq!(
        outcome.latch_during_make,
        Some(true),
        "the latch is set immediately before the first native object"
    );
    assert!(!latch.is_set(), "a proven teardown clears it");
    let order: Vec<_> = outcome
        .events
        .iter()
        .map(String::as_str)
        .filter(|event| !event.ends_with("dropped"))
        .collect();
    assert_eq!(
        order,
        [
            "create_window",
            "presenter start",
            "presenter stop",
            "destroy_window",
            "terminate"
        ]
    );
    assert!(!harness.notes.unproven.get());
}

#[test]
fn a_quit_during_the_run_ends_it_with_quit_after_a_proven_teardown() {
    let harness = Harness::new(WINDOW, Extras::default());
    let latch = ResourceLatch::new();
    let quit = Arc::clone(&harness.quit);
    let outcome = run_hooked(
        &harness,
        BackendScript::default(),
        PresenterScript::default(),
        &latch,
        DRAIN,
        move |backend| {
            backend.on_pump = Some(Box::new(move |pumps| {
                if pumps >= 2 {
                    quit.store(true, Ordering::SeqCst);
                }
            }));
        },
    );
    assert_eq!(outcome.end, RunEnd::Quit, "{:?}", outcome.events);
    assert!(!latch.is_set());
    assert!(outcome.events.iter().any(|event| event == "destroy_window"));
}

#[test]
fn a_presenter_failure_published_while_stopping_fails_a_proven_close() {
    let harness = Harness::new(
        &format!("{WINDOW}\nwindow.on_opened(function() window.close() end)"),
        Extras::default(),
    );
    let latch = ResourceLatch::new();
    let outcome = run_with(
        &harness,
        BackendScript::default(),
        PresenterScript {
            fail_at_stop: vec!["gpu lost at stop".to_owned()],
            ..PresenterScript::default()
        },
        &latch,
        DRAIN,
    );
    assert_eq!(
        outcome.end,
        RunEnd::Failed("the presenter failed: gpu lost at stop".to_owned()),
        "{:?}",
        outcome.events
    );
    assert!(!latch.is_set(), "the teardown was proven");
    assert!(outcome.events.iter().any(|event| event == "destroy_window"));
    assert!(!harness.notes.unproven.get());
}

#[test]
fn a_presenter_failure_published_while_stopping_fails_a_quit_too() {
    let harness = Harness::new(WINDOW, Extras::default());
    let latch = ResourceLatch::new();
    let quit = Arc::clone(&harness.quit);
    let outcome = run_hooked(
        &harness,
        BackendScript::default(),
        PresenterScript {
            fail_at_end: vec!["gpu lost in the last poll".to_owned()],
            ..PresenterScript::default()
        },
        &latch,
        DRAIN,
        move |backend| {
            backend.on_pump = Some(Box::new(move |pumps| {
                if pumps >= 2 {
                    quit.store(true, Ordering::SeqCst);
                }
            }));
        },
    );
    assert_eq!(
        outcome.end,
        RunEnd::Failed("the presenter failed: gpu lost in the last poll".to_owned()),
        "{:?}",
        outcome.events
    );
    assert!(!latch.is_set());
}

#[test]
fn an_unproven_teardown_with_a_late_presenter_failure_stays_incomplete() {
    let harness = Harness::new(
        &format!("{WINDOW}\nwindow.on_opened(function() window.close() end)"),
        Extras::default(),
    );
    let latch = ResourceLatch::new();
    let outcome = run_with(
        &harness,
        BackendScript::default(),
        PresenterScript {
            fail_at_stop: vec!["gpu lost at stop".to_owned()],
            end: End::Unproven("an unproven GPU wait".to_owned()),
            ..PresenterScript::default()
        },
        &latch,
        DRAIN,
    );
    assert!(
        failed(&outcome.end).starts_with("the window teardown is unproven: "),
        "{:?}",
        outcome.end
    );
    assert!(latch.is_set(), "unproven keeps the latch");
    assert!(harness.notes.unproven.get());
    assert!(!outcome.events.iter().any(|event| event == "destroy_window"));
}

#[test]
fn a_callback_that_raises_ends_the_run_failed_with_its_traceback_after_a_proven_teardown() {
    let harness = Harness::new(
        &format!("{WINDOW}\nwindow.on_opened(function() error('opened exploded') end)"),
        Extras::default(),
    );
    let latch = ResourceLatch::new();
    let outcome = ok_run(&harness, &latch);
    let message = failed(&outcome.end);
    assert!(
        message.starts_with("ui callback opened failed: "),
        "{message}"
    );
    assert!(message.contains("opened exploded"), "{message}");
    assert!(message.contains("stack traceback"), "{message}");
    assert!(!latch.is_set());
    assert!(outcome.events.iter().any(|event| event == "destroy_window"));
    assert!(
        !harness.notes.unproven.get(),
        "a callback failure is not an unproven teardown"
    );
}

#[test]
fn a_terminal_simulation_failure_ends_a_windowed_run_failed_and_is_never_reported_as_a_pause() {
    use crate::game::{
        controls::{Control, SimControls},
        core::Message,
        slot::PauseReason,
        tests::{Faults, Waiter, spawn_test_owner, start},
    };
    use crate::ui_link::SimLink;
    use ck_runtime::Owner;

    let harness = Harness::new(WINDOW, Extras::default());
    let waiter = Arc::new(Waiter::default());
    // A test system raises the terminal flag at the fourth tick, through the core's failure probe.
    let (mut owner, sender, slot) = spawn_test_owner(
        Faults {
            error_at: None,
            end_at: Some(start().hours() + 3),
        },
        &waiter,
        vec![
            Message::Control(Control::Speed(5)),
            Message::Control(Control::TogglePause),
        ],
    );
    waiter.wait_for(|| slot.failure().is_some());
    let mut env = harness.env();
    env.ui = harness.ui.clone().with_sim(SimLink {
        views: Arc::default(),
        controls: SimControls::new(sender),
        slot: Arc::clone(&slot),
        time_registered: Arc::new(AtomicBool::new(false)),
        hover_registered: Arc::new(AtomicBool::new(false)),
        select_registered: Arc::new(AtomicBool::new(false)),
    });
    let latch = ResourceLatch::new();
    let outcome = run_hooked_in(
        &env,
        &harness,
        BackendScript::default(),
        PresenterScript::default(),
        &latch,
        DRAIN,
        |_| {},
    );
    let message = failed(&outcome.end);
    assert!(message.contains("the gameplay VM ended"), "{message}");
    assert!(outcome.events.iter().any(|event| event == "destroy_window"));
    // It is a failure, not a pause.
    assert_ne!(
        slot.latest().expect("a snapshot").paused,
        Some(PauseReason::Error)
    );
    assert!(owner.wait_finished(Duration::from_secs(10)));
}

#[test]
fn the_late_drain_returns_a_failing_game_time_call_and_posts_nothing_new() {
    use std::sync::atomic::AtomicBool;

    use crate::game::controls::SimControls;
    use crate::game::slot::{SimSlot, SimSnapshot};
    use crate::ui_link::SimLink;

    let snapshot = |hour: u8| {
        let date = ck_sim::Date {
            year: 768,
            month: 1,
            day: 1,
            hour,
        };
        SimSnapshot {
            tick: ck_sim::GameTime::from_date(date).unwrap(),
            date,
            speed: ck_sim::Speed::new(1).unwrap(),
            paused: None,
            unsaved: false,
            layers: ck_sim::MapLayers::default(),
            log_choices: ck_sim::LogChoices::default(),
            economy_revision: 0,
            history_revision: 0,
            economy: None,
            expeditions: Arc::new(Vec::new()),
            pop_trade: Arc::new(Vec::new()),
            weather: Arc::new(std::collections::BTreeMap::new()),
            events: Arc::new(Vec::new()),
            events_revision: 0,
            world: 0,
        }
    };
    let registered = Arc::new(AtomicBool::new(false));
    let harness = Harness::new(
        "game.on_time(function(t) error('drain boom') end)",
        Extras {
            extensions: vec![crate::game_api::extension(
                Arc::clone(&registered),
                Arc::new(AtomicBool::new(false)),
                Arc::new(|| {}),
                SimControls::new(std::sync::mpsc::channel().0),
            )],
            ..Extras::default()
        },
    );
    let slot = SimSlot::new(Arc::new(|| {}));
    let (sender, _receiver) = std::sync::mpsc::channel();
    let mut link = harness.ui.clone().with_sim(SimLink {
        views: Arc::default(),
        controls: SimControls::new(sender),
        slot: Arc::clone(&slot),
        time_registered: registered,
        hover_registered: Arc::new(AtomicBool::new(false)),
        select_registered: Arc::new(AtomicBool::new(false)),
    });
    slot.publish(snapshot(1));
    let _ = UiLink::take_answer(&mut link);
    assert_eq!(link.outstanding(), 1, "the delivery was posted");
    // The loop is over. A newer snapshot exists, but the drain only takes results: the failure comes back once, nothing is posted.
    slot.publish(snapshot(2));
    let failures = drain_late(&AtomicBool::new(false), &link, Duration::from_secs(10));
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].starts_with("ui callback game_time failed: "),
        "{failures:?}"
    );
    assert!(failures[0].contains("drain boom"), "{failures:?}");
    assert_eq!(link.outstanding(), 0);
}

#[test]
fn a_backend_that_cannot_be_made_fails_the_run_with_nothing_unproven() {
    let harness = Harness::new(WINDOW, Extras::default());
    let latch = ResourceLatch::new();
    let (record, events) = vector_recorder();
    let presenter = FakePresenter::new(
        Arc::clone(&harness.notifier),
        PresenterScript::default(),
        record,
    );
    let seen = Cell::new(None);
    let end = run_window(
        &harness.env(),
        || {
            seen.set(Some(latch.is_set()));
            Err::<FakeBackend, _>("AppKit refused".to_owned())
        },
        presenter,
        &latch,
        DRAIN,
    );
    assert!(failed(&end).contains("AppKit refused"), "{end:?}");
    assert_eq!(
        seen.get(),
        Some(true),
        "the latch was set before the attempt"
    );
    assert!(
        !latch.is_set(),
        "nothing exists, so the proven end clears it"
    );
    assert!(!harness.notes.unproven.get());
    assert!(
        !events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|event| event == "presenter start")
    );
}

#[test]
fn a_presenter_that_cannot_start_fails_the_run_and_tears_the_window_down() {
    let harness = Harness::new(WINDOW, Extras::default());
    let latch = ResourceLatch::new();
    let outcome = run_with(
        &harness,
        BackendScript::default(),
        PresenterScript {
            start_error: Some("no Metal device".to_owned()),
            ..PresenterScript::default()
        },
        &latch,
        DRAIN,
    );
    assert!(
        failed(&outcome.end).contains("no Metal device"),
        "{:?}",
        outcome.end
    );
    assert!(
        !latch.is_set(),
        "no render thread was spawned, so the cleanup is proven"
    );
    assert!(outcome.events.iter().any(|event| event == "destroy_window"));
    assert!(!harness.notes.unproven.get());
}
