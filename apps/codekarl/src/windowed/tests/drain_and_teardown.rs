//! Post-close drain, unproven teardown, quit bypass, and runtime end-mapping tests.

use super::*;

#[test]
fn a_presenter_failure_with_a_proven_end_is_a_plain_failure() {
    let harness = Harness::new(WINDOW, Extras::default());
    let latch = ResourceLatch::new();
    let outcome = run_with(
        &harness,
        BackendScript::default(),
        PresenterScript {
            first_frame: false,
            fail: Some("the GPU setup failed".to_owned()),
            ..PresenterScript::default()
        },
        &latch,
        DRAIN,
    );
    assert!(
        failed(&outcome.end).contains("the GPU setup failed"),
        "{:?}",
        outcome.end
    );
    assert!(!latch.is_set());
    assert!(!harness.notes.unproven.get());
}

#[test]
fn an_unproven_teardown_keeps_the_latch_and_every_object_and_marks_the_run_incomplete() {
    for end in [
        End::Unproven("the render thread panicked".to_owned()),
        End::Never,
    ] {
        let harness = Harness::new(
            &format!("{WINDOW}\nwindow.on_opened(function() window.close() end)"),
            Extras::default(),
        );
        let latch = ResourceLatch::new();
        let outcome = run_with(
            &harness,
            BackendScript::default(),
            PresenterScript {
                end,
                ..PresenterScript::default()
            },
            &latch,
            DRAIN,
        );
        assert!(
            failed(&outcome.end).contains("unproven"),
            "{:?}",
            outcome.end
        );
        assert!(latch.is_set(), "the latch stays set");
        assert!(harness.notes.unproven.get(), "the run is incomplete");
        assert_eq!(
            &*harness.notes.resource_holders.borrow(),
            &["render thread (unproven presenter end)"],
            "the fake presenter leaves its frames with a named render-thread holder"
        );
        for released in [
            "destroy_window",
            "terminate",
            "backend dropped",
            "presenter dropped",
        ] {
            assert!(
                !outcome.events.iter().any(|event| event == released),
                "{released} must not happen: {:?}",
                outcome.events
            );
        }
    }
}

const CLOSE_THEN_FAIL: &str =
    "window.on_opened(function()\n  window.close()\n  window.hold()\n  error('late failure')\nend)";

#[test]
fn a_callback_that_fails_within_the_drain_after_the_close_still_fails_the_run() {
    let gate = Gate::new();
    let harness = Harness::new(
        &format!("{WINDOW}\n{CLOSE_THEN_FAIL}"),
        Extras {
            functions: vec![("hold", wait_for(&gate))],
            after_wake: None,
            ..Extras::default()
        },
    );
    let latch = ResourceLatch::new();
    let opener = {
        let gate = Arc::clone(&gate);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            gate.open();
        })
    };
    let outcome = run_with(
        &harness,
        BackendScript::default(),
        PresenterScript::default(),
        &latch,
        Duration::from_secs(10),
    );
    opener.join().expect("the opener");
    let message = failed(&outcome.end);
    assert!(message.contains("late failure"), "{message}");
    assert!(message.contains("stack traceback"), "{message}");
    assert_eq!(harness.ui.outstanding(), 0);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the composed close, queued update, detach, drain and negative control are one boundary regression"
)]
fn a_scene_write_from_an_update_queued_behind_close_runs_after_detach_but_late_errors_still_fail() {
    #[expect(
        clippy::too_many_lines,
        reason = "the isolated scenario must keep both run controls and their teardown evidence together"
    )]
    fn run_case(late_error: bool) -> (RunEnd, Vec<String>) {
        let close_gate = Gate::new();
        let frame_gate = Gate::new();
        let close_started = Arc::new(AtomicBool::new(false));
        let late = Arc::new(AtomicBool::new(false));
        let close_wait: HostFunction = {
            let gate = Arc::clone(&close_gate);
            let started = Arc::clone(&close_started);
            Arc::new(move |_| {
                started.store(true, Ordering::SeqCst);
                gate.wait();
                Ok(Vec::new())
            })
        };
        let frame_wait: HostFunction = {
            let gate = Arc::clone(&frame_gate);
            Arc::new(move |_| {
                gate.wait();
                Ok(Vec::new())
            })
        };
        let late_check: HostFunction = {
            let late = Arc::clone(&late);
            Arc::new(move |_| Ok(vec![ck_lua::ConfigValue::Bool(late.load(Ordering::SeqCst))]))
        };
        let finish = if late_error {
            "error('late callback control')".to_owned()
        } else {
            "render.raise_groups({group})".to_owned()
        };
        let script = format!(
            "local group = render.create_group()\n\
             window.on_close_request(function() window.hold_close(); return true end)\n\
             frame.on_update(function()\n\
               if window.is_late() then window.hold_frame(); {finish} end\n\
             end)\n\
             {WINDOW}"
        );
        let service = ck_resources::ResourceService::new(
            ck_resources::ResourceLimits::DEFAULT,
            ck_resources::Mode::Headless,
        )
        .expect("a resource service");
        let harness = Harness::new(
            &script,
            Extras {
                functions: vec![
                    ("hold_close", close_wait),
                    ("hold_frame", frame_wait),
                    ("is_late", late_check),
                ],
                extensions: vec![crate::testing::frame_extension()],
                service: Some(service.clone()),
                ..Extras::default()
            },
        );
        let (env, control) = updating_env(&harness, "[frame]\nupdates_per_second = 60\n");
        control.set(true);
        let latch = ResourceLatch::new();
        let (record, events) = vector_recorder();
        let presenter = FakePresenter::new(
            Arc::clone(&harness.notifier),
            PresenterScript::default(),
            Arc::clone(&record),
        );
        let detached_frame_gate = Arc::clone(&frame_gate);
        let after_detach = move || {
            detached_frame_gate.open();
            false
        };
        let end = run_window_keeping::<FakeBackend, FakePresenter, _>(
            &env,
            {
                let late = Arc::clone(&late);
                let close_started = Arc::clone(&close_started);
                let close_gate = Arc::clone(&close_gate);
                let record = Arc::clone(&record);
                move || {
                    let mut backend = FakeBackend::new(
                        BackendScript {
                            wait_bound: Duration::from_millis(5),
                            ..BackendScript::default()
                        },
                        record,
                    );
                    let pending = Arc::clone(&backend.pending);
                    backend.on_pump = Some(Box::new(move |pass| {
                        if pass == 1 {
                            late.store(true, Ordering::SeqCst);
                            pending
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .push_back(NativeEvent::CloseButton);
                        }
                        if close_started.load(Ordering::SeqCst) {
                            close_gate.open();
                        }
                    }));
                    Ok(backend)
                }
            },
            presenter,
            &latch,
            DRAIN,
            &after_detach,
        );
        service.close();
        let events = events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        (end, events)
    }

    let (end, events) = run_case(false);
    assert_eq!(
        end,
        RunEnd::Finished,
        "a post-detach scene edit is accepted: {events:?}"
    );
    let (control, events) = run_case(true);
    assert!(
        failed(&control).contains("late callback control"),
        "{control:?}; {events:?}"
    );
}

#[test]
fn a_callback_still_running_at_the_drain_bound_is_left_for_the_post_stop_fold() {
    let gate = Gate::new();
    let harness = Harness::new(
        &format!("{WINDOW}\n{CLOSE_THEN_FAIL}"),
        Extras {
            functions: vec![("hold", wait_for(&gate))],
            after_wake: None,
            ..Extras::default()
        },
    );
    let latch = ResourceLatch::new();
    let started = Instant::now();
    let outcome = run_with(
        &harness,
        BackendScript::default(),
        PresenterScript::default(),
        &latch,
        Duration::from_millis(300),
    );
    assert_eq!(outcome.end, RunEnd::Finished, "the run itself closed");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(harness.ui.outstanding_names(), ["opened"]);
    // The stop phase would now run; the callback is released during it and fails.
    gate.open();
    let give_up = Instant::now() + Duration::from_secs(10);
    let late = loop {
        if let Some(message) = harness.ui.take_remaining_failures().into_iter().next() {
            break message;
        }
        assert!(Instant::now() < give_up, "the late failure never arrived");
        thread::sleep(Duration::from_millis(2));
    };
    assert!(late.starts_with("ui callback opened failed: "), "{late}");
    assert!(late.contains("late failure"), "{late}");
}

#[test]
fn the_drain_does_not_wait_once_a_quit_is_requested() {
    let gate = Gate::new();
    let harness = Harness::new(
        &format!("{WINDOW}\n{CLOSE_THEN_FAIL}"),
        Extras {
            functions: vec![("hold", wait_for(&gate))],
            after_wake: None,
            ..Extras::default()
        },
    );
    let latch = ResourceLatch::new();
    harness.quit.store(true, Ordering::SeqCst);
    // The quit is seen at once: the loop never even creates the window, and nothing is outstanding.
    let _ = ok_run(&harness, &latch);
    // Directly: with a call outstanding and the quit flag set, the drain returns at once.
    let mut ui = harness.ui.clone();
    ui.post(UiEvent::Opened).expect("posted");
    let started = Instant::now();
    assert!(drain_late(&harness.quit, &harness.ui, Duration::from_secs(10)).is_empty());
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    gate.open();
}

#[test]
fn the_loop_ends_are_mapped_to_the_runtimes_ends() {
    let harness = Harness::new("", Extras::default());
    let notes = RunNotes::default();
    for (end, wanted) in [
        (LoopEnd::NoWindow, RunEnd::Finished),
        (LoopEnd::Closed, RunEnd::Finished),
        (LoopEnd::Quit, RunEnd::Quit),
        (
            LoopEnd::CallbackFailed {
                message: "ui callback close_request failed: x".to_owned(),
            },
            RunEnd::Failed("ui callback close_request failed: x".to_owned()),
        ),
        (
            LoopEnd::Failed {
                message: "cannot create the window: y".to_owned(),
            },
            RunEnd::Failed("cannot create the window: y".to_owned()),
        ),
        (
            LoopEnd::PresenterFailed {
                message: "the presenter failed: y".to_owned(),
            },
            RunEnd::Failed("the presenter failed: y".to_owned()),
        ),
    ] {
        assert_eq!(run_end(end, &harness.ui, &notes), wanted);
    }
    assert!(!notes.unproven.get());
    let unproven = run_end(
        LoopEnd::Unproven {
            reason: "z".to_owned(),
        },
        &harness.ui,
        &notes,
    );
    assert_eq!(
        unproven,
        RunEnd::Failed("the window teardown is unproven: z".to_owned())
    );
    assert!(notes.unproven.get());
}

#[test]
fn a_presenter_failure_is_not_replaced_by_a_ui_failure_the_link_saw() {
    let ran = Arc::new(AtomicBool::new(false));
    let boom = panic_function(&ran);
    let harness = Harness::new(
        "window.on_opened(function() window.boom() end)",
        Extras {
            functions: vec![("boom", boom)],
            after_wake: None,
            ..Extras::default()
        },
    );
    let mut link = harness.ui.clone();
    link.post(UiEvent::Opened).expect("posted");
    let give_up = Instant::now() + Duration::from_secs(10);
    while !link.is_disconnected() {
        assert!(Instant::now() < give_up, "the UI failure was never seen");
        thread::sleep(Duration::from_millis(1));
    }
    let notes = RunNotes::default();
    // A failure of the UI VM is not the presenter's, and the presenter's failure is not the UI's.
    let ended = run_end(
        LoopEnd::PresenterFailed {
            message: "the presenter failed: y".to_owned(),
        },
        &harness.ui,
        &notes,
    );
    let message = failed(&ended);
    assert!(message.starts_with("the presenter failed: y"), "{message}");
    assert!(
        message.contains("the ui VM also failed: ")
            && message.contains("a host panic in a callback"),
        "{message}"
    );
}
