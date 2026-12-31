use super::*;

#[test]
fn focus_minimize_and_zero_size_pause_updates_and_clear_held_input() {
    owned(
        module_path!(),
        "focus_minimize_and_zero_size_pause_updates_and_clear_held_input",
        DEADLINE,
        || {
            let pauses = [
                (NativeEvent::FocusLost, NativeEvent::FocusGained),
                (NativeEvent::Minimized, NativeEvent::Restored),
                (
                    NativeEvent::SizeChanged {
                        points: (0, 0),
                        pixels: PixelSize {
                            width: 0,
                            height: 0,
                        },
                    },
                    NativeEvent::SizeChanged {
                        points: (400, 300),
                        pixels: PixelSize {
                            width: 800,
                            height: 600,
                        },
                    },
                ),
            ];
            for (pause, resume) in pauses {
                let _scenario = scenario();
                let clock = FakeClock::new();
                let mut rig = Rig::new();
                configure_updates(&mut rig, &clock, 60, Duration::from_millis(100));
                rig.backend.script.extend([
                    vec![NativeEvent::Key {
                        key: ck_window::Key::ArrowLeft,
                        down: true,
                        repeat: false,
                    }],
                    vec![pause],
                    vec![resume],
                ]);
                lock(&rig.ui.update_answers).extend([Answer::Returned, Answer::Returned]);
                let fake_clock = clock.clone();
                let ui = Arc::clone(&rig.ui);
                let quit = Arc::clone(&rig.quit);
                let notifier = Arc::clone(&rig.notifier);
                rig.backend.hook = Some(Box::new(move |call| {
                    if call.index == 3 {
                        fake_clock.set(fake_clock.after(Duration::from_secs(5)));
                    }
                    if extract_updates(&ui.posted()).len() >= 2 {
                        quit.store(true, Ordering::SeqCst);
                        notifier.wake();
                    }
                }));
                let ran = rig.run_collect_with_clock(&clock);
                let sent = extract_updates(&ran.posts);
                assert_eq!(sent.len(), 2, "a paused interval admitted no update");
                assert_eq!(sent[0].dt, Duration::ZERO);
                assert_eq!(sent[1].dt, Duration::ZERO, "resume has a fresh time origin");
                assert_eq!(ran.ticks.len(), 2, "a paused interval admitted no tick");
                assert_eq!(
                    ran.ticks[1].dt,
                    Duration::ZERO,
                    "resume has a fresh tick origin"
                );
                assert!(ran.ticks[1].input.reset, "resume reports the input reset");
                assert!(ran.ticks[1].input.transitions.iter().any(|transition| {
                    transition.action == "move_left" && transition.edge == ck_input::Edge::Release
                }));
                assert!(ran.ticks[1].input.actions.iter().any(|action| {
                    action.name == "move_left" && !action.held && action.released
                }));
                assert_eq!(ran.end, LoopEnd::Quit);
            }
        },
    );
}

#[cfg(feature = "test-support")]
#[test]
fn opted_in_test_worker_keeps_updates_after_focus_loss_and_input_still_resets() {
    owned(
        module_path!(),
        "opted_in_test_worker_keeps_updates_after_focus_loss_and_input_still_resets",
        DEADLINE,
        || {
            let _scenario = scenario();
            let _unfocused = ck_window::test_support::allow_updates_while_unfocused();
            let clock = FakeClock::new();
            let mut rig = Rig::new();
            configure_updates(&mut rig, &clock, 60, Duration::from_millis(100));
            rig.backend.script.push_back(vec![
                NativeEvent::Key {
                    key: ck_window::Key::ArrowLeft,
                    down: true,
                    repeat: false,
                },
                NativeEvent::FocusLost,
            ]);
            lock(&rig.ui.update_answers).push_back(Answer::Returned);
            let ui = Arc::clone(&rig.ui);
            let quit = Arc::clone(&rig.quit);
            let notifier = Arc::clone(&rig.notifier);
            rig.backend.hook = Some(Box::new(move |_| {
                if extract_updates(&ui.posted()).len() == 1 {
                    quit.store(true, Ordering::SeqCst);
                    notifier.wake();
                }
            }));

            let ran = rig.run_collect_with_clock(&clock);
            let updates = extract_updates(&ran.posts);
            assert_eq!(updates.len(), 1);
            assert!(
                ran.ticks[0].input.reset,
                "FocusLost still resets held input"
            );
            assert!(ran.ticks[0].input.actions.iter().all(|action| !action.held));
            assert_eq!(ran.end, LoopEnd::Quit);

            let mut minimized = Rig::new();
            let minimized_clock = FakeClock::new();
            configure_updates(
                &mut minimized,
                &minimized_clock,
                60,
                Duration::from_millis(100),
            );
            minimized
                .backend
                .script
                .push_back(vec![NativeEvent::Minimized]);
            let quit = Arc::clone(&minimized.quit);
            let notifier = Arc::clone(&minimized.notifier);
            minimized.backend.hook = Some(Box::new(move |call| {
                if call.wait == Wait::UntilEvent {
                    quit.store(true, Ordering::SeqCst);
                    notifier.wake();
                }
            }));
            let minimized_run = minimized.run_collect_with_clock(&minimized_clock);
            assert!(extract_updates(&minimized_run.posts).is_empty());
            assert!(minimized_run.waits.contains(&Wait::UntilEvent));
            assert_eq!(minimized_run.end, LoopEnd::Quit);
        },
    );
}

#[test]
fn a_full_update_post_neither_repeats_nor_loses_input_edges_which_the_tick_consumed_once() {
    owned(
        module_path!(),
        "a_full_update_post_neither_repeats_nor_loses_input_edges_which_the_tick_consumed_once",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let mut rig = Rig::new();
            configure_updates(&mut rig, &clock, 60, Duration::from_millis(100));
            rig.backend.script.extend([
                vec![NativeEvent::Key {
                    key: ck_window::Key::ArrowLeft,
                    down: true,
                    repeat: false,
                }],
                vec![NativeEvent::Key {
                    key: ck_window::Key::ArrowLeft,
                    down: false,
                    repeat: false,
                }],
            ]);
            rig.ui.full_update_posts.store(1, Ordering::SeqCst);
            lock(&rig.ui.update_answers).extend([Answer::Returned, Answer::Returned]);
            quit_after_updates(&mut rig, 2);
            let ran = rig.run_collect_with_clock(&clock);
            let sent = extract_updates(&ran.posts);
            assert_eq!(sent.len(), 2);
            // The refused post changes nothing about the input: each edge reaches the link at its own tick, exactly once and in
            // order, and the retried update carries no input of its own.
            let edges: Vec<(String, ck_input::Edge)> = ran
                .ticks
                .iter()
                .flat_map(|tick| tick.input.transitions.iter())
                .map(|transition| (transition.action.clone(), transition.edge))
                .collect();
            assert_eq!(
                edges,
                [
                    ("move_left".to_owned(), ck_input::Edge::Press),
                    ("move_left".to_owned(), ck_input::Edge::Release),
                ]
            );
            assert!(
                ran.ticks[0]
                    .input
                    .actions
                    .iter()
                    .any(|action| { action.name == "move_left" && action.pressed && action.held })
            );
            assert!(
                ran.ticks[1].input.actions.iter().any(|action| {
                    action.name == "move_left" && action.released && !action.held
                })
            );
        },
    );
}

#[test]
fn close_is_offered_before_a_due_update_and_full_close_blocks_that_pass_update() {
    owned(
        module_path!(),
        "close_is_offered_before_a_due_update_and_full_close_blocks_that_pass_update",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let mut rig = Rig::new();
            configure_updates(&mut rig, &clock, 60, Duration::from_millis(100));
            rig.backend.script.push_back(vec![NativeEvent::CloseButton]);
            rig.ui.full_close_posts.store(1, Ordering::SeqCst);
            lock(&rig.ui.close_answers).push_back(Answer::Decline);
            lock(&rig.ui.update_answers).push_back(Answer::Returned);
            quit_after_updates(&mut rig, 1);
            let ran = rig.run_collect_with_clock(&clock);
            let close = ran
                .posts
                .iter()
                .position(|event| {
                    matches!(
                        event,
                        UiEvent::CloseRequested {
                            source: CloseSource::Button
                        }
                    )
                })
                .expect("close callback posted");
            let update = ran
                .posts
                .iter()
                .position(|event| matches!(event, UiEvent::Update(_)))
                .expect("update eventually posted after close retry");
            assert!(
                close < update,
                "close precedes the due update: {:?}",
                ran.posts
            );
            assert_eq!(ran.end, LoopEnd::Quit);
        },
    );
}

#[test]
fn not_registered_suppresses_only_the_current_epoch_and_failure_ends_the_loop() {
    owned(
        module_path!(),
        "not_registered_suppresses_only_the_current_epoch_and_failure_ends_the_loop",
        DEADLINE,
        || {
            {
                let _scenario = scenario();
                let clock = FakeClock::new();
                let mut rig = Rig::new();
                configure_updates(&mut rig, &clock, 60, Duration::from_millis(100));
                lock(&rig.ui.update_answers).push_back(Answer::NotRegistered);
                let ui = Arc::clone(&rig.ui);
                let quit = Arc::clone(&rig.quit);
                let notifier = Arc::clone(&rig.notifier);
                rig.backend.hook = Some(Box::new(move |_| {
                    if ui.answers_taken.load(Ordering::SeqCst) > 0 {
                        quit.store(true, Ordering::SeqCst);
                        notifier.wake();
                    }
                }));
                let ran = rig.run_collect_with_clock(&clock);
                assert_eq!(extract_updates(&ran.posts).len(), 1);
                assert_eq!(ran.end, LoopEnd::Quit);
            }
            {
                let _scenario = scenario();
                let clock = FakeClock::new();
                let mut rig = Rig::new();
                configure_updates(&mut rig, &clock, 60, Duration::from_millis(100));
                lock(&rig.ui.update_answers).push_back(Answer::Failed {
                    message: "frame callback failed".to_owned(),
                });
                let ran = rig.run_collect_with_clock(&clock);
                assert_eq!(
                    ran.end,
                    LoopEnd::CallbackFailed {
                        message: "frame callback failed".to_owned()
                    }
                );
            }
        },
    );
}

#[test]
fn enabling_during_an_idle_wait_wakes_the_loop_and_posts_a_zero_delta_update() {
    owned(
        module_path!(),
        "enabling_during_an_idle_wait_wakes_the_loop_and_posts_a_zero_delta_update",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let mut rig = Rig::new();
            let control = configure_updates(&mut rig, &clock, 60, Duration::from_millis(100));
            control.set(false);
            let native = Arc::clone(&rig.backend.native);
            let ui = Arc::clone(&rig.ui);
            let driver_ui = Arc::clone(&ui);
            let quit = Arc::clone(&rig.quit);
            let notifier = Arc::clone(&rig.notifier);
            let driver = thread::spawn(move || {
                native.wait_sleeping(1);
                control.set(true);
                let first = wait_for_update(&driver_ui, 1);
                assert_eq!(first.dt, Duration::ZERO);
                quit.store(true, Ordering::SeqCst);
                notifier.wake();
            });
            let ran = rig.run_collect_with_clock(&clock);
            driver.join().expect("idle-wait driver completed");
            assert_eq!(extract_updates(&ran.posts).len(), 1);
            assert_eq!(ran.end, LoopEnd::Quit);
        },
    );
}

#[test]
fn a_control_change_at_the_sleep_boundary_is_not_lost() {
    owned(
        module_path!(),
        "a_control_change_at_the_sleep_boundary_is_not_lost",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let mut rig = Rig::new();
            let control = configure_updates(&mut rig, &clock, 60, Duration::from_millis(100));
            control.set(false);
            let control_at_wait = control.clone();
            let ui = Arc::clone(&rig.ui);
            let quit = Arc::clone(&rig.quit);
            let notifier = Arc::clone(&rig.notifier);
            let mut changed = false;
            rig.backend.hook = Some(Box::new(move |call| {
                if !changed && call.wait == Wait::UntilEvent {
                    // The fake backend invokes this after the loop selected its idle wait and before
                    // it checks for a queued wake, exercising the sticky-wake side of the boundary.
                    changed = true;
                    control_at_wait.set(true);
                }
                if !extract_updates(&ui.posted()).is_empty() {
                    quit.store(true, Ordering::SeqCst);
                    notifier.wake();
                }
            }));
            let ran = rig.run_collect_with_clock(&clock);
            let updates = extract_updates(&ran.posts);
            assert_eq!(updates.len(), 1);
            assert_eq!(updates[0].dt, Duration::ZERO);
            assert_eq!(ran.end, LoopEnd::Quit);
        },
    );
}

#[test]
fn a_stale_not_registered_answer_does_not_suppress_a_new_epoch() {
    owned(
        module_path!(),
        "a_stale_not_registered_answer_does_not_suppress_a_new_epoch",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let mut rig = Rig::new();
            let control = configure_updates(&mut rig, &clock, 60, Duration::from_millis(100));
            let ui = Arc::clone(&rig.ui);
            let quit = Arc::clone(&rig.quit);
            let notifier = Arc::clone(&rig.notifier);
            let answer_driver = thread::spawn(move || {
                let first = wait_for_update(&ui, 1);
                // Queue the old answer without waking. The registration epoch advances before
                // the loop can consume it, so this specifically tests stale-answer suppression.
                lock(&ui.answers).push_back(UiAnswer {
                    event: UiEvent::Update(first.clone()),
                    answer: Answer::NotRegistered,
                });
                control.set(true);
                let second = wait_for_update(&ui, 2);
                assert_eq!(second.sequence, first.sequence + 1);
                assert_eq!(second.dt, Duration::ZERO);
                quit.store(true, Ordering::SeqCst);
                notifier.wake();
            });
            let ran = rig.run_collect_with_clock(&clock);
            answer_driver.join().expect("stale answer driver completed");
            assert_eq!(extract_updates(&ran.posts).len(), 2);
            assert_eq!(ran.end, LoopEnd::Quit);
        },
    );
}

#[test]
fn disable_drops_a_pending_opportunity_and_reenable_uses_a_fresh_origin() {
    owned(
        module_path!(),
        "disable_drops_a_pending_opportunity_and_reenable_uses_a_fresh_origin",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let mut rig = Rig::new();
            let control = configure_updates(&mut rig, &clock, 60, Duration::from_millis(100));
            let native = Arc::clone(&rig.backend.native);
            let ui = Arc::clone(&rig.ui);
            let quit = Arc::clone(&rig.quit);
            let notifier = Arc::clone(&rig.notifier);
            let run_clock = clock.clone();
            let driver_clock = clock.clone();
            let driver = thread::spawn(move || {
                let first = wait_for_update(&ui, 1);
                control.set(false);
                native.wait_sleeping(1);
                driver_clock.set(driver_clock.after(Duration::from_secs(5)));
                control.set(true);
                // Answer the still-outstanding old update only after the new registration is live.
                ui.answer(UiEvent::Update(first), Answer::Returned);
                let next = wait_for_update(&ui, 2);
                assert_eq!(next.dt, Duration::ZERO);
                quit.store(true, Ordering::SeqCst);
                notifier.wake();
            });
            let ran = rig.run_collect_with_clock(&run_clock);
            driver.join().expect("disable/re-enable driver completed");
            assert_eq!(extract_updates(&ran.posts).len(), 2);
            assert_eq!(ran.end, LoopEnd::Quit);
        },
    );
}

#[test]
fn a_configured_but_disabled_or_unfocused_source_does_not_make_timed_waits() {
    owned(
        module_path!(),
        "a_configured_but_disabled_or_unfocused_source_does_not_make_timed_waits",
        DEADLINE,
        || {
            for focus_loss in [false, true] {
                let _scenario = scenario();
                let clock = FakeClock::new();
                let mut rig = Rig::new();
                let settings = UpdateSettings::new(60, Duration::from_millis(100))
                    .expect("valid update settings");
                if focus_loss {
                    settings.control().set(true);
                    rig.backend.script.push_back(vec![NativeEvent::FocusLost]);
                    lock(&rig.presenter.reports).push_back(PresenterReport::FirstFrameQueued);
                }
                rig.settings = LoopSettings::default().with_updates(settings);
                rig.backend.deadline_supported = true;
                let quit = Arc::clone(&rig.quit);
                let notifier = Arc::clone(&rig.notifier);
                rig.backend.hook = Some(Box::new(move |call| {
                    if call.wait == Wait::UntilEvent {
                        quit.store(true, Ordering::SeqCst);
                        notifier.wake();
                    }
                }));
                let ran = rig.run_collect_with_clock(&clock);
                assert!(extract_updates(&ran.posts).is_empty());
                assert!(ran.deadlines.iter().all(Option::is_none));
                assert!(ran.waits.contains(&Wait::UntilEvent));
                assert_eq!(ran.end, LoopEnd::Quit);
            }
        },
    );
}
