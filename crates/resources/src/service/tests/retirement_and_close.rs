//! Quad-held reference races (F4), retirement (T14-T16), detach (T17), and close (T18) tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// Linearisation with ownership loss (F4)
// ---------------------------------------------------------------------------------------------

/// A resource whose public token is released while a reference keeps it live; returns the key and the reference.
fn kept_by_a_quad(service: &ResourceService) -> (TextureKey, TextureRef<ResourceState>) {
    let key = create(service);
    let reference = service.retain(key).expect("retained");
    service.release(key).expect("released");
    (key, reference)
}

/// F4 (b): the public token released while a reference exists: every acceptance still succeeds.
#[test]
fn f4_b_a_released_token_with_a_live_reference_still_accepts_results_commits_and_adoptions() {
    let service = service(Mode::Backend);
    let (key, reference) = kept_by_a_quad(&service);
    step(&service).expect("the job");
    let upload = uploads(&service)
        .pop()
        .expect("accepted: waiting for upload");
    assert_eq!(service.try_commit(key, 1), CommitOutcome::Committed);
    service.adopted(key, 1);
    let report = service.status_of(&reference);
    assert_eq!(
        (report.state, report.shown.map(|s| s.revision)),
        (StatusState::Ready, Some(1))
    );
    drop((upload, reference));
    teardown(&service);
}

/// F4 (a): the last reference dropped, the registry's FIFO not yet serviced by `maintain`: a current completion, a
/// commit and an adoption are each discarded or rejected, and nothing becomes committed or shown.
#[test]
fn f4_a_work_arriving_after_the_last_reference_dropped_is_rejected_before_maintain_runs() {
    let service = service(Mode::Backend);

    // A current completion.
    let (completing, reference) = kept_by_a_quad(&service);
    let job = service.take_job().expect("executing");
    let output = job.run();
    drop(reference); // retiring now; nothing has serviced it
    service.complete(output);
    let report = status(&service, completing);
    assert_eq!((report.shown, report.committed), (None, None));
    assert!(
        uploads(&service).is_empty(),
        "the result was discarded, not offered"
    );
    assert_eq!(reserved(&service)[1], 0, "its bytes came back");

    // A commit.
    let (committing, reference) = kept_by_a_quad(&service);
    step(&service).expect("the job");
    let upload = uploads(&service).pop().expect("taken");
    drop(reference);
    assert_eq!(service.try_commit(committing, 1), CommitOutcome::Rejected);
    assert_eq!(status(&service, committing).committed, None);

    // An adoption.
    let (adopting, reference) = kept_by_a_quad(&service);
    step(&service).expect("the job");
    let second = uploads(&service).pop().expect("taken");
    assert_eq!(service.try_commit(adopting, 1), CommitOutcome::Committed);
    drop(reference);
    service.adopted(adopting, 1);
    assert_eq!(
        status(&service, adopting).shown,
        None,
        "an adoption on a retiring entry is ignored"
    );

    drop((upload, second));
    // maintain then cleans all three up.
    retire_until(&service, 3);
    teardown(&service);
}

/// F4 (c): the last reference dropped on another thread while the gate holds an acceptance inside its critical
/// section: the drop completes only after the decision, and the outcome is the linear order "accepted, then retired".
#[test]
fn f4_c_a_last_drop_racing_a_commit_waits_for_the_decision_and_is_then_cleaned_up() {
    let service = service(Mode::Backend);
    let (key, reference) = kept_by_a_quad(&service);
    step(&service).expect("the job");
    let upload = uploads(&service).pop().expect("taken");

    let (inside_tx, inside) = mpsc::channel::<()>();
    let (release, release_rx) = mpsc::channel::<()>();
    let state = Mutex::new((inside_tx, release_rx));
    service.set_gate(Some(Arc::new(move || {
        let state = state.lock().unwrap();
        let _ = state.0.send(());
        let _ = state.1.recv_timeout(BOUND);
    })));

    let committer = {
        let service = service.clone();
        thread::spawn(move || service.try_commit(key, 1))
    };
    inside
        .recv_timeout(BOUND)
        .expect("the commit is inside its critical section");
    service.set_gate(None);
    let finished = Arc::new(AtomicUsize::new(0));
    let last_drop = {
        let dropped = Arc::clone(&finished);
        thread::spawn(move || {
            drop(reference);
            dropped.store(1, Ordering::SeqCst);
        })
    };
    // The drop needs the registry lock, which the commit holds: it cannot finish before the decision.
    thread::sleep(Duration::from_millis(300));
    assert_eq!(
        finished.load(Ordering::SeqCst),
        0,
        "the last drop overtook the decision"
    );
    release.send(()).expect("let the commit go on");
    assert_eq!(committer.join().expect("joined"), CommitOutcome::Committed);
    last_drop.join().expect("joined");
    // Accepted, then the entry retired: committed content on a retiring entry, which maintain cleans up.
    assert_eq!(service.registry().stats().retiring, 1);
    assert_eq!(status(&service, key).committed, Some(1));
    drop(upload);
    retire_until(&service, 1);
    assert_eq!(service.status(key), Err(HandleError::Stale(key)));
    teardown(&service);
}

// ---------------------------------------------------------------------------------------------
// Retirement: T14, T15, T16
// ---------------------------------------------------------------------------------------------

/// T14, T15, T16: after the release, the last `TextureRef` is dropped on another thread; the retiring wake fires;
/// `maintain` and the backend's `retired` then free the slot, with no create, replace, status or release in between.
#[test]
fn t14_t15_t16_retirement_needs_no_later_caller_action() {
    let calls = Calls::default();
    let service = calls.service(Mode::Backend);
    let key = create(&service);
    step(&service).expect("the job");
    let kept = backend_adopts(&service);
    let reference = service.retain(key).expect("retained");
    service.release(key).expect("released");
    assert_eq!(calls.counts()[2], 0, "a reference still keeps it live");
    let dropper = thread::spawn(move || drop(reference));
    wait_until("the retiring wake", || calls.counts()[2] >= 1);
    dropper.join().expect("joined");
    assert!(service.retirement_pending());
    // T15: maintain starts the clean-up and asks the backend to retire.
    assert_eq!(
        service.maintain(8),
        Maintained {
            started: 1,
            finished: 0
        }
    );
    assert!(!service.retirement_pending());
    let mut asked = Vec::new();
    assert_eq!(service.take_retirements(&mut asked, 8), 1);
    assert_eq!(asked, [key]);
    // Still not finished: the backend has not proved nothing remains in use.
    assert_eq!(service.maintain(8), Maintained::default());
    drop(kept);
    // T16: `retired` completes it; the slot is reusable at the next generation.
    service.retired(key);
    assert_eq!(
        service.maintain(8),
        Maintained {
            started: 0,
            finished: 1
        }
    );
    let next = create(&service);
    assert_eq!(
        (next.slot(), next.generation()),
        (key.slot(), key.generation() + 1)
    );
    assert_eq!(service.status(key), Err(HandleError::Stale(key)));
    teardown(&service);
}

/// T15: maintain drops the queued request and a revision waiting for upload (returning their bytes) and marks an
/// executing job discard-only; the resource waits for that job's `complete`.
#[test]
fn t15_maintain_drops_queued_and_waiting_work_and_waits_for_an_executing_job() {
    let service = service(Mode::Headless);
    // A queued request.
    let queued = create(&service);
    // An executing job with a queued successor.
    let busy = create(&service);
    let first = loop {
        let job = service.take_job().expect("a job");
        if job.key() == busy {
            break job;
        }
        service.complete(job.run());
    };
    replace(&service, busy);
    assert!(reserved(&service)[1] >= 32);
    service.release(queued).expect("released");
    service.release(busy).expect("released");
    let cpu_before = reserved(&service)[1];
    assert_eq!(
        service.maintain(8),
        Maintained {
            started: 2,
            finished: 1
        }
    );
    // `queued` finished at once (headless: no backend); `busy` waits for its job. Its queued successor was dropped.
    assert!(
        reserved(&service)[1] < cpu_before,
        "the queued sources' bytes came back"
    );
    assert_eq!(service.status(queued), Err(HandleError::Stale(queued)));
    assert_eq!(status(&service, busy).requested, 2);
    service.complete(first.run());
    assert_eq!(
        service.maintain(8),
        Maintained {
            started: 0,
            finished: 1
        }
    );
    assert_eq!(service.registry().stats().retiring, 0);
    teardown(&service);
}

/// T15 in `Backend` mode: a revision waiting for upload is dropped at once.
#[test]
fn t15_a_revision_waiting_for_upload_is_dropped_when_the_resource_retires() {
    let service = service(Mode::Backend);
    let key = create(&service);
    step(&service).expect("the job");
    assert_eq!(reserved(&service)[1], 16);
    service.release(key).expect("released");
    let _ = service.maintain(8);
    assert_eq!(
        reserved(&service)[1],
        0,
        "the waiting revision's bytes returned"
    );
    assert!(uploads(&service).is_empty());
    teardown(&service);
}

// ---------------------------------------------------------------------------------------------
// Detach, close: T17, T18
// ---------------------------------------------------------------------------------------------

/// T17: after `detach_backend` no upload is offered, waiting revisions are dropped, a pending commit is rejected,
/// results are discarded, and retirement no longer waits for `retired`.
#[test]
fn t17_detach_stops_uploads_rejects_commits_discards_results_and_retirement_stops_waiting() {
    let service = service(Mode::Backend);
    let taken = create(&service);
    let _waiting = create(&service);
    let running = create(&service);
    let retiring = create(&service);
    step(&service).expect("taken's job");
    step(&service).expect("waiting's job");
    let mut out = Vec::new();
    service.take_uploads(&mut out, 1); // `taken` is with the backend
    assert_eq!(out[0].key, taken);
    let job = service.take_job().expect("running's job");
    assert_eq!(job.key(), running);
    service.release(retiring).expect("released");
    assert_eq!(
        service.maintain(8),
        Maintained {
            started: 1,
            finished: 0
        },
        "waits for the backend"
    );
    let cpu_before = reserved(&service)[1];

    service.detach_backend();
    assert_eq!(
        reserved(&service)[1],
        cpu_before - 16,
        "the waiting revision was dropped"
    );
    assert_eq!(service.take_uploads(&mut out, 8), 0, "no upload is offered");
    assert_eq!(
        service.try_commit(taken, 1),
        CommitOutcome::Rejected,
        "a pending commit is rejected"
    );
    service.complete(job.run());
    assert_eq!(
        status(&service, running).state,
        StatusState::Pending,
        "the late result was discarded"
    );
    // Retirement finishes without `retired`.
    assert_eq!(
        service.maintain(8),
        Maintained {
            started: 0,
            finished: 1
        }
    );
    service.detach_backend(); // idempotent
    drop(out);
    teardown(&service);
}

/// T18: `close` moves the queued and waiting work out and drops it after the locks, so their reservations are back when
/// it returns; the rest reaches zero through `complete`, the backend's drops, `maintain` and `finish_retirement`.
#[test]
fn t18_close_returns_the_queued_and_waiting_reservations_before_it_returns() {
    let service = service(Mode::Backend);
    // 4 queued; 3 waiting for upload; 2 with the backend; 2 executing.
    let queued: Vec<_> = (0..4).map(|_| create(&service)).collect();
    let _ = &queued;
    let executing: Vec<_> = (0..2).map(|_| service.take_job().expect("a job")).collect();
    let outputs: Vec<_> = executing.into_iter().map(Job::run).collect();
    let mut held = Vec::new();
    for _ in 0..5 {
        create(&service);
    }
    // Finish five of them, take two of those.
    for _ in 0..5 {
        step(&service).expect("a job");
    }
    service.take_uploads(&mut held, 2);
    let before = reserved(&service);
    // queued: 4+... the exact numbers are not the point: after close, only what is executing or held remains.
    service.close();
    let after = reserved(&service);
    assert!(
        after[0] < before[0] && after[1] < before[1],
        "{before:?} -> {after:?}"
    );
    // What remains: the two executing jobs (job slots, their sources) and the two Arcs the backend holds.
    assert_eq!(after[0], 2, "only the executing jobs hold job slots");
    assert_eq!(
        after[1],
        2 * 16 + 2 * 16,
        "only the executing sources and the backend's revisions hold bytes"
    );
    for output in outputs {
        service.complete(output); // discarded: the service is closed
    }
    assert_eq!(reserved(&service)[0], 0);
    assert_eq!(reserved(&service)[1], 2 * 16);
    drop(held);
    assert!(service.take_job().is_none());
    let refused = service
        .create_from_pixels(opaque(&service, 2, 2))
        .expect_err("ended");
    assert_eq!(refused.error, AdmitError::Ended);
    drop(refused);
    service.close(); // a second close does nothing
    teardown(&service);
}

#[test]
fn close_ends_public_ownership_everywhere_and_retirement_still_finishes() {
    let service = service(Mode::Headless);
    let plain = create(&service);
    let kept = create(&service);
    let reference = service.retain(kept).expect("retained");
    service.close();
    assert_eq!(service.check(plain), Err(HandleError::Closed));
    assert_eq!(service.retain(plain).unwrap_err(), HandleError::Closed);
    assert_eq!(service.release(plain), Err(HandleError::Closed));
    assert!(
        service.status(plain).is_ok(),
        "the owner's snapshot keeps working"
    );
    assert_eq!(
        service.maintain(8),
        Maintained {
            started: 1,
            finished: 1
        }
    );
    drop(reference);
    assert_eq!(
        service.maintain(8),
        Maintained {
            started: 1,
            finished: 1
        }
    );
    teardown(&service);
}
