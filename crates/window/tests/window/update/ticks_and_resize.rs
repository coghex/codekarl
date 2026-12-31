use super::*;

#[test]
fn a_tick_runs_at_each_due_opportunity_while_an_update_is_outstanding_and_a_press_arrives_once() {
    owned(
        module_path!(),
        "a_tick_runs_at_each_due_opportunity_while_an_update_is_outstanding_and_a_press_arrives_once",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let mut rig = Rig::new();
            configure_updates(&mut rig, &clock, 60, Duration::from_millis(20));
            rig.backend.script.push_back(vec![left_press()]);
            // No answer is ever given: the first update stays outstanding for the whole run.
            quit_after_ticks(&mut rig, 5);
            let ran = rig.run_collect_with_clock(&clock);
            assert_eq!(ran.end, LoopEnd::Quit);
            assert_eq!(
                extract_updates(&ran.posts).len(),
                1,
                "no second update is posted while the first is outstanding"
            );
            assert!(ran.ticks.len() >= 5, "{}", ran.ticks.len());
            assert_eq!(
                ran.ticks[0].dt,
                Duration::ZERO,
                "the first tick after activation"
            );
            for tick in &ran.ticks[1..] {
                assert_eq!(
                    tick.dt,
                    Duration::from_nanos(16_666_666),
                    "one period apart"
                );
            }
            // Exactly once: the press reaches the link at one tick, and is never offered again once it was acknowledged.
            let presses = ran
                .ticks
                .iter()
                .flat_map(|tick| tick.input.transitions.iter())
                .filter(|transition| transition.edge == ck_input::Edge::Press)
                .count();
            assert_eq!(presses, 1);
            assert!(ran.ticks[1..].iter().all(|tick| {
                tick.input.transitions.is_empty()
                    && tick
                        .input
                        .actions
                        .iter()
                        .all(|action| !action.pressed && !action.released)
            }));
            assert!(
                ran.ticks[1..].iter().all(|tick| tick
                    .input
                    .actions
                    .iter()
                    .any(|a| a.name == "move_left" && a.held)),
                "the key stays held"
            );
            // The loop woke for the tick's opportunities, not only for the update's.
            assert!(ran.deadlines.iter().flatten().count() >= 4);
        },
    );
}

#[test]
fn opportunities_that_fell_due_together_coalesce_into_one_tick_with_a_capped_dt() {
    owned(
        module_path!(),
        "opportunities_that_fell_due_together_coalesce_into_one_tick_with_a_capped_dt",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let mut rig = Rig::new();
            configure_updates(&mut rig, &clock, 60, Duration::from_millis(20));
            lock(&rig.ui.update_answers).extend(std::iter::repeat_n(Answer::Returned, 4));
            // Five periods (83.3 ms) pass in one step between the first tick and the next pass.
            let fake_clock = clock.clone();
            let ui = Arc::clone(&rig.ui);
            let quit = Arc::clone(&rig.quit);
            let notifier = Arc::clone(&rig.notifier);
            rig.backend.hook = Some(Box::new(move |call| {
                if call.index == 3 {
                    fake_clock.set(fake_clock.after(Duration::from_millis(84)));
                }
                if ui.ticks().len() >= 2 {
                    quit.store(true, Ordering::SeqCst);
                    notifier.wake();
                }
            }));
            let ran = rig.run_collect_with_clock(&clock);
            assert_eq!(ran.end, LoopEnd::Quit);
            assert_eq!(
                ran.ticks.len(),
                2,
                "five periods, one tick: nothing is replayed"
            );
            assert_eq!(
                ran.ticks[1].dt,
                Duration::from_millis(20),
                "capped at [frame] max_delta_seconds"
            );
        },
    );
}

#[test]
fn a_busy_pass_with_nothing_due_runs_no_tick() {
    owned(
        module_path!(),
        "a_busy_pass_with_nothing_due_runs_no_tick",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let mut rig = Rig::new();
            configure_updates(&mut rig, &clock, 60, Duration::from_millis(20));
            // The clock never moves: many passes run (each pump has an event), and only opportunity zero is ever due.
            rig.backend.deadline_hook = None;
            for _ in 0..10 {
                rig.backend
                    .script
                    .push_back(vec![NativeEvent::NeedsDisplay]);
            }
            lock(&rig.ui.update_answers).extend(std::iter::repeat_n(Answer::Returned, 4));
            let pumps = Arc::clone(&rig.backend.pumps);
            let quit = Arc::clone(&rig.quit);
            let notifier = Arc::clone(&rig.notifier);
            rig.backend.hook = Some(Box::new(move |call| {
                if call.index >= 8 {
                    quit.store(true, Ordering::SeqCst);
                    notifier.wake();
                }
            }));
            let ran = rig.run_collect_with_clock(&clock);
            assert_eq!(ran.end, LoopEnd::Quit);
            assert!(lock(&pumps).len() >= 8, "the loop kept passing");
            assert_eq!(ran.ticks.len(), 1, "only the first opportunity fell due");
        },
    );
}

#[test]
fn no_tick_runs_while_unfocused_minimised_zero_sized_or_the_control_is_off() {
    owned(
        module_path!(),
        "no_tick_runs_while_unfocused_minimised_zero_sized_or_the_control_is_off",
        DEADLINE,
        || {
            for case in 0..4 {
                let _scenario = scenario();
                let clock = FakeClock::new();
                let mut rig = Rig::new();
                let control = configure_updates(&mut rig, &clock, 60, Duration::from_millis(20));
                match case {
                    0 => rig.backend.script.push_back(vec![NativeEvent::FocusLost]),
                    1 => rig.backend.script.push_back(vec![NativeEvent::Minimized]),
                    2 => rig.backend.script.push_back(vec![NativeEvent::SizeChanged {
                        points: (0, 0),
                        pixels: PixelSize {
                            width: 0,
                            height: 0,
                        },
                    }]),
                    _ => control.set(false),
                }
                let quit = Arc::clone(&rig.quit);
                let notifier = Arc::clone(&rig.notifier);
                rig.backend.hook = Some(Box::new(move |call| {
                    if call.wait == Wait::UntilEvent {
                        quit.store(true, Ordering::SeqCst);
                        notifier.wake();
                    }
                }));
                let ran = rig.run_collect_with_clock(&clock);
                assert_eq!(ran.end, LoopEnd::Quit, "case {case}");
                assert!(ran.ticks.is_empty(), "case {case}: {}", ran.ticks.len());
                assert!(extract_updates(&ran.posts).is_empty(), "case {case}");
            }
        },
    );
}

#[test]
fn ticks_continue_while_the_link_is_full_after_not_registered_and_with_a_close_outstanding() {
    owned(
        module_path!(),
        "ticks_continue_while_the_link_is_full_after_not_registered_and_with_a_close_outstanding",
        DEADLINE,
        || {
            // A link that refuses every update as full.
            {
                let _scenario = scenario();
                let clock = FakeClock::new();
                let mut rig = Rig::new();
                configure_updates(&mut rig, &clock, 60, Duration::from_millis(20));
                rig.ui.full_update_posts.store(1_000, Ordering::SeqCst);
                quit_after_ticks(&mut rig, 4);
                let ran = rig.run_collect_with_clock(&clock);
                assert_eq!(ran.end, LoopEnd::Quit);
                assert!(
                    extract_updates(&ran.posts).is_empty(),
                    "every post was refused"
                );
                assert!(ran.ticks.len() >= 4);
            }
            // The epoch is suppressed by a NotRegistered answer: no further update, and the ticks go on, woken by their own deadline.
            {
                let _scenario = scenario();
                let clock = FakeClock::new();
                let mut rig = Rig::new();
                configure_updates(&mut rig, &clock, 60, Duration::from_millis(20));
                lock(&rig.ui.update_answers).push_back(Answer::NotRegistered);
                quit_after_ticks(&mut rig, 4);
                let ran = rig.run_collect_with_clock(&clock);
                assert_eq!(ran.end, LoopEnd::Quit);
                assert_eq!(
                    extract_updates(&ran.posts).len(),
                    1,
                    "the suppressed epoch posts no more"
                );
                assert!(ran.ticks.len() >= 4);
            }
            // A close request is outstanding (nobody answers it).
            {
                let _scenario = scenario();
                let clock = FakeClock::new();
                let mut rig = Rig::new();
                configure_updates(&mut rig, &clock, 60, Duration::from_millis(20));
                rig.backend.script.push_back(vec![NativeEvent::CloseButton]);
                lock(&rig.ui.update_answers).extend(std::iter::repeat_n(Answer::Returned, 8));
                quit_after_ticks(&mut rig, 4);
                let ran = rig.run_collect_with_clock(&clock);
                assert_eq!(ran.end, LoopEnd::Quit);
                assert_eq!(
                    ran.posts
                        .iter()
                        .filter(|event| matches!(event, UiEvent::CloseRequested { .. }))
                        .count(),
                    1
                );
                assert!(ran.ticks.len() >= 4);
            }
        },
    );
}

/// The loop's measurement counts the UI cursor only: with ticks running and the UI refusing every post, `delivered` stays zero and
/// `missed` counts each UI opportunity that was replaced by the next, as it did before the ticks existed.
#[test]
fn ticks_do_not_change_what_the_loop_measures_of_the_ui_updates() {
    owned(
        module_path!(),
        "ticks_do_not_change_what_the_loop_measures_of_the_ui_updates",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let metrics = LoopMetrics::new(Arc::new(|| 1_000_000_000));
            metrics
                .request(MetricsWindow {
                    id: 1,
                    start: 1_000_000_000,
                    end: Some(2_000_000_000),
                })
                .expect("a first request");
            let mut rig = Rig::new();
            let updates_cfg = UpdateSettings::new(60, Duration::from_millis(20))
                .expect("valid settings")
                .with_metrics(metrics.clone());
            updates_cfg.control().set(true);
            rig.settings = LoopSettings::default().with_updates(updates_cfg);
            rig.backend.deadline_supported = true;
            let time = clock.clone();
            rig.backend.deadline_hook = Some(Box::new(move |deadline| time.set(deadline)));
            lock(&rig.presenter.reports).push_back(PresenterReport::FirstFrameQueued);
            rig.ui.full_update_posts.store(1_000, Ordering::SeqCst);
            quit_after_ticks(&mut rig, 6);
            let ran = rig.run_collect_with_clock(&clock);
            assert_eq!(ran.end, LoopEnd::Quit);
            assert!(ran.ticks.len() >= 6);
            let window = metrics.snapshot(1).expect("the window is kept").window;
            assert_eq!(
                window.stats.delivered, 0,
                "only accepted posts are deliveries: {window:?}"
            );
            // Every opportunity the refusing UI let pass was replaced by the next and counted once, by its own due time: the ticks add
            // nothing, and they take nothing away (the cursor that consumes them is not the UI cursor).
            let ticks = u64::try_from(ran.ticks.len()).expect("a small count");
            assert_eq!(window.stats.missed, ticks, "{window:?}");
        },
    );
}

#[test]
fn a_failing_input_ends_the_loop_with_its_message_before_any_update_is_posted() {
    owned(
        module_path!(),
        "a_failing_input_ends_the_loop_with_its_message_before_any_update_is_posted",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let mut rig = Rig::new();
            configure_updates(&mut rig, &clock, 60, Duration::from_millis(20));
            rig.backend.script.push_back(vec![left_press()]);
            *lock(&rig.ui.input_failure) = Some("the map update failed".to_owned());
            let ran = rig.run_collect_with_clock(&clock);
            assert_eq!(
                ran.end,
                LoopEnd::CallbackFailed {
                    message: "the map update failed".to_owned()
                }
            );
            assert!(ran.ticks.is_empty(), "the failing tick consumed nothing");
            assert!(extract_updates(&ran.posts).is_empty());
        },
    );
}

#[test]
fn a_size_change_reaches_the_presenter_whole_and_once_before_the_tick_that_carries_it() {
    owned(
        module_path!(),
        "a_size_change_reaches_the_presenter_whole_and_once_before_the_tick_that_carries_it",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let mut rig = Rig::new();
            let update_settings =
                UpdateSettings::new(60, Duration::from_millis(20)).expect("valid settings");
            update_settings.control().set(true);
            rig.settings = LoopSettings::default().with_updates(update_settings);
            rig.backend.deadline_supported = true;
            let fake_time = clock.clone();
            rig.backend.deadline_hook = Some(Box::new(move |deadline| fake_time.set(deadline)));
            lock(&rig.presenter.reports).push_back(PresenterReport::FirstFrameQueued);
            // 640x400 points at 2 pixels a point open; the first pass drains a resize to 900x600 points (1800x1200 pixels).
            rig.backend.script.push_back(vec![NativeEvent::SizeChanged {
                points: (900, 600),
                pixels: PixelSize {
                    width: 1800,
                    height: 1200,
                },
            }]);
            let ui = Arc::clone(&rig.ui);
            let quit = Arc::clone(&rig.quit);
            let notifier = Arc::clone(&rig.notifier);
            rig.backend.hook = Some(Box::new(move |_| {
                if ui.ticks().len() >= 2 {
                    quit.store(true, Ordering::SeqCst);
                    notifier.wake();
                }
            }));
            let ran = rig.run_collect_with_clock(&clock);
            assert_eq!(ran.end, LoopEnd::Quit);
            let sizes: Vec<_> = ran
                .log
                .iter()
                .enumerate()
                .filter(|(_, line)| line.starts_with("presenter.set_size"))
                .collect();
            assert_eq!(sizes.len(), 1, "once: {sizes:?}");
            assert_eq!(
                sizes[0].1,
                "presenter.set_size 900x600 points 1800x1200 pixels"
            );
            let first_tick = ran
                .log
                .iter()
                .position(|line| line.starts_with("ui.input"))
                .expect("a tick was consumed");
            assert!(
                sizes[0].0 < first_tick,
                "the presenter was told before the first tick: {:?}",
                ran.log
            );
            // The tick, and every later one, carries the new size: none is built from the old.
            assert!(
                ran.ticks
                    .iter()
                    .all(|tick| tick.metrics.points == (900, 600)
                        && tick.metrics.pixels
                            == PixelSize {
                                width: 1800,
                                height: 1200,
                            })
            );
        },
    );
}

#[test]
fn fullscreen_bars_and_exact_pixel_resize_reach_the_fake_presenter_and_update_without_window_resize()
 {
    owned(
        module_path!(),
        "fullscreen_bars_and_exact_pixel_resize_reach_the_fake_presenter_and_update_without_window_resize",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let mut rig = Rig::empty();
            rig.writer
                .open(WindowDesc {
                    title: "fullscreen report".to_owned(),
                    width: 400,
                    height: 300,
                    clear: [0.0; 3],
                    resizable: true,
                    ..WindowDesc::default()
                })
                .expect("open resizable window");
            let initial =
                ck_window::WindowMode::Fullscreen.layout((1920, 1080), (1920, 1080), (1280, 800));
            rig.writer
                .set_mode(initial)
                .expect("request fullscreen mode");
            rig.backend.report_mode_sizes = true;
            configure_updates(&mut rig, &clock, 60, Duration::from_millis(20));
            lock(&rig.ui.update_answers).extend(std::iter::repeat_n(Answer::Returned, 4));

            let writer = rig.writer.clone();
            let ui = Arc::clone(&rig.ui);
            let quit = Arc::clone(&rig.quit);
            let notifier = Arc::clone(&rig.notifier);
            rig.backend.hook = Some(Box::new(move |call| {
                if call.index == 1 {
                    writer
                        .resize_pixels(
                            (801, 450),
                            PixelSize {
                                width: 1601,
                                height: 900,
                            },
                        )
                        .expect("queue exact fullscreen resolution");
                }
                if extract_updates(&ui.posted()).len() >= 2 {
                    quit.store(true, Ordering::SeqCst);
                    notifier.wake();
                }
            }));

            let ran = rig.run_collect_with_clock(&clock);
            assert_eq!(ran.end, LoopEnd::Quit);
            assert!(
                ran.log
                    .iter()
                    .any(|line| line == "presenter.set_size 1728x1080 points 1280x800 pixels"),
                "the letterboxed points and drawable pixels reach the presenter: {:#?}",
                ran.log
            );
            assert!(
                ran.log
                    .iter()
                    .any(|line| line == "backend.resize_drawable (1280, 800) -> (1601, 900)"),
                "fullscreen resolution changes the drawable through the fake backend: {:#?}",
                ran.log
            );
            assert!(
                ran.log
                    .iter()
                    .all(|line| !line.starts_with("backend.resize_window ")),
                "fullscreen never asks for a window resize: {:#?}",
                ran.log
            );
            assert!(
                ran.ticks.iter().any(|tick| {
                    tick.metrics.points == (1728, 1080)
                        && tick.metrics.pixels
                            == PixelSize {
                                width: 1280,
                                height: 800,
                            }
                }),
                "the initial report reaches the whole update"
            );
            assert!(
                ran.ticks.iter().any(|tick| {
                    tick.metrics.points == (1920, 1079)
                        && tick.metrics.pixels
                            == PixelSize {
                                width: 1601,
                                height: 900,
                            }
                }),
                "the exact changed pixels reach the later update: {:#?}",
                ran.ticks
            );
        },
    );
}

#[test]
fn a_resize_request_size_change_reaches_the_presenter_and_next_update() {
    owned(
        module_path!(),
        "a_resize_request_size_change_reaches_the_presenter_and_next_update",
        DEADLINE,
        || {
            let _scenario = scenario();
            let clock = FakeClock::new();
            let mut rig = Rig::empty();
            let update_settings =
                UpdateSettings::new(60, Duration::from_millis(20)).expect("valid settings");
            update_settings.control().set(true);
            rig.settings = LoopSettings::default().with_updates(update_settings);
            rig.backend.deadline_supported = true;
            let fake_time = clock.clone();
            rig.backend.deadline_hook = Some(Box::new(move |deadline| fake_time.set(deadline)));
            lock(&rig.presenter.reports).push_back(PresenterReport::FirstFrameQueued);
            rig.writer
                .open(WindowDesc {
                    resizable: true,
                    ..crate::fakes::desc()
                })
                .expect("resizable open");
            // The request is made during the first pass and delivered to the backend after it.
            // The native event on the next pass is the OS's resulting size, in physical pixels.
            rig.backend.script.extend([
                vec![],
                vec![NativeEvent::SizeChanged {
                    points: (960, 720),
                    pixels: PixelSize {
                        width: 1920,
                        height: 1440,
                    },
                }],
            ]);
            let writer = rig.writer.clone();
            let ui = Arc::clone(&rig.ui);
            let quit = Arc::clone(&rig.quit);
            let notifier = Arc::clone(&rig.notifier);
            rig.backend.hook = Some(Box::new(move |call| {
                if call.index == 1 {
                    writer.resize((960, 720)).expect("resize request");
                }
                if ui.ticks().len() >= 2 {
                    quit.store(true, Ordering::SeqCst);
                    notifier.wake();
                }
            }));
            let ran = rig.run_collect_with_clock(&clock);
            assert_eq!(ran.end, LoopEnd::Quit);
            assert!(
                ran.log
                    .iter()
                    .any(|line| line == "backend.resize_window (960, 720)"),
                "the request reached the backend: {:?}",
                ran.log
            );
            assert!(
                ran.log
                    .iter()
                    .any(|line| line == "presenter.set_size 960x720 points 1920x1440 pixels"),
                "the native result reached the presenter: {:?}",
                ran.log
            );
            assert!(
                ran.ticks.iter().any(|tick| {
                    tick.metrics.points == (960, 720)
                        && tick.metrics.pixels
                            == PixelSize {
                                width: 1920,
                                height: 1440,
                            }
                }),
                "the next update carries the native pixel dimensions: {:?}",
                ran.ticks
            );
        },
    );
}
