use super::*;

#[test]
fn update_settings_validate_rate_and_representable_periods() {
    assert_eq!(
        UpdateSettings::new(1, Duration::from_millis(1))
            .expect("1 Hz")
            .period(),
        Duration::from_secs(1)
    );
    assert_eq!(
        UpdateSettings::new(1_000, Duration::from_millis(1))
            .expect("1,000 Hz")
            .period(),
        Duration::from_millis(1)
    );
    assert_eq!(
        UpdateSettings::new(0, Duration::from_millis(1))
            .expect_err("zero rate")
            .setting,
        "updates_per_second"
    );
    assert_eq!(
        UpdateSettings::new(1_001, Duration::from_millis(1))
            .expect_err("rate above limit")
            .setting,
        "updates_per_second"
    );
    assert_eq!(
        UpdateSettings::new(60, Duration::ZERO)
            .expect_err("zero delta")
            .setting,
        "max_delta"
    );
}

#[test]
fn a_binding_replacement_takes_effect_as_one_input_tick_snapshot() {
    owned(
        module_path!(),
        "a_binding_replacement_takes_effect_as_one_input_tick_snapshot",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let mut rig = Rig::new();
            let make_bindings = |left: &str, right: &str| {
                Bindings::from_entries([
                    ("time_pause".to_owned(), vec![left.to_owned()]),
                    ("time_speed_1".to_owned(), vec![right.to_owned()]),
                ])
                .expect("valid binding pairs")
            };
            rig.settings = LoopSettings::default().with_bindings(make_bindings("F11", "F12"));
            rig.backend.script.extend([
                vec![NativeEvent::Key {
                    key: ck_window::Key::F11,
                    down: true,
                    repeat: false,
                }],
                Vec::new(),
                vec![
                    NativeEvent::Key {
                        key: ck_window::Key::F10,
                        down: true,
                        repeat: false,
                    },
                    NativeEvent::Key {
                        key: ck_window::Key::F8,
                        down: true,
                        repeat: false,
                    },
                ],
            ]);
            configure_updates(&mut rig, &clock, 60, Duration::from_millis(50));
            lock(&rig.ui.update_answers).extend(std::iter::repeat_n(Answer::Returned, 6));
            let writer = rig.writer.clone();
            let ui = Arc::clone(&rig.ui);
            let quit = Arc::clone(&rig.quit);
            let notifier = Arc::clone(&rig.notifier);
            rig.backend.hook = Some(Box::new(move |call| {
                if call.index == 2 {
                    writer.set_bindings(
                        Bindings::from_entries([
                            ("time_faster".to_owned(), vec!["F10".to_owned()]),
                            ("time_slower".to_owned(), vec!["F8".to_owned()]),
                        ])
                        .expect("valid replacement actions"),
                    );
                }
                if call.index >= 6 && extract_updates(&ui.posted()).len() >= 2 {
                    quit.store(true, Ordering::SeqCst);
                    notifier.wake();
                }
            }));
            let ran = rig.run_collect_with_clock(&clock);
            let ticks = ran.ticks;
            assert!(!ticks.is_empty(), "the scheduled update consumed input");
            let pressed = ticks
                .iter()
                .map(|tick| {
                    tick.input
                        .transitions
                        .iter()
                        .filter(|transition| transition.edge == ck_input::Edge::Press)
                        .map(|transition| transition.action.as_str())
                        .collect::<Vec<_>>()
                })
                .filter(|actions| !actions.is_empty())
                .collect::<Vec<_>>();
            assert!(
                pressed.iter().any(|actions| {
                    actions == &["time_faster", "time_slower"]
                        || actions == &["time_slower", "time_faster"]
                }),
                "the complete replacement is visible in one tick: {pressed:?}; log: {:?}",
                ran.log
            );
        },
    );
}

#[test]
fn unsupported_backend_refuses_updates_before_window_creation_or_pumping() {
    owned(
        module_path!(),
        "unsupported_backend_refuses_updates_before_window_creation_or_pumping",
        DEADLINE,
        || {
            let _scenario = scenario();
            let mut rig = Rig::new();
            rig.settings = LoopSettings::default().with_updates(
                UpdateSettings::new(60, Duration::from_millis(100)).expect("valid settings"),
            );
            let ran = rig.run_collect();
            assert_eq!(
                ran.end,
                LoopEnd::Failed {
                    message: "the update scheduler needs timed waits, which this backend does not provide"
                        .to_owned()
                }
            );
            assert!(!ran.log.iter().any(|line| line == "backend.create_window"));
            assert!(!ran.log.iter().any(|line| line.starts_with("backend.pump")));
        },
    );
}

#[test]
fn active_updates_use_the_deadline_grid_ack_input_and_bound_delta() {
    owned(
        module_path!(),
        "active_updates_use_the_deadline_grid_ack_input_and_bound_delta",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let (ran, posts, deadlines) = {
                let mut rig = Rig::new();
                let update_settings =
                    UpdateSettings::new(60, Duration::from_millis(20)).expect("valid settings");
                let control = update_settings.control();
                control.set(true);
                rig.settings = LoopSettings::default().with_updates(update_settings);
                rig.backend.deadline_supported = true;
                let fake_time = clock.clone();
                rig.backend.deadline_hook = Some(Box::new(move |deadline| fake_time.set(deadline)));
                lock(&rig.presenter.reports).push_back(PresenterReport::FirstFrameQueued);
                rig.backend.script.push_back(vec![NativeEvent::Key {
                    key: ck_window::Key::ArrowLeft,
                    down: true,
                    repeat: false,
                }]);
                lock(&rig.ui.update_answers).extend(std::iter::repeat_n(Answer::Returned, 3));
                let ui = Arc::clone(&rig.ui);
                let quit = Arc::clone(&rig.quit);
                let notifier = Arc::clone(&rig.notifier);
                rig.backend.hook = Some(Box::new(move |_| {
                    if extract_updates(&ui.posted()).len() >= 3 {
                        quit.store(true, Ordering::SeqCst);
                        notifier.wake();
                    }
                }));
                let ui = Arc::clone(&rig.ui);
                let pumps = Arc::clone(&rig.backend.pumps);
                let ran = rig.run_collect_with_clock(&clock);
                (ran, ui.posted(), lock(&pumps).clone())
            };
            let sent = extract_updates(&posts);
            assert_eq!(sent.len(), 3);
            assert_eq!(
                sent.iter().map(|event| event.sequence).collect::<Vec<_>>(),
                [1, 2, 3]
            );
            assert_eq!(sent[0].elapsed, Duration::ZERO);
            assert_eq!(sent[0].dt, Duration::ZERO);
            assert_eq!(sent[1].elapsed, Duration::from_nanos(16_666_666));
            assert_eq!(sent[2].elapsed, Duration::from_nanos(16_666_666));
            // The input is the tick's, consumed once: the first tick carries the press, the next ones nothing.
            assert!(
                ran.ticks.len() >= 3,
                "a tick per update: {}",
                ran.ticks.len()
            );
            assert!(ran.ticks[0].input.transitions.len() > ran.ticks[1].input.transitions.len());
            assert!(
                ran.ticks[0]
                    .input
                    .actions
                    .iter()
                    .any(|action| action.pressed)
            );
            assert!(sent.iter().all(|event| event.metrics.points == (400, 300)));
            assert!(sent.iter().all(|event| event.metrics.pixels
                == PixelSize {
                    width: 800,
                    height: 600
                }));
            assert!(
                deadlines
                    .iter()
                    .filter(|call| call.deadline.is_some())
                    .count()
                    >= 2
            );
            assert_eq!(ran.end, LoopEnd::Quit);
        },
    );
}

#[test]
fn pointer_events_reach_one_scheduled_update_and_idle_state_does_not_repeat_them() {
    owned(
        module_path!(),
        "pointer_events_reach_one_scheduled_update_and_idle_state_does_not_repeat_them",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let (ran, posts) = {
                let mut rig = Rig::new();
                configure_updates(&mut rig, &clock, 60, Duration::from_millis(20));
                rig.backend.script.push_back(vec![
                    NativeEvent::Pointer(PointerEvent::Down(PointerPosition { x: 256, y: 512 })),
                    NativeEvent::Pointer(PointerEvent::ButtonDown {
                        button: ck_window::PointerButton::Middle,
                        position: PointerPosition { x: 300, y: 600 },
                    }),
                    NativeEvent::Pointer(PointerEvent::Move(PointerPosition { x: 768, y: 1024 })),
                    NativeEvent::Pointer(PointerEvent::ButtonUp {
                        button: ck_window::PointerButton::Right,
                        position: PointerPosition { x: 700, y: 900 },
                    }),
                    NativeEvent::Pointer(PointerEvent::Up(PointerPosition { x: 768, y: 1024 })),
                ]);
                lock(&rig.ui.update_answers).extend([Answer::Returned, Answer::Returned]);
                quit_after_updates(&mut rig, 2);
                let ui = Arc::clone(&rig.ui);
                let ran = rig.run_collect_with_clock(&clock);
                (ran, ui.posted())
            };

            let updates = extract_updates(&posts);
            assert_eq!(ran.end, LoopEnd::Quit);
            assert_eq!(updates.len(), 2);
            assert!(ran.ticks.len() >= 2, "{}", ran.ticks.len());
            assert_eq!(
                ran.ticks[0].input.pointer_events,
                [
                    PointerEvent::Down(PointerPosition { x: 256, y: 512 }),
                    PointerEvent::ButtonDown {
                        button: ck_window::PointerButton::Middle,
                        position: PointerPosition { x: 300, y: 600 },
                    },
                    PointerEvent::Move(PointerPosition { x: 768, y: 1024 }),
                    PointerEvent::ButtonUp {
                        button: ck_window::PointerButton::Right,
                        position: PointerPosition { x: 700, y: 900 },
                    },
                    PointerEvent::Up(PointerPosition { x: 768, y: 1024 }),
                ]
            );
            assert!(ran.ticks[1].input.pointer_events.is_empty());
            assert_eq!(
                ran.ticks[1].input.pointer_position,
                Some(PointerPosition { x: 768, y: 1024 })
            );
            assert!(!ran.ticks[1].input.pointer_held);
        },
    );
}

#[test]
fn a_delayed_answer_coalesces_missed_ticks_into_one_update_with_elapsed_delta() {
    owned(
        module_path!(),
        "a_delayed_answer_coalesces_missed_ticks_into_one_update_with_elapsed_delta",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let (ran, posts) = {
                let mut rig = Rig::new();
                let updates_cfg =
                    UpdateSettings::new(60, Duration::from_millis(40)).expect("valid settings");
                updates_cfg.control().set(true);
                rig.settings = LoopSettings::default().with_updates(updates_cfg);
                rig.backend.deadline_supported = true;
                hold_the_clock_for_updates(&mut rig, &clock, 2);
                lock(&rig.presenter.reports).push_back(PresenterReport::FirstFrameQueued);
                let ui = Arc::clone(&rig.ui);
                let quit = Arc::clone(&rig.quit);
                let notifier = Arc::clone(&rig.notifier);
                let time = clock.clone();
                let driver = thread::spawn(move || {
                    let first = wait_for_update(&ui, 1);
                    time.set(time.after(Duration::from_millis(100)));
                    ui.answer(UiEvent::Update(first), Answer::Returned);
                    let second = wait_for_update(&ui, 2);
                    assert_eq!(second.sequence, 2, "missed opportunities were not replayed");
                    assert_eq!(second.elapsed, Duration::from_millis(100));
                    assert_eq!(second.dt, Duration::from_millis(40));
                    ui.answer(UiEvent::Update(second), Answer::Returned);
                    quit.store(true, Ordering::SeqCst);
                    notifier.wake();
                });
                let posts_ui = Arc::clone(&rig.ui);
                let ran = rig.run_collect_with_clock(&clock);
                driver.join().expect("answer driver completed");
                (ran, posts_ui.posted())
            };
            assert_eq!(
                extract_updates(&posts).len(),
                2,
                "one pending opportunity follows the delayed answer"
            );
            assert_eq!(ran.end, LoopEnd::Quit);
        },
    );
}

/// The loop's measurement window counts what the scheduler did, by timestamps (CK-129): a delayed answer at 60 Hz coalesces the
/// five opportunities that fell due between the first update and the answer (at 1/60 s to 5/60 s) into one later update, so the
/// window holds two delivered updates and five missed opportunities, all admitted by their own times inside `[start, end)`.
/// Negative control: counting at the answer (not at the due times), or counting the replayed update as missed, changes the five.
#[test]
fn a_delayed_answer_counts_the_coalesced_opportunities_and_the_delivered_updates_in_the_window() {
    owned(
        module_path!(),
        "a_delayed_answer_counts_the_coalesced_opportunities_and_the_delivered_updates_in_the_window",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            // The instrumentation's clock reads one second at the loop's first boundary; the fake clock's instants map from there.
            let metrics = LoopMetrics::new(Arc::new(|| 1_000_000_000));
            metrics
                .request(MetricsWindow {
                    id: 1,
                    start: 1_000_000_000,
                    end: Some(2_000_000_000),
                })
                .expect("a first request");
            let mut rig = Rig::new();
            let updates_cfg = UpdateSettings::new(60, Duration::from_millis(40))
                .expect("valid settings")
                .with_metrics(metrics.clone());
            updates_cfg.control().set(true);
            rig.settings = LoopSettings::default().with_updates(updates_cfg);
            rig.backend.deadline_supported = true;
            // The clock stops at update 2's post, so answering it cannot make a third deadline due before quit.
            hold_the_clock_for_updates(&mut rig, &clock, 2);
            lock(&rig.presenter.reports).push_back(PresenterReport::FirstFrameQueued);
            let ui = Arc::clone(&rig.ui);
            let quit = Arc::clone(&rig.quit);
            let notifier = Arc::clone(&rig.notifier);
            let time = clock.clone();
            let driver = thread::spawn(move || {
                let first = wait_for_update(&ui, 1);
                time.set(time.after(Duration::from_millis(100)));
                ui.answer(UiEvent::Update(first), Answer::Returned);
                let second = wait_for_update(&ui, 2);
                ui.answer(UiEvent::Update(second), Answer::Returned);
                quit.store(true, Ordering::SeqCst);
                notifier.wake();
            });
            let ran = rig.run_collect_with_clock(&clock);
            driver.join().expect("answer driver completed");
            assert_eq!(ran.end, LoopEnd::Quit);
            let window = metrics.snapshot(1).expect("the window is kept").window;
            assert_eq!(
                window.adopted_at,
                Some(1_000_000_000),
                "adopted at the loop's first boundary"
            );
            assert!(!window.late_adopted);
            assert_eq!(window.stats.delivered, 2, "{window:?}");
            assert_eq!(window.stats.missed, 5, "{window:?}");
            assert_eq!(window.outside, 0, "everything lies inside the window");
        },
    );
}

/// The loop's progress fence (CK-129 review F2): the opportunities that fell due after the loop's last pass and before the window's end
/// are counted when the teardown examines the schedule once more, and the window is not final until then. The pump hook ends the run;
/// the presenter's stop, where the application takes the window's end, finds the clock 100 ms past the loop's last examination of its
/// schedule, and the five opportunities due at 1/60 s .. 5/60 s lie in the window `[10 ms, 90 ms)`: only the teardown's examination
/// can count them. Before it, a read past the end on the clock is still incomplete; after it, the counts are exact and stable.
#[test]
fn the_teardown_counts_the_opportunities_due_since_the_last_pass_and_the_window_is_final_only_then()
{
    owned(
        module_path!(),
        "the_teardown_counts_the_opportunities_due_since_the_last_pass_and_the_window_is_final_only_then",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let uptime = Arc::new(AtomicU64::new(1_000_000_000));
            let reader = Arc::clone(&uptime);
            let metrics = LoopMetrics::new(Arc::new(move || reader.load(Ordering::SeqCst)));
            metrics
                .request(MetricsWindow {
                    id: 1,
                    start: 1_010_000_000,
                    end: Some(1_090_000_000),
                })
                .expect("a request");
            let mut rig = Rig::new();
            let updates_cfg = UpdateSettings::new(60, Duration::from_millis(40))
                .expect("valid settings")
                .with_metrics(metrics.clone());
            updates_cfg.control().set(true);
            rig.settings = LoopSettings::default().with_updates(updates_cfg);
            rig.backend.deadline_supported = true;
            let time = clock.clone();
            rig.backend.deadline_hook = Some(Box::new(move |deadline| time.set(deadline)));
            lock(&rig.presenter.reports).push_back(PresenterReport::FirstFrameQueued);
            let ui = Arc::clone(&rig.ui);
            let quit = Arc::clone(&rig.quit);
            let notifier = Arc::clone(&rig.notifier);
            let time = clock.clone();
            let probe = metrics.clone();
            let during = Arc::new(Mutex::new(None));
            let seen = Arc::clone(&during);
            // The first update is posted and never answered. When the loop begins its teardown, the presenter's stop is where the
            // application takes the window's end: 100 ms have passed since the loop's last pass, and the instrumentation's clock is
            // past the window's end. The window is read from inside the stop, before the loop has examined its schedule again.
            rig.presenter.on_stop = Some(Box::new(move || {
                time.set(time.after(Duration::from_millis(100)));
                uptime.store(2_000_000_000, Ordering::SeqCst);
                let reading = probe.read(1, Duration::from_millis(30)).expect("kept");
                *lock(&seen) = Some((reading.complete, reading.window.stats.missed));
            }));
            rig.backend.hook = Some(Box::new(move |_| {
                if !extract_updates(&ui.posted()).is_empty() {
                    quit.store(true, Ordering::SeqCst);
                    notifier.wake();
                }
            }));
            let ran = rig.run_collect_with_clock(&clock);
            assert_eq!(ran.end, LoopEnd::Quit);
            let (complete_before, missed_before) = lock(&during).take().expect("the hook ran");
            assert!(
                !complete_before,
                "past the end on the clock but the loop has not accounted through it"
            );
            assert_eq!(
                missed_before, 0,
                "the last pass only captured the opportunity at 1/60 s, which is missed only once a later one replaces it"
            );
            let reading = metrics.read(1, Duration::from_millis(30)).expect("kept");
            assert!(reading.complete, "the teardown accounted through the end");
            assert_eq!(
                reading.window.stats.missed, 5,
                "1/60 s .. 5/60 s, each by its own due time: {:?}",
                reading.window
            );
            assert_eq!(
                reading.window.stats.delivered, 0,
                "the one update was posted at 0, before the window"
            );
            let again = metrics.read(1, Duration::from_millis(30)).expect("kept");
            assert_eq!(again.window.stats.missed, 5, "stable once final");
        },
    );
}

#[test]
fn equal_held_action_displacement_is_independent_of_the_update_rate() {
    owned(
        module_path!(),
        "equal_held_action_displacement_is_independent_of_the_update_rate",
        DEADLINE,
        || {
            let mut displacements = Vec::new();
            for rate in [30, 60, 120] {
                let _scenario = scenario();
                let clock = FakeClock::new();
                let mut rig = Rig::new();
                configure_updates(&mut rig, &clock, rate, Duration::from_millis(100));
                rig.backend.script.push_back(vec![NativeEvent::Key {
                    key: ck_window::Key::ArrowLeft,
                    down: true,
                    repeat: false,
                }]);
                let updates = usize::try_from(rate).expect("rate fits") + 1;
                lock(&rig.ui.update_answers).extend(std::iter::repeat_n(Answer::Returned, updates));
                quit_after_updates(&mut rig, updates);
                let ran = rig.run_collect_with_clock(&clock);
                let sent = extract_updates(&ran.posts);
                assert_eq!(sent.len(), updates);
                // The displacement is integrated over the input ticks (the map's input), at each tick's dt.
                assert!(
                    ran.ticks[0].input.actions.iter().any(|action| {
                        action.name == "move_left" && action.held && action.pressed
                    })
                );
                let position = ran
                    .ticks
                    .iter()
                    .filter(|tick| {
                        tick.input
                            .actions
                            .iter()
                            .any(|action| action.name == "move_left" && action.held)
                    })
                    .map(|tick| 3.5 * tick.dt.as_secs_f64())
                    .sum::<f64>();
                displacements.push((rate, position));
            }
            let (slow_rate, slow) = displacements[0];
            for (rate, position) in displacements.into_iter().skip(1) {
                let tolerance = 3.5 / f64::from(rate);
                assert!(
                    (position - slow).abs() <= tolerance,
                    "held action displacement differs at {slow_rate} Hz ({slow}) and {rate} Hz ({position})"
                );
            }
            assert!(
                (slow - 3.5).abs() < 3.5 / 30.0,
                "one second at 30 Hz: {slow}"
            );
        },
    );
}
