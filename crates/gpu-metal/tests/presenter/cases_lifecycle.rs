use super::cases_core::{
    deterministic_redraw, first_frame, handle_drop_never_blocks, ownership, pixel_size,
    proven_teardown_abandoned_drawable, proven_teardown_minimised, proven_teardown_visible,
    readback, redraw_on_demand, start_failure, the_minimise_helpers_address_the_rigs_window,
    unproven_after_a_panic, unproven_after_a_panic_whose_payload_drop_panics,
    unproven_when_the_budget_expires,
};
use super::{
    Arc, AssertUnwindSafe, AtomicI32, AtomicUsize, BOUND, CaseSet, CleanupResult, Duration,
    ErrorPoll, ExitCode, FORWARDING_FIXTURE_PREFIX, Instant, MetalPresenter, NeverComplete,
    Ordering, PauseSite, PresenterReport, Probes, Rig, TestHooks, WORKER_STARTED, activation_watch,
    await_presented, bindless, catch_unwind, checker_loaded, ck_t_dropped_keys,
    ck_t_violate_main_thread, end, env, instanced, map, metrics, quad, reports_until, scene,
    thread, typing,
};

/// A fault injected into a presenter's hooks.
pub(super) type Injection = fn(&mut TestHooks);

/// Frame failures: each reports `Failed`, draws nothing more, and ends `Proven` once its tokens arrive.
pub(super) fn frame_failures() {
    let mut rig = Rig::open();
    let faults: [(&str, Injection); 5] = [
        ("nil command buffer", |hooks| {
            hooks.nil_command_buffer_frames = 1;
        }),
        ("nil render pass", |hooks| hooks.nil_render_pass_frames = 1),
        ("nil encoder", |hooks| hooks.nil_encoder_frames = 1),
        ("partial encoding", |hooks| {
            hooks.partial_encoding_frames = 1;
        }),
        ("error completion", |hooks| {
            hooks.error_completion_frames = 1;
        }),
    ];
    for (name, inject) in faults {
        let probes = Probes::new();
        let mut hooks = probes.hooks();
        inject(&mut hooks);
        let mut presenter = probes.start_ok(&rig, hooks);
        let mut reports = Vec::new();
        assert!(
            rig.pump_until(BOUND, || {
                while let Some(report) = presenter.take_report() {
                    reports.push(report);
                }
                reports
                    .iter()
                    .any(|report| matches!(report, PresenterReport::Failed { .. }))
            }),
            "{name}: Failed"
        );
        let committed = probes.frames();
        presenter.set_clear([0.9, 0.9, 0.1]);
        presenter.request_redraw();
        rig.pump_for(Duration::from_millis(300));
        assert_eq!(
            probes.frames(),
            committed,
            "{name}: nothing more is drawn after Failed"
        );
        assert_eq!(probes.observer.drawable_refs(), 0, "{name}");
        await_presented(&mut rig, &probes.observer);
        let result = end(&mut rig, &mut presenter);
        assert_eq!(
            result,
            CleanupResult::Proven,
            "{name}: ends Proven once its tokens arrive"
        );
        let observer = &probes.observer;
        assert_eq!(
            observer.presented_handlers_run(),
            observer.drawables_acquired(),
            "{name}"
        );
        assert_eq!(
            observer.completion_handlers_run(),
            observer.committed(),
            "{name}"
        );
    }
}

/// The stop deadline is absolute: a stop that arrives while `nextDrawable` is blocked shares the budget
/// with the acquisition, and a repeated stop does not extend it.
pub(super) fn stop_deadline() {
    // The budget, when the second stop is made, and when the blocked acquisition is let go (after the
    // budget ran out), all counted from the first stop.
    const BUDGET: Duration = Duration::from_millis(500);
    const SECOND_STOP_AT: Duration = Duration::from_millis(350);
    const RELEASED_AT: Duration = Duration::from_millis(600);
    let mut rig = Rig::open();
    rig.keep_alive = true;
    let probes = Probes::new();
    // The very first frame is held before `nextDrawable`, so the acquisition is what the stop finds.
    let hold = Arc::new(AtomicI32::new(1));
    let hooks = TestHooks {
        hold_next_drawable: Some(Arc::clone(&hold)),
        never_complete: NeverComplete::Everything,
        stop_budget: Some(BUDGET),
        ..probes.hooks()
    };
    let mut presenter = probes.start_ok(&rig, hooks);
    rig.pump_for(Duration::from_millis(150));
    assert_eq!(
        probes.observer.drawables_acquired(),
        0,
        "the acquisition is blocked"
    );
    let stopped = Instant::now();
    presenter.request_stop();
    rig.pump_for(SECOND_STOP_AT);
    presenter.request_stop();
    rig.pump_for(RELEASED_AT.saturating_sub(stopped.elapsed()));
    let released = stopped.elapsed();
    hold.store(0, Ordering::SeqCst);
    let mut result = None;
    assert!(rig.pump_until(BOUND, || {
        result = presenter.poll_end(Duration::ZERO);
        result.is_some()
    }));
    let took = stopped.elapsed();
    assert!(
        matches!(result, Some(CleanupResult::Unproven { .. })),
        "{result:?}: the tokens never arrive"
    );
    // One deadline, set by the first stop, covers the blocked acquisition and the teardown: once the
    // acquisition was let go (after the deadline) nothing was left to wait for. A fresh budget would have
    // kept the thread for another 500 ms, and a second stop that moved the deadline for 350 ms more.
    assert!(
        took < released + Duration::from_millis(150),
        "ended after {took:?}, the acquisition was released at {released:?}"
    );
    assert_eq!(probes.observer.holders_released(), 0);
}

/// One frame in flight: while the previous command buffer has not completed, a wanted redraw stays
/// pending and nothing more is committed.
pub(super) fn one_frame_in_flight() {
    let mut rig = Rig::open();
    rig.keep_alive = true;
    let probes = Probes::new();
    let hooks = TestHooks {
        never_complete: NeverComplete::Everything,
        stop_budget: Some(Duration::from_millis(200)),
        ..probes.hooks()
    };
    let mut presenter = probes.start_ok(&rig, hooks);
    assert!(rig.pump_until(BOUND, || probes.frames() >= 1));
    for step in 0..5_u8 {
        presenter.set_clear([f32::from(step) / 5.0, 0.4, 0.4]);
        presenter.request_redraw();
    }
    rig.pump_for(Duration::from_millis(500));
    assert_eq!(
        probes.frames(),
        1,
        "the first command buffer never completed: nothing more is committed"
    );
    assert_eq!(probes.observer.command_buffers_in_flight_max(), 1);
    assert!(matches!(
        end(&mut rig, &mut presenter),
        CleanupResult::Unproven { .. }
    ));
}

pub(super) fn failure_count(reports: &[PresenterReport]) -> usize {
    reports
        .iter()
        .filter(|report| matches!(report, PresenterReport::Failed { .. }))
        .count()
}

/// Collects what is left to take after a presenter ended.
pub(super) fn rest(presenter: &MetalPresenter, reports: &mut Vec<PresenterReport>) {
    while let Some(report) = presenter.take_report() {
        reports.push(report);
    }
}

/// A presenter whose first frame completes with an error, started with `error_poll`; returns once that
/// frame was committed and its completion handler ran (so the token is set), with only the first-frame
/// report taken.
pub(super) fn presenter_with_a_failed_completion(
    rig: &mut Rig,
    probes: &Probes,
    error_poll: ErrorPoll,
    seen: Option<Arc<AtomicI32>>,
) -> (MetalPresenter, Vec<PresenterReport>) {
    let hooks = TestHooks {
        error_completion_frames: 1,
        error_poll,
        outstanding_seen: seen,
        ..probes.hooks()
    };
    let presenter = probes.start_ok(rig, hooks);
    assert!(
        rig.pump_until(BOUND, || probes.observer.completion_handlers_run() >= 1),
        "the completion handler ran"
    );
    // The handler sets its token a moment after it counts itself.
    rig.pump_for(Duration::from_millis(200));
    let mut reports = Vec::new();
    assert!(reports_until(rig, &presenter, &mut reports, 1));
    (presenter, reports)
}

/// B1. A command buffer's completion error is never lost, however the completion falls between the
/// operations that look at tokens, and it is reported exactly once, drawing nothing more.
pub(super) fn completion_error_never_lost() {
    let mut rig = Rig::open();

    // (a) The completion has arrived, then the thread asks whether anything is outstanding (which used to
    // drop the buffer and its error), then it polls.
    let probes = Probes::new();
    let seen = Arc::new(AtomicI32::new(-1));
    let (mut presenter, mut reports) = presenter_with_a_failed_completion(
        &mut rig,
        &probes,
        ErrorPoll::OutstandingFirst,
        Some(Arc::clone(&seen)),
    );
    assert!(
        reports_until(&mut rig, &presenter, &mut reports, 2),
        "a: {reports:?}"
    );
    assert_eq!(
        seen.load(Ordering::SeqCst),
        1,
        "a: with every token arrived and the error not yet taken, the look must still say outstanding"
    );
    presenter.set_clear([0.9, 0.9, 0.1]);
    presenter.request_redraw();
    rig.pump_for(Duration::from_millis(300));
    rest(&presenter, &mut reports);
    assert_eq!(failure_count(&reports), 1, "a: exactly once: {reports:?}");
    assert_eq!(probes.frames(), 1, "a: nothing more is drawn");
    await_presented(&mut rig, &probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    rest(&presenter, &mut reports);
    assert_eq!(failure_count(&reports), 1, "a: still once: {reports:?}");

    // (b) The thread never polls while running; the next frame step finds the latched error, reports it
    // and draws nothing.
    let probes = Probes::new();
    let (mut presenter, mut reports) =
        presenter_with_a_failed_completion(&mut rig, &probes, ErrorPoll::Never, None);
    rig.pump_for(Duration::from_millis(200));
    rest(&presenter, &mut reports);
    assert_eq!(
        reports,
        [PresenterReport::FirstFrameQueued],
        "b: nothing polled, nothing reported yet"
    );
    presenter.set_clear([0.9, 0.9, 0.1]);
    assert!(
        reports_until(&mut rig, &presenter, &mut reports, 2),
        "b: the next frame step reports it: {reports:?}"
    );
    rig.pump_for(Duration::from_millis(200));
    rest(&presenter, &mut reports);
    assert_eq!(failure_count(&reports), 1, "b: exactly once: {reports:?}");
    assert_eq!(probes.frames(), 1, "b: the frame step drew nothing");
    await_presented(&mut rig, &probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    rest(&presenter, &mut reports);
    assert_eq!(failure_count(&reports), 1, "b: still once: {reports:?}");

    // (c) The thread never polls while running and no frame follows; the teardown reports it, before it
    // releases anything.
    let probes = Probes::new();
    let (mut presenter, mut reports) =
        presenter_with_a_failed_completion(&mut rig, &probes, ErrorPoll::Never, None);
    rig.pump_for(Duration::from_millis(200));
    rest(&presenter, &mut reports);
    assert_eq!(reports, [PresenterReport::FirstFrameQueued], "c");
    await_presented(&mut rig, &probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    rest(&presenter, &mut reports);
    assert_eq!(
        failure_count(&reports),
        1,
        "c: the teardown reported it: {reports:?}"
    );
    assert_eq!(probes.frames(), 1, "c");

    // (d) The error arrives during the teardown: the completion handler waits 400 ms before it sets its
    // token, and the stop comes right after the commit.
    let probes = Probes::new();
    let hooks = TestHooks {
        error_completion_frames: 1,
        completion_delay: Duration::from_millis(400),
        ..probes.hooks()
    };
    let mut presenter = probes.start_ok(&rig, hooks);
    assert!(rig.pump_until(BOUND, || probes.frames() >= 1));
    let stopped = Instant::now();
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    let took = stopped.elapsed();
    assert!(
        took >= Duration::from_millis(250) && took < Duration::from_millis(1400),
        "d: the teardown waited for the late completion: {took:?}"
    );
    let mut reports = Vec::new();
    rest(&presenter, &mut reports);
    assert_eq!(
        failure_count(&reports),
        1,
        "d: reported once, from the teardown: {reports:?}"
    );
    assert_eq!(probes.frames(), 1, "d");
    assert_eq!(
        probes.observer.buffer_holders_now(),
        0,
        "d: released at the end"
    );
}

/// B2. A partial proof keeps every holder: the stop deadline passes with only one kind of token
/// arrived, and the command buffer holder (and everything else) is still owned.
pub(super) fn partial_teardown_keeps_holders(lost: NeverComplete) {
    let mut rig = Rig::open();
    rig.keep_alive = true;
    let probes = Probes::new();
    let hooks = TestHooks {
        never_complete: lost,
        stop_budget: Some(Duration::from_millis(300)),
        ..probes.hooks()
    };
    let mut presenter = probes.start_ok(&rig, hooks);
    let observer = &probes.observer;
    match lost {
        NeverComplete::Drawables => assert!(
            rig.pump_until(BOUND, || observer.completion_handlers_run() >= 1),
            "the command buffer completed"
        ),
        _ => assert!(
            rig.pump_until(BOUND, || observer.presented_handlers_run() >= 1),
            "the drawable was presented"
        ),
    }
    // Idle for a while: every look at the tokens happens, and none may drop the holder.
    rig.pump_for(Duration::from_millis(300));
    assert_eq!(probes.frames(), 1);
    assert_eq!(observer.buffer_holders_now(), 1, "idle: the holder is kept");
    assert_eq!(observer.buffer_drops(), 0, "idle: nothing was dropped");
    match end(&mut rig, &mut presenter) {
        CleanupResult::Unproven { reason } => {
            let wanted = match lost {
                NeverComplete::Drawables => "1 drawable presented handler(s) and no command buffer",
                _ => "0 drawable presented handler(s) and 1 command buffer completion",
            };
            assert!(reason.contains(wanted), "{reason}");
        }
        CleanupResult::Proven => panic!("a missing token must not be proven"),
    }
    assert_eq!(
        observer.buffer_holders_now(),
        1,
        "the command buffer holder was kept"
    );
    assert_eq!(observer.buffer_drops(), 0, "no holder transition at all");
    assert_eq!(observer.holders_released(), 0, "nothing was released");
    assert_eq!(
        observer.layer_retains_outstanding(),
        1,
        "the layer retain was kept"
    );
}

/// B2, command buffer complete, drawable token pending.
pub(super) fn unproven_drawable_pending() {
    partial_teardown_keeps_holders(NeverComplete::Drawables);
}

/// B2, drawable token complete, command buffer pending.
pub(super) fn unproven_command_pending() {
    partial_teardown_keeps_holders(NeverComplete::Commands);
}

/// B3. The stop deadline is real time even when the thread is delayed inside its wait for the tokens: a
/// 750 ms delay against a 300 ms budget ends right after the delay, not after the delay plus more waiting.
pub(super) fn deadline_paused_in_wait() {
    const PAUSE: Duration = Duration::from_millis(750);
    let mut rig = Rig::open();
    rig.keep_alive = true;
    let probes = Probes::new();
    let hooks = TestHooks {
        never_complete: NeverComplete::Everything,
        stop_budget: Some(Duration::from_millis(300)),
        pause_in_wait: Some(PAUSE),
        ..probes.hooks()
    };
    let mut presenter = probes.start_ok(&rig, hooks);
    assert!(rig.pump_until(BOUND, || probes.frames() >= 1));
    let stopped = Instant::now();
    assert!(matches!(
        end(&mut rig, &mut presenter),
        CleanupResult::Unproven { .. }
    ));
    let took = stopped.elapsed();
    assert!(
        took >= PAUSE && took < PAUSE + Duration::from_millis(250),
        "the deadline had already passed when the delay ended; it took {took:?}"
    );
    assert_eq!(probes.observer.holders_released(), 0);
}

/// B3. With the default 1.5 s budget a lost token ends `Unproven` at the budget, well inside the 2 s outer
/// limit.
pub(super) fn deadline_default_budget() {
    let mut rig = Rig::open();
    rig.keep_alive = true;
    let probes = Probes::new();
    let hooks = TestHooks {
        never_complete: NeverComplete::Everything,
        ..probes.hooks()
    };
    let mut presenter = probes.start_ok(&rig, hooks);
    assert!(rig.pump_until(BOUND, || probes.frames() >= 1));
    let stopped = Instant::now();
    assert!(matches!(
        end(&mut rig, &mut presenter),
        CleanupResult::Unproven { .. }
    ));
    let took = stopped.elapsed();
    assert!(
        took >= Duration::from_millis(1450) && took < Duration::from_millis(1750),
        "1.5 s budget, 250 ms margin: it took {took:?}"
    );
    assert_eq!(probes.observer.holders_released(), 0);
}

/// B1 (review 2). The completion lands **between** a native look at the command token and what the caller
/// does with the answer. The look read the token as not done, so it authorises nothing but a timed wait or
/// a busy frame; the error is taken on the next look, reported once, and nothing more is drawn.
pub(super) fn completion_between_the_reads() {
    let mut rig = Rig::open();
    for (site, name) in [
        (PauseSite::IdleLook, "idle look"),
        (PauseSite::FrameStep, "frame step"),
    ] {
        let probes = Probes::new();
        let hooks = TestHooks {
            error_completion_frames: 1,
            // The completion handler sets its token 300 ms after it ran; the look is paused for 700 ms
            // right after it read the token as not done, so the completion lands inside the pause.
            completion_delay: Duration::from_millis(300),
            pause_site: site,
            pause_for: Duration::from_millis(700),
            ..probes.hooks()
        };
        let mut presenter = probes.start_ok(&rig, hooks);
        assert!(rig.pump_until(BOUND, || probes.frames() >= 1), "{name}");
        if site == PauseSite::FrameStep {
            // A redraw is wanted while the first command buffer is still in flight: the frame step looks.
            presenter.set_clear([0.9, 0.9, 0.1]);
            presenter.request_redraw();
        }
        let mut reports = Vec::new();
        assert!(
            reports_until(&mut rig, &presenter, &mut reports, 2),
            "{name}: the error is reported, not stuck behind an untimed wait: {reports:?}"
        );
        rig.pump_for(Duration::from_millis(300));
        rest(&presenter, &mut reports);
        assert_eq!(
            failure_count(&reports),
            1,
            "{name}: exactly once: {reports:?}"
        );
        assert_eq!(probes.frames(), 1, "{name}: no second frame");
        assert_eq!(
            probes.observer.committed(),
            1,
            "{name}: nothing replaced the failed token"
        );
        assert_eq!(
            end(&mut rig, &mut presenter),
            CleanupResult::Proven,
            "{name}"
        );
        rest(&presenter, &mut reports);
        assert_eq!(
            failure_count(&reports),
            1,
            "{name}: still once: {reports:?}"
        );
    }
}

/// A wake that panics on every call (the first report, the cleanup result) is caught and ignored: it
/// never changes a result already sent and never stops a report from being made.
pub(super) fn wake_panic() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    // SAFETY: as in `Probes::start`: the rig's layer is live for the whole case.
    let mut presenter = unsafe {
        MetalPresenter::start_with_test_hooks(
            rig.layer,
            rig.pixels,
            [0.1, 0.2, 0.3],
            Arc::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
                panic!("a wake that panics");
            }),
            probes.hooks(),
        )
    }
    .expect("the presenter starts");
    let mut reports = Vec::new();
    assert!(reports_until(&mut rig, &presenter, &mut reports, 1));
    assert_eq!(
        reports,
        [PresenterReport::FirstFrameQueued],
        "the report was made"
    );
    await_presented(&mut rig, &probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    assert_eq!(
        presenter.poll_end(Duration::ZERO),
        Some(CleanupResult::Proven),
        "and it stays so"
    );
    assert!(
        calls.load(Ordering::SeqCst) >= 2,
        "after the report and after the result"
    );
}

/// A callback that runs after the presenter ended and the handle was dropped touches only its token and
/// the observer.
pub(super) fn late_callbacks() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let hooks = TestHooks {
        handler_delay: Duration::from_millis(500),
        ..probes.hooks()
    };
    let mut presenter = probes.start_ok(&rig, hooks);
    assert!(rig.pump_until(BOUND, || probes.frames() >= 1));
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    drop(presenter);
    assert!(probes.observer.holders_released() >= 3);
    assert!(
        rig.pump_until(BOUND, || probes.observer.late_handlers() >= 1),
        "a handler returned after the release and the handle's drop, and nothing crashed"
    );
    assert_eq!(probes.observer.drawable_refs(), 0);
}

/// The input filter drops the owner's typing: it saw keys in the typing run, and nothing reached a window.
pub(super) fn typing_is_dropped() {
    let mut rig = Rig::open();
    if typing() {
        assert!(
            rig.pump_until(BOUND, || {
                // SAFETY: reads an atomic counter.
                unsafe { ck_t_dropped_keys() > 0 }
            }),
            "the typist is not typing, so this run proves nothing about typing"
        );
    }
    let probes = Probes::new();
    let mut presenter = probes.start_ok(&rig, probes.hooks());
    assert!(rig.pump_until(BOUND, || probes.frames() >= 1));
    await_presented(&mut rig, &probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// The fixtures' workers.
pub(super) fn checker_control() {
    let _rig = Rig::open();
    let thread = thread::spawn(|| {
        // SAFETY: deliberately not on the main thread, to provoke the Main Thread Checker; the native call
        // only marks the content view dirty.
        unsafe { ck_t_violate_main_thread() };
    });
    let _ = thread.join();
}

pub(super) fn hang() {
    loop {
        thread::sleep(Duration::from_secs(1));
    }
}

pub(super) type Case = fn();

pub(super) const CASES: [(&str, Case); 25] = [
    ("readback", readback),
    ("first_frame", first_frame),
    ("redraw_on_demand", redraw_on_demand),
    ("pixel_size", pixel_size),
    ("proven_teardown_visible", proven_teardown_visible),
    (
        "proven_teardown_abandoned_drawable",
        proven_teardown_abandoned_drawable,
    ),
    ("proven_teardown_minimised", proven_teardown_minimised),
    (
        "the_minimise_helpers_address_the_rigs_window",
        the_minimise_helpers_address_the_rigs_window,
    ),
    ("unproven_after_a_panic", unproven_after_a_panic),
    (
        "unproven_after_a_panic_whose_payload_drop_panics",
        unproven_after_a_panic_whose_payload_drop_panics,
    ),
    (
        "unproven_when_the_budget_expires",
        unproven_when_the_budget_expires,
    ),
    ("start_failure", start_failure),
    ("handle_drop_never_blocks", handle_drop_never_blocks),
    ("ownership", ownership),
    ("deterministic_redraw", deterministic_redraw),
    ("frame_failures", frame_failures),
    ("stop_deadline", stop_deadline),
    ("one_frame_in_flight", one_frame_in_flight),
    ("wake_panic", wake_panic),
    ("completion_error_never_lost", completion_error_never_lost),
    ("completion_between_the_reads", completion_between_the_reads),
    ("unproven_drawable_pending", unproven_drawable_pending),
    ("unproven_command_pending", unproven_command_pending),
    ("deadline_paused_in_wait", deadline_paused_in_wait),
    ("deadline_default_budget", deadline_default_budget),
];

/// Cases besides the table: they run in both modes too.
pub(super) const MORE_CASES: [(&str, Case); 2] = [
    ("late_callbacks", late_callbacks),
    ("typing_is_dropped", typing_is_dropped),
];

/// Cases only the supervisor's fixtures start.
pub(super) const FIXTURE_CASES: [(&str, Case); 2] =
    [("checker_control", checker_control), ("hang", hang)];

/// Every case with the set it belongs to. A name starting `readback` is `Gpu` (the off-screen readbacks open no window); every
/// other case's set comes from **the array it is listed in**, not from its name, so a case added to an array joins that array's
/// set with no other edit: `CASES`, `MORE_CASES`, `quad::CASES`, `quad::MORE`, `map::CASES`, `map::MORE` are `WindowCore`; `scene::CASES` and `scene::MORE`
/// are `WindowScene`; `scene::compat::CASES`, `scene::compat::MORE` and `scene::compat::BINDLESS` are `WindowCompat`;
/// `scene::instanced::CASES`, `scene::instanced::MORE` and `scene::instanced::BINDLESS` are `WindowInstanced`; `instanced::CASES`
/// holds only readbacks (`Gpu`).
pub(super) fn tagged_cases() -> impl Iterator<Item = (&'static (&'static str, Case), CaseSet)> {
    let core = CASES
        .iter()
        .chain(MORE_CASES.iter())
        .chain(quad::CASES.iter())
        .chain(quad::MORE.iter())
        .chain(map::CASES.iter())
        .chain(map::MORE.iter())
        .chain(metrics::CASES.iter())
        .chain(metrics::MORE.iter())
        .map(|case| (case, CaseSet::WindowCore));
    // The off-screen readbacks (`instanced::CASES`, `bindless::CASES`): `Gpu` by their names, whatever tag they get here.
    let readbacks = instanced::CASES
        .iter()
        .chain(bindless::CASES.iter())
        .map(|case| (case, CaseSet::WindowCore));
    let scene = scene::CASES
        .iter()
        .chain(scene::MORE.iter())
        .map(|case| (case, CaseSet::WindowScene));
    let compat = scene::compat::CASES
        .iter()
        .chain(scene::compat::MORE.iter())
        .chain(scene::compat::BINDLESS.iter())
        .map(|case| (case, CaseSet::WindowCompat));
    let instanced = scene::instanced::CASES
        .iter()
        .chain(scene::instanced::MORE.iter())
        .chain(scene::instanced::BINDLESS.iter())
        .map(|case| (case, CaseSet::WindowInstanced));
    core.chain(readbacks)
        .chain(scene)
        .chain(compat)
        .chain(instanced)
        .map(|(case, set)| {
            let set = if case.0.starts_with("readback") {
                CaseSet::Gpu
            } else {
                set
            };
            (case, set)
        })
}

pub(super) fn all_cases() -> impl Iterator<Item = &'static (&'static str, Case)> {
    tagged_cases().map(|(case, _)| case)
}

pub(super) fn worker(name: &str) -> ExitCode {
    let _ = WORKER_STARTED.get_or_init(Instant::now);
    if !checker_loaded() {
        eprintln!("worker: libMainThreadChecker.dylib is not loaded; the checker must be inserted");
        return ExitCode::from(2);
    }
    for variable in ["MTL_DEBUG_LAYER", "MTL_SHADER_VALIDATION"] {
        if env::var(variable).as_deref() != Ok("1") {
            eprintln!("worker: {variable} is not 1; stopping before any Metal object exists");
            return ExitCode::from(2);
        }
    }
    if name.starts_with(FORWARDING_FIXTURE_PREFIX) {
        println!(
            "{}",
            activation_watch::format_external_summary(
                &std::process::id().to_string(),
                1,
                0,
                0,
                0,
                0,
            )
        );
        return ExitCode::SUCCESS;
    }
    let Some((_, case)) = all_cases()
        .chain(FIXTURE_CASES.iter())
        .find(|(case, _)| *case == name)
    else {
        eprintln!("worker: no case called {name}");
        return ExitCode::from(1);
    };
    ck_window::test_support::open_windows_ignoring_mouse();
    ck_window::test_support::open_windows_without_activation();
    activation_watch::install(false);
    match catch_unwind(AssertUnwindSafe(case)) {
        Ok(()) => {
            activation_watch::assert_clean();
            ExitCode::SUCCESS
        }
        Err(payload) => {
            let text = payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| {
                    payload
                        .downcast_ref::<&str>()
                        .map(|text| (*text).to_owned())
                })
                .unwrap_or_else(|| "a panic with a non-string payload".to_owned());
            eprintln!("worker: {name} failed: {text}");
            ExitCode::from(1)
        }
    }
}
