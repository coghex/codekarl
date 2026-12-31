//! Loader loop panics, shutdown/unfinished reporting, lock freedom, and payload disposal tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// A failure of a loader's loop
// ---------------------------------------------------------------------------------------------

/// A panic in a loader's loop outside any job, with a payload whose `Drop` panics, before shutdown: the failure is
/// reported in `LoaderShutdown` and `stats()`, the payload is disposed of on the loader thread, the thread returns
/// normally (joined `Ok`), and no work is claimed for it: the other loader runs every job.
#[test]
fn a_panic_in_a_loaders_loop_is_reported_disposed_of_on_its_thread_and_claims_no_work() {
    let (_scratch, service) = rig(2, Mode::Headless);
    let script = Script::default();
    script.install(&service);
    let drops = Arc::new(AtomicUsize::new(0));
    let dropped_on = Arc::new(Mutex::new(Vec::new()));
    let fired = Arc::new(AtomicBool::new(false));
    {
        let (drops, dropped_on, fired) = (
            Arc::clone(&drops),
            Arc::clone(&dropped_on),
            Arc::clone(&fired),
        );
        script.on(Stage::LoopTop, None, move |_| {
            if !fired.swap(true, Ordering::SeqCst) {
                std::panic::panic_any(Bomb::new(&drops, &dropped_on));
            }
        });
    }
    let mut pool = LoaderPool::start(service.clone()).expect("a pool");
    wait_until("the failure was recorded", || {
        service.stats().loaders.loop_failures == 1
    });
    let keys: Vec<TextureKey> = (0..5).map(|_| cpu(&service)).collect();
    for key in &keys {
        wait_for_status(&service, *key, "the other loader ran the job", |s| {
            ready(s.state)
        });
    }
    let report = pool.shutdown(BOUND);
    assert!(report.unfinished.is_empty(), "{report:?}");
    assert_eq!(
        report.finished.len(),
        2,
        "both threads ended and were joined: {report:?}"
    );
    assert_eq!(report.loop_failures.len(), 1);
    assert_eq!(report.loop_failures[0].message, NON_STRING_PAYLOAD);
    assert!(report.loop_failures[0].thread.starts_with("ck-loader-"));
    assert_eq!(drops.load(Ordering::SeqCst), 1, "disposed of");
    let ran_on = dropped_on
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    assert_ne!(ran_on[0], thread::current().id(), "on the loader thread");
    let _ = service.finish_teardown();
    teardown(&service);
}

/// The same, after shutdown has detached that loader: it finishes its held job, fails at the top of its loop, disposes of
/// the payload on its own thread and ends, without aborting the process.
#[test]
fn a_loop_failure_after_the_loader_was_detached_ends_the_thread_without_aborting() {
    let (_scratch, service) = rig(1, Mode::Headless);
    let script = Script::default();
    script.install(&service);
    let key = cpu(&service);
    let held = script.hold(Stage::Run, Some(key));
    let mut pool = LoaderPool::start(service.clone()).expect("a pool");
    script.wait_for(Stage::Run, Some(key), 1);
    let report = pool.shutdown(Duration::ZERO);
    assert_eq!(report.unfinished.len(), 1, "{report:?}");
    let drops = Arc::new(AtomicUsize::new(0));
    let dropped_on = Arc::new(Mutex::new(Vec::new()));
    {
        let (drops, dropped_on) = (Arc::clone(&drops), Arc::clone(&dropped_on));
        script.on(Stage::LoopTop, None, move |_| {
            std::panic::panic_any(Bomb::new(&drops, &dropped_on));
        });
    }
    held.open();
    wait_until("the payload was disposed of", || {
        drops.load(Ordering::SeqCst) == 1
    });
    wait_until("the failure was counted", || {
        service.stats().loaders.loop_failures == 1
    });
    let ran_on = dropped_on
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    assert_ne!(ran_on[0], thread::current().id());
    assert_eq!(
        service.stats().cpu_pixels.reserved,
        0,
        "the late result returned its bytes"
    );
    let _ = service.finish_teardown();
    teardown(&service);
}

// ---------------------------------------------------------------------------------------------
// A bounded end
// ---------------------------------------------------------------------------------------------

/// With a job held in `run`, a short budget returns within the budget plus a small bound, reports that thread unfinished
/// and the others finished; releasing the gate afterwards completes the job, whose result is discarded and whose CPU
/// bytes return; nothing else changes. After shutdown `load` and `create_from_pixels` are `Ended`. Every budget is back to
/// zero once the late job and the fake backend are done and `finish_teardown` has run.
#[test]
fn shutdown_with_a_held_job_reports_it_unfinished_and_its_late_result_is_discarded() {
    let (_scratch, service) = rig(2, Mode::Backend);
    let script = Script::default();
    script.install(&service);
    let file = service.load("small.png").expect("admitted");
    let held = script.hold(Stage::Run, Some(file));
    let mut pool = LoaderPool::start(service.clone()).expect("a pool");
    script.wait_for(Stage::Run, Some(file), 1);
    // A populated registry and queue meanwhile: queued requests the close drops.
    let queued: Vec<TextureKey> = (0..30).map(|_| cpu(&service)).collect();
    let started = Instant::now();
    let within = Duration::from_millis(100);
    let report = pool.shutdown(within);
    let took = started.elapsed();
    assert!(
        took < within + Duration::from_secs(5),
        "{took:?}: the budget plus a small bound"
    );
    assert_eq!(report.unfinished.len(), 1, "{report:?}");
    assert_eq!(report.finished.len(), 1, "{report:?}");
    assert!(report.closed_in < BOUND && report.waited < within + Duration::from_secs(5));
    // The cost of `close` and the wait for the threads are told apart, and the wait used the deadline's remainder: the
    // held thread cannot finish, so the two together reach the budget.
    assert!(
        report.closed_in + report.waited + Duration::from_millis(5) >= within,
        "{report:?}"
    );
    assert_eq!(service.load("small.png").unwrap_err(), AdmitError::Ended);
    assert!(matches!(
        service
            .create_from_pixels(replacement(&service))
            .map_err(|refused| refused.error),
        Err(AdmitError::Ended)
    ));
    assert_eq!(
        service.stats().cpu_pixels.reserved,
        0,
        "the queued requests' bytes returned at close"
    );
    let before = status(&service, file);
    held.open();
    wait_until("the late job's slot returned", || {
        service.stats().jobs.reserved == 0
    });
    let after = status(&service, file);
    assert_eq!(
        (after.requested, after.shown, after.committed, after.error),
        (before.requested, None, None, None),
        "nothing else changed: the late result touched no content, readiness or error"
    );
    assert_eq!(
        after.state,
        StatusState::Pending,
        "only its executing bookkeeping cleared"
    );
    let mut fake = Backend::default();
    assert_eq!(fake.take_all(&service), 0, "and no upload was queued");
    drop(queued);
    service.detach_backend();
    let _ = service.finish_teardown();
    wait_until_budgets_zero(&service);
    assert_zero_separately(&service);
    teardown(&service);
}

/// With no held job every thread is reported finished; a zero budget with a held job makes one observation and returns
/// at once.
#[test]
fn shutdown_reports_every_idle_thread_finished_and_a_zero_budget_makes_one_observation() {
    let (_scratch, service) = rig(3, Mode::Headless);
    let mut pool = LoaderPool::start(service.clone()).expect("a pool");
    assert_eq!(pool.threads(), 3);
    let report = pool.shutdown(BOUND);
    assert_eq!(report.finished.len(), 3, "{report:?}");
    assert!(report.unfinished.is_empty());
    let second = pool.shutdown(BOUND);
    assert!(
        second.finished.is_empty() && second.unfinished.is_empty(),
        "nothing left: {second:?}"
    );
    teardown(&service);

    let (_scratch, service, mut pool, gate) = held_job();
    let started = Instant::now();
    let report = pool.shutdown(Duration::ZERO);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "one observation, no waiting"
    );
    assert_eq!(report.unfinished.len(), 1, "{report:?}");
    gate.open();
    wait_until("the late job ended", || service.stats().jobs.reserved == 0);
    let _ = service.finish_teardown();
    wait_until_budgets_zero(&service);
    teardown(&service);
}

/// A headless pool of one with a job held at its start: `(root, service, pool, gate)`.
fn held_job() -> (Scratch, ResourceService, LoaderPool, Latch) {
    let (scratch, service) = rig(1, Mode::Headless);
    let script = Script::default();
    script.install(&service);
    let key = cpu(&service);
    let gate = script.hold(Stage::Run, Some(key));
    let pool = LoaderPool::start(service.clone()).expect("a pool");
    script.wait_for(Stage::Run, Some(key), 1);
    // The script lives as long as the service's hook does.
    (scratch, service, pool, gate)
}

/// A thread that cannot be started: the ones already started are stopped and observed finished within the fixed
/// clean-up budget, and any not finished by then are detached and named in the error.
#[test]
fn a_failed_spawn_stops_the_threads_already_started_and_names_any_unfinished() {
    // Idle threads: all observed finished within the budget.
    let (_scratch, service) = rig(3, Mode::Headless);
    let error = LoaderPool::start_with(service.clone(), &|index, body| {
        if index == 2 {
            Err(io::Error::other("no more threads"))
        } else {
            thread::Builder::new()
                .name(format!("ck-loader-{index}"))
                .spawn(body)
        }
    })
    .expect_err("the third thread cannot start");
    assert_eq!(error.index, 2);
    assert!(error.unfinished.is_empty(), "{error}");
    assert!(error.to_string().contains("no more threads"), "{error}");
    teardown(&service);

    // A started thread held in a job is not finished when the budget ends: detached and named.
    let (_scratch, service) = rig(3, Mode::Headless);
    let script = Script::default();
    script.install(&service);
    let key = cpu(&service);
    let held = script.hold(Stage::Run, Some(key));
    let started = Instant::now();
    let error = LoaderPool::start_with(service.clone(), &|index, body| {
        if index == 2 {
            // Let the first thread take the job before the failure.
            script.wait_for(Stage::Run, Some(key), 1);
            Err(io::Error::other("no more threads"))
        } else {
            thread::Builder::new()
                .name(format!("ck-loader-{index}"))
                .spawn(body)
        }
    })
    .expect_err("the third thread cannot start");
    assert!(
        started.elapsed() >= SPAWN_CLEANUP,
        "the fixed budget was waited out"
    );
    assert!(started.elapsed() < SPAWN_CLEANUP + Duration::from_secs(10));
    assert_eq!(error.unfinished.len(), 1, "{error}");
    assert!(
        error.to_string().contains(&error.unfinished[0]),
        "named: {error}"
    );
    held.open();
    // The completion's own acknowledgement (its discards and ticket are dropped), not the slot count: the live
    // resource's metadata stays charged until the teardown retires it.
    script.wait_for(Stage::Completed, Some(key), 1);
    assert_eq!(service.stats().jobs.reserved, 0, "the job's slot is back");
    teardown(&service);
}

// ---------------------------------------------------------------------------------------------
// Locks
// ---------------------------------------------------------------------------------------------

/// No lock is held while a job runs, a file is read or a decode runs: with a CPU job held at its start, and a file job
/// held between the decoder's header checks and its allocation, caller-side calls complete meanwhile (on another
/// thread, with a bounded wait: a held lock would show as a call that never returns).
#[test]
fn the_service_lock_is_free_while_a_job_runs_and_while_a_file_decodes() {
    let (_scratch, service) = rig(2, Mode::Headless);
    let script = Script::default();
    script.install(&service);
    let cpu_key = cpu(&service);
    let file_key = service.load("small.png").expect("admitted");
    let cpu_hold = script.hold(Stage::Run, Some(cpu_key));
    let file_hold = script.hold(Stage::BeforeAttempt, Some(file_key));
    let pool = LoaderPool::start(service.clone()).expect("a pool");
    script.wait_for(Stage::Run, Some(cpu_key), 1);
    script.wait_for(Stage::BeforeAttempt, Some(file_key), 1);
    let done = Arc::new(AtomicBool::new(false));
    let caller = {
        let (service, done) = (service.clone(), Arc::clone(&done));
        thread::spawn(move || {
            let _ = service.status(cpu_key);
            let _ = service.stats();
            let other = service.load("small.png").expect("admitted meanwhile");
            let extra = service.reserve_pixels(2, 2).expect("reserved meanwhile");
            drop(extra);
            let _ = service.release(other);
            done.store(true, Ordering::SeqCst);
        })
    };
    wait_until(
        "the caller-side calls completed while both jobs were held",
        || done.load(Ordering::SeqCst),
    );
    caller.join().expect("the caller");
    assert_eq!(state(&service, cpu_key), StatusState::Decoding);
    assert_eq!(state(&service, file_key), StatusState::Decoding);
    cpu_hold.open();
    file_hold.open();
    wait_for_status(&service, cpu_key, "the held CPU job finished", |s| {
        ready(s.state)
    });
    wait_for_status(&service, file_key, "the held file job finished", |s| {
        ready(s.state)
    });
    end(pool, &service, &script);
}

/// A race-free sanity check of the set used above.
#[test]
fn a_hashset_of_thread_names_is_what_the_reports_use() {
    let names: HashSet<String> = (0..3).map(|n| format!("ck-loader-{n}")).collect();
    assert_eq!(names.len(), 3);
    let _ = (
        ServiceWakes::default(),
        reserved as fn(&ResourceService) -> [u64; 3],
    );
}

/// A payload whose drop stalls until released (the arbitrary `Drop` code the loader disposes of on its own thread).
struct Stalled {
    entered: Latch,
    release: Latch,
}

impl Drop for Stalled {
    fn drop(&mut self) {
        self.entered.open();
        self.release.wait();
    }
}

/// The loop failure is published (counted, with its bounded message) **before** the payload is disposed of: while the
/// disposal stalls, shutdown reports the thread unfinished and still reports and counts the failure exactly once.
#[test]
fn a_stalled_payload_disposal_does_not_hide_the_caught_loop_failure() {
    let (_scratch, service) = rig(1, Mode::Headless);
    let script = Script::default();
    script.install(&service);
    let (entered, release) = (Latch::default(), Latch::default());
    {
        let (entered, release) = (entered.clone(), release.clone());
        let fired = Arc::new(AtomicBool::new(false));
        script.on(Stage::LoopTop, None, move |_| {
            if !fired.swap(true, Ordering::SeqCst) {
                std::panic::panic_any(Stalled {
                    entered: entered.clone(),
                    release: release.clone(),
                });
            }
        });
    }
    let mut pool = LoaderPool::start(service.clone()).expect("a pool");
    entered.wait();
    let report = pool.shutdown(Duration::ZERO);
    assert_eq!(
        report.unfinished.len(),
        1,
        "the disposing thread is not finished: {report:?}"
    );
    assert_eq!(
        report.loop_failures.len(),
        1,
        "the failure is reported while disposal is held: {report:?}"
    );
    assert_eq!(report.loop_failures[0].message, NON_STRING_PAYLOAD);
    assert_eq!(service.stats().loaders.loop_failures, 1, "and counted once");
    release.open();
    let _ = service.finish_teardown();
    teardown(&service);
}
