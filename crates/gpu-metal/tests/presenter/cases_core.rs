use super::{
    Arc, AtomicUsize, BOUND, CleanupResult, DEADLINE, Duration, Gate, Instant, NeverComplete,
    Ordering, PoisonError, PresenterReport, Probes, Rig, TestHooks, WORKER_STARTED,
    await_presented, ck_t_close_minimise_decoy, ck_t_decoy_is_miniaturized, ck_t_miniaturize,
    ck_t_minimise_decoy_explicitly, ck_t_open_minimise_decoy, ck_t_print_minimise_diagnostics,
    ck_t_rig_is_miniaturized, ck_t_test_window_lookup, end, miniaturized, near, readback_clear,
    reports_until,
};

// ---------------------------------------------------------------------------------------------
// The cases
// ---------------------------------------------------------------------------------------------

/// 1. The off-screen clear reads back exactly the colour, with no window.
pub(super) fn readback() {
    let pixels = readback_clear(16, 8, [0.25, 0.5, 0.75]).expect("the readback works");
    assert_eq!(pixels.len(), 16 * 8 * 4);
    for pixel in pixels.chunks_exact(4) {
        // BGRA8: blue 0.75, green 0.5, red 0.25, opaque.
        assert!(
            near(pixel[0], 191) && near(pixel[1], 128) && near(pixel[2], 64) && pixel[3] == 255,
            "{pixel:?}"
        );
    }
    assert!(
        readback_clear(0, 8, [0.0; 3]).is_err(),
        "an empty size is refused"
    );
}

/// 2. The first frame is reported once, and the wake is called.
pub(super) fn first_frame() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let mut presenter = probes.start_ok(&rig, probes.hooks());
    let mut reports = Vec::new();
    assert!(reports_until(&mut rig, &presenter, &mut reports, 1));
    assert_eq!(reports, [PresenterReport::FirstFrameQueued]);
    rig.pump_for(Duration::from_millis(300));
    while let Some(report) = presenter.take_report() {
        reports.push(report);
    }
    assert_eq!(reports.len(), 1, "once: {reports:?}");
    assert!(
        probes.wakes.load(Ordering::SeqCst) >= 1,
        "the wake was called"
    );
    assert_eq!(probes.frames(), 1);
    await_presented(&mut rig, &probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// 3. Redraw on demand.
pub(super) fn redraw_on_demand() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let mut presenter = probes.start_ok(&rig, probes.hooks());
    assert!(rig.pump_until(BOUND, || probes.frames() >= 1));
    rig.pump_for(Duration::from_millis(300));
    assert_eq!(probes.frames(), 1, "no change gives no frame");
    let mut reports = Vec::new();

    presenter.set_clear([0.9, 0.1, 0.1]);
    assert!(rig.pump_until(BOUND, || probes.frames() >= 2));
    rig.pump_for(Duration::from_millis(300));
    assert_eq!(probes.frames(), 2, "one change gives one new frame");

    presenter.set_clear([0.9, 0.1, 0.1]);
    presenter.set_pixel_size(rig.pixels.0, rig.pixels.1);
    rig.pump_for(Duration::from_millis(300));
    assert_eq!(probes.frames(), 2, "the same colour and size give no frame");

    let before = probes.frames();
    for step in 0..100_u8 {
        presenter.set_clear([f32::from(step) / 100.0, 0.5, 0.25]);
    }
    rig.pump_for(Duration::from_millis(700));
    let burst = probes.frames() - before;
    assert!(
        (1..=8).contains(&burst),
        "a burst of 100 changes gave {burst} frames"
    );
    assert_eq!(
        probes.observer.command_buffers_in_flight_max(),
        1,
        "never more than one command buffer in flight"
    );
    while let Some(report) = presenter.take_report() {
        reports.push(report);
    }
    assert_eq!(
        reports,
        [PresenterReport::FirstFrameQueued],
        "reported once, however many frames"
    );
    await_presented(&mut rig, &probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// 4. A pixel-size change makes the next drawable that size (set on the render thread).
pub(super) fn pixel_size() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let mut presenter = probes.start_ok(&rig, probes.hooks());
    assert!(rig.pump_until(BOUND, || probes.frames() >= 1));
    let first = probes.observer.last_drawable_size();
    assert_eq!(first, (i64::from(rig.pixels.0), i64::from(rig.pixels.1)));
    presenter.set_pixel_size(120, 90);
    assert!(
        rig.pump_until(BOUND, || probes.observer.last_drawable_size() == (120, 90)),
        "the next drawable has the new size: {:?}",
        probes.observer.last_drawable_size()
    );
    presenter.set_pixel_size(rig.pixels.0, rig.pixels.1);
    assert!(rig.pump_until(BOUND, || probes.observer.last_drawable_size() == first));
    await_presented(&mut rig, &probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// 5. A visible presenter tears down `Proven`, and every presented handler ran.
pub(super) fn proven_teardown_visible() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let mut presenter = probes.start_ok(&rig, probes.hooks());
    assert!(rig.pump_until(BOUND, || probes.frames() >= 1));
    presenter.set_clear([0.2, 0.7, 0.3]);
    assert!(rig.pump_until(BOUND, || probes.frames() >= 2));
    await_presented(&mut rig, &probes.observer);
    let started = Instant::now();
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    assert!(
        started.elapsed() < Duration::from_millis(2000),
        "within the budget"
    );
    let observer = &probes.observer;
    assert_eq!(
        observer.presented_handlers_run(),
        observer.drawables_acquired()
    );
    assert_eq!(observer.completion_handlers_run(), observer.committed());
    assert!(
        observer.holders_released() >= 3,
        "the device, queue and layer were released"
    );
    assert_eq!(
        observer.layer_retains_outstanding(),
        0,
        "the layer retain was released"
    );
    assert_eq!(observer.drawable_refs(), 0);
    assert_eq!(
        observer.buffer_holders_now(),
        0,
        "the command buffer holder was released by the explicit teardown"
    );
}

/// 6. A drawable acquired and abandoned still gives `Proven`, because its presented handler runs.
pub(super) fn proven_teardown_abandoned_drawable() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let hooks = TestHooks {
        abandon_frames: 1,
        ..probes.hooks()
    };
    let mut presenter = probes.start_ok(&rig, hooks);
    assert!(
        rig.pump_until(BOUND, || probes.frames() >= 1),
        "a later frame is drawn"
    );
    assert!(
        probes.observer.drawables_acquired() >= 2,
        "the abandoned drawable and a drawn one: {}",
        probes.observer.drawables_acquired()
    );
    assert_eq!(
        probes.observer.drawable_refs(),
        0,
        "no strong drawable reference between steps"
    );
    assert!(
        rig.pump_until(BOUND, || !probes.observer.abandoned_drawable_alive()),
        "the abandoned drawable can be released by everyone else"
    );
    await_presented(&mut rig, &probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    let observer = &probes.observer;
    assert_eq!(
        observer.presented_handlers_run(),
        observer.drawables_acquired()
    );
}

/// 7. Frames presented while the window is minimised still give `Proven`.
pub(super) fn proven_teardown_minimised() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let mut presenter = probes.start_ok(&rig, probes.hooks());
    assert!(rig.pump_until(BOUND, || probes.frames() >= 1));
    let mut match_count = 0;
    // SAFETY: main thread; resolves the rig's live window by its content layer before minimising it.
    let found = unsafe { ck_t_miniaturize(&raw mut match_count) };
    assert_eq!(
        found, 1,
        "the rig window lookup found {match_count} matching windows; expected exactly one"
    );
    if !rig.pump_until(BOUND, miniaturized) {
        // Save the failure state before the report-only observation can change it. The native helper
        // flushes stderr so the supervisor retains this block even if its worker deadline later expires.
        // SAFETY: called on the main thread with a static, NUL-terminated phase label.
        unsafe { ck_t_print_minimise_diagnostics(c"minimised wait failed".as_ptr(), 0, 0, 0) };
        let observed_started = Instant::now();
        let remaining = DEADLINE.saturating_sub(
            WORKER_STARTED
                .get()
                .map_or(Duration::ZERO, Instant::elapsed),
        );
        let observation_budget =
            Duration::from_secs(10).min(remaining.saturating_sub(Duration::from_secs(3)));
        let observed = rig.pump_until(observation_budget, || {
            // SAFETY: main thread; this diagnostic-only helper queries the rig's layer, not the old
            // first-window target used by the production test helper.
            unsafe { ck_t_rig_is_miniaturized() != 0 }
        });
        // SAFETY: called on the main thread with a static, NUL-terminated phase label.
        unsafe {
            ck_t_print_minimise_diagnostics(
                c"observed until T".as_ptr(),
                u64::try_from(observed_started.elapsed().as_millis()).unwrap_or(u64::MAX),
                i32::from(observed),
                i32::from(!observed && observation_budget < Duration::from_secs(10)),
            );
        };
        panic!("minimised");
    }
    let before = probes.frames();
    presenter.set_clear([0.6, 0.2, 0.8]);
    assert!(
        rig.pump_until(BOUND, || probes.frames() > before),
        "a frame while minimised"
    );
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
    let observer = &probes.observer;
    assert_eq!(
        observer.presented_handlers_run(),
        observer.drawables_acquired()
    );
}

pub(super) struct MinimiseDecoy;

impl Drop for MinimiseDecoy {
    fn drop(&mut self) {
        // SAFETY: the native test support owns the decoy until this guard drops on the main thread.
        unsafe { ck_t_close_minimise_decoy() };
    }
}

/// The minimisation lookup rejects zero and duplicate layer matches and selects the rig over an explicit decoy.
pub(super) fn the_minimise_helpers_address_the_rigs_window() {
    let mut rig = Rig::open();

    let mut matches = u64::MAX;
    // SAFETY: main thread; mode 0 supplies the real window list and a fresh unhosted layer to the shared selector.
    let zero_ok = unsafe { ck_t_test_window_lookup(0, &raw mut matches) };
    assert_eq!(zero_ok, 0, "zero matches must be rejected");
    assert_eq!(matches, 0, "zero-match count");

    // SAFETY: main thread; mode 1 supplies NSApp.windows, which contains the rig window exactly once.
    let one_ok = unsafe { ck_t_test_window_lookup(1, &raw mut matches) };
    assert_eq!(one_ok, 1, "one match must select the rig window");
    assert_eq!(matches, 1, "one-match count");

    // SAFETY: main thread; mode 2 supplies the same rig window twice to the shared selector.
    let several_ok = unsafe { ck_t_test_window_lookup(2, &raw mut matches) };
    assert_eq!(several_ok, 0, "several matches must be rejected");
    assert_eq!(matches, 2, "multiple-match count");

    let mut decoy_window_number = u64::MAX;
    let mut first_object_window_number = u64::MAX;
    let mut first_object_matches_rig = u64::MAX;
    // SAFETY: main thread; creates one borderless decoy after the keyboard filter is installed by Rig::open.
    let opened = unsafe {
        ck_t_open_minimise_decoy(
            &raw mut decoy_window_number,
            &raw mut first_object_window_number,
            &raw mut first_object_matches_rig,
        )
    };
    assert_eq!(opened, 1, "the borderless decoy opens");
    let _decoy = MinimiseDecoy;
    eprintln!(
        "CK136_MINIMISE_CONTROL first_object_window_number={first_object_window_number} first_object_matches_rig={first_object_matches_rig}"
    );

    let mut decoy_matches = 0;
    // SAFETY: main thread; the explicit decoy is still owned by native test support.
    let decoy_lookup = unsafe { ck_t_test_window_lookup(1, &raw mut decoy_matches) };
    assert_eq!(decoy_lookup, 1, "the real window list has one rig match");
    assert_eq!(
        decoy_matches, 1,
        "adding a decoy does not add a rig-layer match"
    );

    let mut wrong_target_window_number = u64::MAX;
    let mut wrong_target_matches_rig_layer = u64::MAX;
    // SAFETY: main thread; this deterministic wrong-target control explicitly miniaturises the non-miniaturisable decoy.
    unsafe {
        ck_t_minimise_decoy_explicitly(
            &raw mut wrong_target_window_number,
            &raw mut wrong_target_matches_rig_layer,
        );
    };
    assert_eq!(
        wrong_target_window_number, decoy_window_number,
        "the wrong-target control called miniaturize on the decoy"
    );
    assert_eq!(
        wrong_target_matches_rig_layer, 0,
        "the recorded decoy target does not match the rig layer"
    );

    assert!(
        !rig.pump_until(BOUND, miniaturized),
        "the wrong-target control leaves the rig window not miniaturized within the bound"
    );
    // SAFETY: main thread; reads the decoy after the explicit wrong-target control.
    let decoy_minimized = unsafe { ck_t_decoy_is_miniaturized() };
    assert_eq!(decoy_minimized, 0, "the decoy refuses minimisation");

    let mut rig_matches = 0;
    // SAFETY: main thread; selects the unique rig-layer window and minimises it.
    let selected = unsafe { ck_t_miniaturize(&raw mut rig_matches) };
    assert_eq!(selected, 1, "the fixed helper selects one rig window");
    assert_eq!(
        rig_matches, 1,
        "the fixed helper reports the rig match count"
    );
    assert!(
        rig.pump_until(BOUND, miniaturized),
        "the rig window is minimised"
    );
}

/// 8a. A panic on the render thread is `Unproven` and releases nothing.
pub(super) fn unproven_after_a_panic() {
    let mut rig = Rig::open();
    rig.keep_alive = true;
    let probes = Probes::new();
    let hooks = TestHooks {
        panic_after_frames: Some(1),
        ..probes.hooks()
    };
    let mut presenter = probes.start_ok(&rig, hooks);
    let mut result = None;
    assert!(rig.pump_until(BOUND, || {
        result = presenter.poll_end(Duration::ZERO);
        result.is_some()
    }));
    match result.expect("a result") {
        CleanupResult::Unproven { reason } => assert!(reason.contains("panicked"), "{reason}"),
        CleanupResult::Proven => panic!("a panic must not be proven"),
    }
    assert_eq!(
        probes.observer.holders_released(),
        0,
        "nothing was released"
    );
    assert_eq!(
        probes.observer.layer_retains_outstanding(),
        1,
        "the layer retain was kept"
    );
}

/// How many times the payload below was dropped.
pub(super) static BOMB_DROPS: AtomicUsize = AtomicUsize::new(0);

/// A panic payload whose `Drop` panics.
pub(super) struct Bomb;

impl Drop for Bomb {
    fn drop(&mut self) {
        BOMB_DROPS.fetch_add(1, Ordering::SeqCst);
        panic!("a payload whose drop panics");
    }
}

pub(super) fn raise_bomb() -> ! {
    std::panic::panic_any(Bomb)
}

/// 8a'. The same panic with a payload whose `Drop` panics (CK-102): the thread still ends with its result,
/// the same `Unproven` with the same reason, nothing released, and the wake runs after the result.
pub(super) fn unproven_after_a_panic_whose_payload_drop_panics() {
    let mut rig = Rig::open();
    rig.keep_alive = true;
    let probes = Probes::new();
    let hooks = TestHooks {
        panic_after_frames: Some(1),
        forced_panic_payload: Some(raise_bomb),
        ..probes.hooks()
    };
    let mut presenter = probes.start_ok(&rig, hooks);
    let mut result = None;
    assert!(rig.pump_until(BOUND, || {
        result = presenter.poll_end(Duration::ZERO);
        result.is_some()
    }));
    assert_eq!(
        result.expect("a result"),
        CleanupResult::Unproven {
            reason: "the render thread panicked; everything it owned was kept".to_owned()
        }
    );
    assert_eq!(
        BOMB_DROPS.load(Ordering::SeqCst),
        1,
        "the payload was dropped once"
    );
    assert!(
        probes.wakes.load(Ordering::SeqCst) >= 2,
        "the first report's wake and the result's"
    );
    assert_eq!(
        probes.observer.holders_released(),
        0,
        "nothing was released"
    );
    assert_eq!(
        probes.observer.layer_retains_outstanding(),
        1,
        "the layer retain was kept"
    );
}

/// 8b. A teardown budget that expires before the handlers arrive is `Unproven` and releases nothing.
pub(super) fn unproven_when_the_budget_expires() {
    let mut rig = Rig::open();
    rig.keep_alive = true;
    let probes = Probes::new();
    let hooks = TestHooks {
        never_complete: NeverComplete::Everything,
        stop_budget: Some(Duration::from_millis(300)),
        ..probes.hooks()
    };
    let mut presenter = probes.start_ok(&rig, hooks);
    assert!(rig.pump_until(BOUND, || probes.frames() >= 1));
    let started = Instant::now();
    match end(&mut rig, &mut presenter) {
        CleanupResult::Unproven { reason } => assert!(reason.contains("outstanding"), "{reason}"),
        CleanupResult::Proven => panic!("lost callbacks must not be proven"),
    }
    let took = started.elapsed();
    assert!(
        took >= Duration::from_millis(250) && took < Duration::from_secs(3),
        "{took:?}"
    );
    assert_eq!(
        probes.observer.holders_released(),
        0,
        "nothing was released"
    );
    assert_eq!(probes.observer.layer_retains_outstanding(), 1);
}

/// 9. Start failures: before the thread, and on it.
pub(super) fn start_failure() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let hooks = TestHooks {
        fail_start: true,
        ..probes.hooks()
    };
    assert!(
        probes.start(&rig, hooks).is_err(),
        "a forced failure before spawning is an Err"
    );
    assert!(
        !probes.started.load(Ordering::SeqCst),
        "no thread was spawned"
    );
    assert_eq!(
        probes.observer.layer_retains_outstanding(),
        0,
        "the layer retain was undone"
    );
    assert_eq!(probes.observer.drawables_acquired(), 0);

    let on_thread = Probes::new();
    let hooks = TestHooks {
        fail_setup: true,
        ..on_thread.hooks()
    };
    let mut presenter = on_thread.start_ok(&rig, hooks);
    let mut reports = Vec::new();
    assert!(reports_until(&mut rig, &presenter, &mut reports, 1));
    match &reports[0] {
        PresenterReport::Failed { message } => {
            assert!(message.contains("No Metal device"), "{message}");
        }
        other @ PresenterReport::FirstFrameQueued => panic!("expected Failed, got {other:?}"),
    }
    // A setup failure ends at once, without request_stop, with a cleanup result.
    let mut result = None;
    assert!(rig.pump_until(BOUND, || {
        result = presenter.poll_end(Duration::ZERO);
        result.is_some()
    }));
    assert_eq!(result, Some(CleanupResult::Proven));
    assert_eq!(on_thread.observer.layer_retains_outstanding(), 0);
    assert_eq!(on_thread.frames(), 0);
}

/// 10. Dropping the handle without a stop never blocks; the thread then stops itself.
pub(super) fn handle_drop_never_blocks() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let presenter = probes.start_ok(&rig, probes.hooks());
    assert!(rig.pump_until(BOUND, || probes.frames() >= 1));
    let started = Instant::now();
    drop(presenter);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "the drop did not wait"
    );
    assert!(
        rig.pump_until(BOUND, || probes.observer.holders_released() > 0),
        "the thread stopped itself and released what it owned"
    );
}

/// Ownership: the presenter holds no drawable between steps, and a handler holds none at all.
pub(super) fn ownership() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let hooks = TestHooks {
        abandon_frames: 1,
        ..probes.hooks()
    };
    let mut presenter = probes.start_ok(&rig, hooks);
    assert!(rig.pump_until(BOUND, || probes.frames() >= 1));
    for step in 0..5_u8 {
        let before = probes.frames();
        presenter.set_clear([f32::from(step) / 5.0, 0.3, 0.3]);
        assert!(rig.pump_until(BOUND, || probes.frames() > before));
        assert_eq!(
            probes.observer.drawable_refs(),
            0,
            "zero strong references after each step"
        );
    }
    let observer = &probes.observer;
    assert_eq!(
        observer.drawable_refs_max(),
        1,
        "at most one at a time, within a step"
    );
    assert!(
        observer.drawable_tokens_max() <= 3,
        "{}",
        observer.drawable_tokens_max()
    );
    assert!(
        rig.pump_until(BOUND, || !observer.abandoned_drawable_alive()),
        "no handler block captured the abandoned drawable"
    );
    await_presented(&mut rig, &probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}

/// Deterministic redraw: with frame progress gated, a burst gives exactly one frame per opened gate, and
/// the last colour wins.
pub(super) fn deterministic_redraw() {
    let mut rig = Rig::open();
    let probes = Probes::new();
    let gate = Arc::new(Gate::new());
    let hooks = TestHooks {
        gate: Some(Arc::clone(&gate)),
        ..probes.hooks()
    };
    let mut presenter = probes.start_ok(&rig, hooks);
    rig.pump_for(Duration::from_millis(200));
    assert_eq!(probes.frames(), 0, "the gate holds the first frame");
    gate.open(1);
    assert!(rig.pump_until(BOUND, || probes.frames() == 1));
    for step in 0..10_u8 {
        presenter.set_clear([f32::from(step) / 10.0, 0.0, 1.0]);
    }
    rig.pump_for(Duration::from_millis(300));
    assert_eq!(
        probes.frames(),
        1,
        "nothing is drawn while the gate is closed"
    );
    gate.open(1);
    assert!(rig.pump_until(BOUND, || probes.frames() == 2));
    rig.pump_for(Duration::from_millis(200));
    assert_eq!(probes.frames(), 2, "exactly one frame for the opened gate");
    assert_eq!(
        probes
            .log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last()
            .copied(),
        Some([0.9, 0.0, 1.0]),
        "the last colour won"
    );
    presenter.set_clear([0.5, 0.5, 0.5]);
    gate.open(1);
    assert!(rig.pump_until(BOUND, || probes.frames() == 3));
    await_presented(&mut rig, &probes.observer);
    assert_eq!(end(&mut rig, &mut presenter), CleanupResult::Proven);
}
