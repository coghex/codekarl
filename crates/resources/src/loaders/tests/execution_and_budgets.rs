//! Loader pool concurrency, panicking jobs, teardown ownership, and budget accounting tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// The pool
// ---------------------------------------------------------------------------------------------

/// With N workers at most N jobs run at once (held at their start), and never two for one resource: a replacement
/// admitted while a job of the resource is held waits for it.
#[test]
fn at_most_n_jobs_run_at_once_and_never_two_for_one_resource() {
    const WORKERS: u32 = 3;
    let (_scratch, service) = rig(WORKERS, Mode::Headless);
    let script = Script::default();
    script.install(&service);
    let (active, peak) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let running: Arc<Mutex<Vec<TextureKey>>> = Arc::default();
    let doubled = Arc::new(AtomicBool::new(false));
    {
        let (active, peak, running, doubled) = (
            Arc::clone(&active),
            Arc::clone(&peak),
            Arc::clone(&running),
            Arc::clone(&doubled),
        );
        script.on(Stage::Run, None, move |key| {
            let now = active.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(now, Ordering::SeqCst);
            let key = key.expect("a job has a key");
            let mut running = running.lock().unwrap_or_else(PoisonError::into_inner);
            if running.contains(&key) {
                doubled.store(true, Ordering::SeqCst);
            }
            running.push(key);
        });
    }
    {
        let (active, running) = (Arc::clone(&active), Arc::clone(&running));
        script.on(Stage::Ran, None, move |key| {
            active.fetch_sub(1, Ordering::SeqCst);
            running
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|running| Some(*running) != key);
        });
    }
    let gate = script.hold(Stage::Run, None);
    let keys: Vec<TextureKey> = (0..8).map(|_| cpu(&service)).collect();
    let pool = LoaderPool::start(service.clone()).expect("a pool");
    script.wait_for(Stage::Run, None, WORKERS as usize);
    // A replacement for a resource whose job is held: it queues behind it.
    assert_eq!(
        service.replace_pixels(keys[0], replacement(&service)).ok(),
        Some(2)
    );
    gate.open();
    for key in &keys {
        wait_for_status(&service, *key, "every job ran", |s| ready(s.state));
    }
    wait_for_status(&service, keys[0], "the replacement ran", |s| {
        s.shown.map(|shown| shown.revision) == Some(2)
    });
    assert_eq!(
        peak.load(Ordering::SeqCst),
        WORKERS as usize,
        "at most N at once, and N were"
    );
    assert!(
        !doubled.load(Ordering::SeqCst),
        "two jobs ran for one resource"
    );
    end(pool, &service, &script);
}

/// Jobs queued while every worker sleeps are picked up: no lost wake, over many rounds each with a bounded wait.
#[test]
fn a_job_queued_while_every_worker_sleeps_is_picked_up() {
    const WORKERS: u32 = 2;
    let (_scratch, service) = rig(WORKERS, Mode::Headless);
    let pool = LoaderPool::start(service.clone()).expect("a pool");
    for round in 0..150 {
        wait_until("every worker asleep", || {
            service.waiting_loaders() == WORKERS as usize
        });
        let key = if round % 2 == 0 {
            cpu(&service)
        } else {
            service.load("small.png").expect("admitted")
        };
        wait_for_status(&service, key, "the sleeping pool picked the job up", |s| {
            ready(s.state)
        });
        service.release(key).expect("released");
    }
    end(pool, &service, &Script::default());
}

/// Dropping the last `TextureRef` on the test thread, with no service call, gets the resource retired by the pool: the
/// registry's retiring wake reaches a sleeping loader.
#[test]
fn dropping_the_last_reference_gets_the_resource_retired_by_the_pool() {
    let (_scratch, service) = rig(2, Mode::Headless);
    let pool = LoaderPool::start(service.clone()).expect("a pool");
    let key = cpu(&service);
    let reference = service.retain(key).expect("a reference");
    wait_for_status(&service, key, "the job ran", |s| ready(s.state));
    service.release(key).expect("public ownership ends");
    wait_until("every worker asleep", || service.waiting_loaders() == 2);
    drop(reference);
    wait_until("the pool retired it", || {
        let registry = service.stats().registry;
        registry.live == 0 && registry.retiring == 0
    });
    end(pool, &service, &Script::default());
}

/// Headless (§8.3): the same pool runs CPU and file jobs, statuses reach `cpu_ready` or `failed`, and the run ends with
/// `shutdown` then `finish_teardown`.
#[test]
fn a_headless_pool_runs_cpu_and_file_jobs_to_cpu_ready_or_failed_and_ends_finitely() {
    let (scratch, service) = rig(2, Mode::Headless);
    std::fs::write(scratch.path().join("garbage.png"), b"not a png").expect("a file");
    let pool = LoaderPool::start(service.clone()).expect("a pool");
    let good = service.load("small.png").expect("admitted");
    let bad = service.load("garbage.png").expect("admitted");
    let missing = service.load("missing.png").expect("admitted");
    let from_cpu = cpu(&service);
    wait_for_status(&service, good, "the good file", |s| {
        s.state == StatusState::CpuReady
    });
    wait_for_status(&service, from_cpu, "the CPU source", |s| {
        s.state == StatusState::CpuReady
    });
    for key in [bad, missing] {
        let failed = wait_for_status(&service, key, "the bad file", |s| {
            s.state == StatusState::Failed
        });
        assert!(failed.error.is_some());
    }
    end(pool, &service, &Script::default());
}

// ---------------------------------------------------------------------------------------------
// Panics in a job
// ---------------------------------------------------------------------------------------------

/// A job made to panic, with an ordinary payload, with a payload whose `Drop` panics, and (for a file) after its
/// reservation was granted, fails its request with the message, returns its reservations, and the thread runs the next
/// job. Negative control: without the per-job `catch_unwind` the thread ends and the next job is never run.
#[test]
fn a_panicking_job_fails_its_request_returns_its_reservations_and_the_thread_runs_the_next() {
    let (_scratch, service) = rig(1, Mode::Headless);
    let script = Script::default();
    script.install(&service);
    let ordinary = cpu(&service);
    let bomb = cpu(&service);
    let file = service.load("small.png").expect("admitted");
    let next = cpu(&service);
    let drops = Arc::new(AtomicUsize::new(0));
    let dropped_on = Arc::new(Mutex::new(Vec::new()));
    script.on(Stage::Run, Some(ordinary), |_| panic!("boom"));
    {
        let (drops, dropped_on) = (Arc::clone(&drops), Arc::clone(&dropped_on));
        script.on(Stage::Run, Some(bomb), move |_| {
            std::panic::panic_any(Bomb::new(&drops, &dropped_on));
        });
    }
    script.on(Stage::Reserved, Some(file), |_| {
        panic!("after the reservation")
    });
    let pool = LoaderPool::start(service.clone()).expect("a pool");

    let failed = wait_for_status(
        &service,
        ordinary,
        "the ordinary panic failed its request",
        |s| s.state == StatusState::Failed,
    );
    assert_eq!(
        failed.error.expect("an error").message(),
        "the loader panicked: boom"
    );
    let failed = wait_for_status(&service, bomb, "the bomb failed its request", |s| {
        s.state == StatusState::Failed
    });
    assert_eq!(
        failed.error.expect("an error").message(),
        format!("the loader panicked: {NON_STRING_PAYLOAD}")
    );
    let failed = wait_for_status(&service, file, "the file job failed its request", |s| {
        s.state == StatusState::Failed
    });
    assert_eq!(
        failed.error.expect("an error").message(),
        "the loader panicked: after the reservation"
    );
    wait_for_status(&service, next, "the thread ran the next job", |s| {
        ready(s.state)
    });
    assert_eq!(
        drops.load(Ordering::SeqCst),
        1,
        "the payload was dropped, once"
    );
    let ran_on = dropped_on
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    assert_eq!(ran_on.len(), 1);
    assert_ne!(ran_on[0], thread::current().id(), "on the loader thread");
    // Readiness is published before the completion drops its discards and its ticket: the returns are waited for.
    wait_until_job_budgets_returned(&service);
    let stats = service.stats();
    assert_eq!(stats.loaders.job_panics, 3);
    assert_eq!(stats.jobs.reserved, 0, "every job slot returned");
    assert_eq!(
        stats.cpu_pixels.reserved, 0,
        "every CPU reservation returned"
    );
    end(pool, &service, &script);
}

// ---------------------------------------------------------------------------------------------
// Teardown ownership
// ---------------------------------------------------------------------------------------------

/// (a) The last loader is held in a job of a resource whose last reference is dropped; shutdown detaches it; its late
/// completion finishes the retirement inline.
#[test]
fn a_detached_loader_finishes_the_retirement_of_its_resource_at_its_late_completion() {
    let (_scratch, service) = rig(1, Mode::Headless);
    let script = Script::default();
    script.install(&service);
    let key = service.load("small.png").expect("admitted");
    let held = script.hold(Stage::Run, Some(key));
    let reference = service.retain(key).expect("a reference");
    service.release(key).expect("public ownership ends");
    let mut pool = LoaderPool::start(service.clone()).expect("a pool");
    script.wait_for(Stage::Run, Some(key), 1);
    drop(reference);
    let report = pool.shutdown(Duration::ZERO);
    assert_eq!(
        report.unfinished,
        vec!["ck-loader-0".to_owned()],
        "{report:?}"
    );
    // The loader is detached: nobody else drains. The teardown drains the key; the executing job blocks it.
    assert_eq!(service.finish_teardown().finished, 0);
    assert_eq!(service.stats().registry.retiring, 1);
    held.open();
    wait_until("the late completion finished it inline", || {
        service.stats().loaders.inline_finishes == 1
    });
    // The counter is published before the completion has dropped the state and returned the job's slot, metadata and
    // bytes (see the control below): the returned budgets are waited for, never assumed from the counter.
    wait_until_returned(&service);
    assert_eq!(service.stats().registry.retiring, 0);
    assert_zero_separately(&service);
    teardown(&service);
}

/// The control for readiness before cleanup: with the completion held after it published the result, the request
/// already reads as ready, while its job slot is still charged - so readiness is not a join. Released, the completion
/// finishes and the slot is back.
#[test]
fn a_ready_request_still_holds_its_job_slot_until_its_completion_has_cleaned_up() {
    let (_scratch, service) = rig(1, Mode::Headless);
    let script = Script::default();
    script.install(&service);
    let key = cpu(&service);
    let published = script.hold(Stage::Published, Some(key));
    let pool = LoaderPool::start(service.clone()).expect("a pool");
    wait_for_status(&service, key, "the request read as ready", |s| {
        ready(s.state)
    });
    assert_eq!(
        service.stats().jobs.reserved,
        1,
        "ready, and the slot is not yet back: readiness is no join"
    );
    published.open();
    script.wait_for(Stage::Completed, Some(key), 1);
    wait_until_job_budgets_returned(&service);
    assert_eq!(service.stats().jobs.reserved, 0, "job slots");
    end(pool, &service, &script);
}

/// The control for the order of a ticket's returns: with the completion held between its slot's return and its
/// metadata charge's, the job slots read zero while the charge is still counted - so a slot count of zero is not the
/// end of the cleanup. Released, exactly one job's metadata charge goes back.
#[test]
fn a_returned_job_slot_does_not_mean_the_metadata_charge_is_back() {
    let (_scratch, service) = rig(1, Mode::Headless);
    let script = Script::default();
    script.install(&service);
    let key = cpu(&service);
    let between = script.hold(Stage::SlotReturned, None);
    let pool = LoaderPool::start(service.clone()).expect("a pool");
    script.wait_for(Stage::SlotReturned, None, 1);
    let held = service.stats();
    assert_eq!(held.jobs.reserved, 0, "the slot is back");
    assert!(
        held.metadata.reserved >= crate::service::JOB_METADATA_BYTES,
        "and the job's metadata charge is still counted: {held:?}"
    );
    between.open();
    script.wait_for(Stage::Completed, Some(key), 1);
    wait_until_job_budgets_returned(&service);
    let after = service.stats();
    assert_eq!(
        held.metadata.reserved - after.metadata.reserved,
        crate::service::JOB_METADATA_BYTES,
        "exactly the job's charge went back: {held:?} then {after:?}"
    );
    end(pool, &service, &script);
}

/// The control for the early counter: with the completing loader held between the inline finish and the cleanup, the
/// counter already says one, while the job's slot is still reserved - so the counter is not a join. Released, the
/// budgets reach zero.
#[test]
fn the_inline_finish_counter_is_visible_before_the_late_completion_has_returned_its_budgets() {
    let (_scratch, service) = rig(1, Mode::Headless);
    let script = Script::default();
    script.install(&service);
    let key = service.load("small.png").expect("admitted");
    let run = script.hold(Stage::Run, Some(key));
    let finished = script.hold(Stage::Finished, Some(key));
    let reference = service.retain(key).expect("a reference");
    service.release(key).expect("public ownership ends");
    let mut pool = LoaderPool::start(service.clone()).expect("a pool");
    script.wait_for(Stage::Run, Some(key), 1);
    drop(reference);
    let report = pool.shutdown(Duration::ZERO);
    assert_eq!(report.unfinished.len(), 1, "{report:?}");
    assert_eq!(service.finish_teardown().finished, 0);
    run.open();
    script.wait_for(Stage::Finished, Some(key), 1);
    let stats = service.stats();
    assert_eq!(
        stats.loaders.inline_finishes, 1,
        "the counter is already published"
    );
    assert_eq!(
        stats.jobs.reserved, 1,
        "the job's slot is not yet back: the counter is no join"
    );
    finished.open();
    wait_until_returned(&service);
    assert_zero_separately(&service);
    teardown(&service);
}

/// (b) The last `TextureRef` is dropped after every loader exited and before `finish_teardown`, which then finishes it.
#[test]
fn a_reference_dropped_after_the_pool_ended_is_finished_by_the_teardown() {
    let (_scratch, service) = rig(2, Mode::Headless);
    let key = service.load("small.png").expect("admitted");
    let reference = service.retain(key).expect("a reference");
    let mut pool = LoaderPool::start(service.clone()).expect("a pool");
    wait_for_status(&service, key, "the job ran", |s| ready(s.state));
    let report = pool.shutdown(BOUND);
    assert_eq!(report.finished.len(), 2, "{report:?}");
    drop(reference);
    assert_eq!(
        service.stats().registry.retiring,
        1,
        "waiting for the drain"
    );
    assert_eq!(service.finish_teardown().finished, 1);
    assert_eq!(service.stats().loaders.referenced_at_teardown, 0);
    assert_zero_separately(&service);
    teardown(&service);
}

/// (c) A late backend `retired` after shutdown finishes the retirement inline.
#[test]
fn a_late_backend_proof_after_the_pool_ended_finishes_the_retirement_inline() {
    let (_scratch, service) = rig(1, Mode::Backend);
    let key = service.load("small.png").expect("admitted");
    let reference = service.retain(key).expect("a reference");
    let mut pool = LoaderPool::start(service.clone()).expect("a pool");
    wait_for_status(&service, key, "the job ran", |s| {
        s.state == StatusState::Uploading
    });
    let mut fake = Backend::default();
    fake.take_all(&service);
    let report = pool.shutdown(BOUND);
    assert!(report.unfinished.is_empty(), "{report:?}");
    // `close` ended public ownership everywhere; the reference is all that is left.
    drop(reference);
    fake.release_all();
    assert_eq!(
        service.finish_teardown().finished,
        0,
        "the backend's proof is awaited"
    );
    service.retired(key);
    assert_eq!(service.stats().loaders.inline_finishes, 1);
    assert_zero_separately(&service);
    teardown(&service);
}
