//! Wake delivery, lock-free drops, churn, FIFO, and bounded scan (F1-F3) tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// Wakes, locks, order and bounds
// ---------------------------------------------------------------------------------------------

#[test]
fn the_wakes_fire_when_a_queue_goes_non_empty_with_both_locks_free() {
    let calls = Calls::default();
    let service = calls.service(Mode::Backend);
    let first = create(&service);
    assert_eq!(calls.counts(), [1, 0, 0], "the job queue went non-empty");
    let second = create(&service);
    assert_eq!(
        calls.counts(),
        [1, 0, 0],
        "it was already non-empty: no second wake"
    );
    step(&service).expect("first");
    step(&service).expect("second");
    assert_eq!(
        calls.counts()[1],
        1,
        "one wake for the two revisions waiting"
    );
    // Draining the queue empties it, so the next arrival wakes again.
    let kept = backend_adopts(&service);
    replace(&service, first);
    assert_eq!(calls.counts()[0], 2);
    // The retirement wake: release of an unreferenced resource.
    service.release(second).expect("released");
    assert_eq!(calls.counts()[2], 1);
    let _ = service.maintain(8);
    let mut keys = Vec::new();
    service.take_retirements(&mut keys, 8);
    drop(kept);
    for key in keys {
        service.retired(key);
    }
    assert_eq!(
        calls.under_lock.load(Ordering::SeqCst),
        0,
        "a wake ran with a lock held"
    );
    teardown(&service);
}

/// The drop probe: no pixel buffer, source, revision or resource state is dropped with a lock held, across T2, T6, T15,
/// T16, T17 and T18 (the other tests assert the same at their end).
#[test]
fn no_value_is_dropped_with_a_lock_held_across_the_transitions_that_drop_values() {
    let before = lockdebug::violations();
    let service = service(Mode::Backend);
    // T2: a replaced queued request.
    let key = create(&service);
    replace(&service, key);
    // T6: a superseded and a retiring result.
    let job = service.take_job().expect("a job");
    let output = job.run();
    replace(&service, key);
    service.complete(output);
    // T15 and T16.
    service.release(key).expect("released");
    let _ = service.maintain(8);
    let mut keys = Vec::new();
    service.take_retirements(&mut keys, 8);
    for key in keys {
        service.retired(key);
    }
    let _ = service.maintain(8);
    // T17 and T18.
    let other = create(&service);
    step(&service).expect("a job");
    service.detach_backend();
    let _ = other;
    teardown(&service);
    assert_eq!(lockdebug::violations(), before);
}

#[test]
fn a_service_built_with_a_bad_limit_or_an_exhausted_ledger_identity_is_refused() {
    let error = ResourceService::new(limits(0, 1), Mode::Headless).unwrap_err();
    assert!(
        matches!(
            error,
            ServiceError::Limits(LimitsError {
                field: "max_textures",
                ..
            })
        ),
        "{error:?}"
    );
    let exhausted = ResourceService::build(
        ResourceLimits::DEFAULT,
        Mode::Headless,
        ServiceWakes::default(),
        None,
        Err(LedgerIdsExhausted),
    )
    .unwrap_err();
    assert_eq!(exhausted, ServiceError::Ledger(LedgerIdsExhausted));
}

/// A long scripted churn with tiny limits: the queues and the budgets never exceed their bounds, and everything drains.
#[test]
fn order_and_bounds_hold_under_a_long_scripted_churn() {
    let service = small(4, 3, Mode::Backend);
    let mut keys: Vec<TextureKey> = Vec::new();
    let mut held: Vec<UploadRequest> = Vec::new();
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for round in 0..2000 {
        match next() % 8 {
            0 => {
                if let Ok(key) = service.create_from_pixels(opaque(&service, 1, 1)) {
                    keys.push(key);
                }
            }
            1 | 2 => {
                if let Some(key) =
                    keys.get(usize::try_from(next()).unwrap_or(0) % keys.len().max(1))
                {
                    let _ = service.replace_pixels(*key, opaque(&service, 1, 1));
                }
            }
            3 => {
                if !keys.is_empty() {
                    let index = usize::try_from(next()).unwrap_or(0) % keys.len();
                    let key = keys.swap_remove(index);
                    let _ = service.release(key);
                }
            }
            4 | 5 => {
                let _ = step(&service);
            }
            6 => {
                let mut out = Vec::new();
                service.take_uploads(&mut out, 2);
                for upload in out {
                    if service.try_commit(upload.key, upload.revision) == CommitOutcome::Committed {
                        service.adopted(upload.key, upload.revision);
                    }
                    held.push(upload);
                }
                if held.len() > 3 {
                    held.drain(..2);
                }
            }
            _ => {
                let _ = service.maintain(4);
                let mut asked = Vec::new();
                service.take_retirements(&mut asked, 4);
                for key in asked {
                    service.retired(key);
                }
            }
        }
        let stats = service.stats();
        assert!(stats.jobs.reserved <= 3, "round {round}: {stats:?}");
        assert!(service.queue_lengths()[0] <= 3 && service.queue_lengths()[1] <= 4);
        let registry = stats.registry;
        assert_eq!(
            registry.live + registry.retiring + registry.exhausted + registry.free,
            4,
            "round {round}"
        );
        assert!(registry.live <= 4);
    }
    drop(held);
    teardown(&service);
}

/// Jobs and uploads come out in the order they were admitted.
#[test]
fn jobs_and_uploads_come_out_fifo() {
    let service = service(Mode::Backend);
    let keys: Vec<_> = (0..5).map(|_| create(&service)).collect();
    let mut order = Vec::new();
    while let Some((key, _)) = step(&service) {
        order.push(key);
    }
    assert_eq!(order, keys);
    let taken: Vec<_> = uploads(&service).iter().map(|u| u.key).collect();
    assert_eq!(taken, keys);
    teardown(&service);
}

// ---------------------------------------------------------------------------------------------
// Review 1 (CK-107): F1 retirement continuation, F2 upload order, F3 bounded steps
// ---------------------------------------------------------------------------------------------

/// A wake-driven owner: it calls `maintain(limit)` once per retirement wake or pending flag it has not yet answered,
/// and does nothing else (no release, proof, completion or other caller edit). Returns how many steps it took; fails
/// the test if it would spin.
fn owner_driven_by_the_protocol(service: &ResourceService, calls: &Calls, limit: usize) -> usize {
    let mut seen = calls.counts()[2];
    let mut steps = 0;
    while service.retirement_pending() || calls.counts()[2] != seen {
        seen = calls.counts()[2];
        let _ = service.maintain(limit);
        steps += 1;
        assert!(steps <= 20, "the owner would spin: {steps} steps");
    }
    steps
}

/// F1: B's backend proof arrives behind A's, which is still outstanding; with a step of one resource, the owner driven
/// only by the wake and the pending flag still finishes B, and then stops asking.
#[test]
fn f1_a_ready_retirement_behind_a_blocked_one_is_finished_by_the_wake_driven_owner() {
    let calls = Calls::default();
    let service = calls.service(Mode::Backend);
    let (a, b) = (create(&service), create(&service));
    service.release(a).expect("released");
    service.release(b).expect("released");
    assert_eq!(
        service.maintain(8),
        Maintained {
            started: 2,
            finished: 0
        }
    );
    let mut asked = Vec::new();
    service.take_retirements(&mut asked, 8);
    assert_eq!(asked, [a, b]);
    // Nothing is pending: a complete scan found both blocked.
    let _ = owner_driven_by_the_protocol(&service, &calls, 1);
    assert!(!service.retirement_pending());
    // B's proof arrives; A's does not.
    service.retired(b);
    assert!(service.retirement_pending());
    let steps = owner_driven_by_the_protocol(&service, &calls, 1);
    assert_eq!(steps, 2, "A (blocked) first, then B");
    assert_eq!(service.status(b), Err(HandleError::Stale(b)), "B was freed");
    assert!(
        service.status(a).is_ok(),
        "A is still waiting for its proof"
    );
    assert!(
        !service.retirement_pending(),
        "only blocked work is left: no more asking"
    );
    assert_eq!(owner_driven_by_the_protocol(&service, &calls, 1), 0);
    service.retired(a);
    let _ = owner_driven_by_the_protocol(&service, &calls, 1);
    assert_eq!(service.status(a), Err(HandleError::Stale(a)));
    teardown(&service);
}

/// F1, the completion-woken case (no backend): B's job ends behind A's, which still runs.
#[test]
fn f1_a_retirement_woken_by_a_completion_is_finished_behind_a_blocked_one() {
    let calls = Calls::default();
    let service = calls.service(Mode::Headless);
    let (a, b) = (create(&service), create(&service));
    let first = service.take_job().expect("a's job");
    let second = service.take_job().expect("b's job");
    assert_eq!((first.key(), second.key()), (a, b));
    service.release(a).expect("released");
    service.release(b).expect("released");
    assert_eq!(
        service.maintain(8),
        Maintained {
            started: 2,
            finished: 0
        }
    );
    let _ = owner_driven_by_the_protocol(&service, &calls, 1);
    assert!(!service.retirement_pending());
    // B's job ends (its result is discarded): the completion wakes the owner.
    service.complete(second.run());
    assert!(service.retirement_pending());
    let steps = owner_driven_by_the_protocol(&service, &calls, 1);
    assert_eq!(steps, 2);
    assert_eq!(service.status(b), Err(HandleError::Stale(b)));
    assert!(service.status(a).is_ok());
    service.complete(first.run());
    let _ = owner_driven_by_the_protocol(&service, &calls, 1);
    assert_eq!(service.status(a), Err(HandleError::Stale(a)));
    teardown(&service);
}

/// F1: many blocked resources and a step of one: the owner takes a bounded number of steps and then stops.
#[test]
fn f1_a_scan_that_finds_only_blocked_work_stops_asking_to_be_called() {
    let calls = Calls::default();
    let service = calls.service(Mode::Backend);
    let keys: Vec<_> = (0..6).map(|_| create(&service)).collect();
    for key in &keys {
        service.release(*key).expect("released");
    }
    let steps = owner_driven_by_the_protocol(&service, &calls, 1);
    assert!(steps <= keys.len() * 2 + 2, "{steps}");
    assert!(!service.retirement_pending());
    assert_eq!(
        service.registry().stats().retiring,
        6,
        "all still blocked on the backend"
    );
    let mut asked = Vec::new();
    service.take_retirements(&mut asked, 16);
    for key in asked {
        service.retired(key);
        let _ = owner_driven_by_the_protocol(&service, &calls, 1);
    }
    assert_eq!(service.registry().stats().retiring, 0);
    teardown(&service);
}

/// F2: A1 and B1 finish, A is replaced and A2 finishes before the backend pulls: B1 has waited longer than A2.
#[test]
fn f2_a_replacement_takes_its_own_place_in_upload_order_behind_the_older_revision_of_another_resource()
 {
    let service = service(Mode::Backend);
    let (a, b) = (create(&service), create(&service));
    step(&service).expect("a1");
    step(&service).expect("b1");
    assert_eq!(service.queued_keys().1, [a, b]);
    replace(&service, a); // a2: a1's waiting revision is dropped, and its position goes with it
    assert_eq!(
        service.queued_keys().1,
        [b],
        "the superseded revision left the queue"
    );
    step(&service).expect("a2");
    assert_eq!(service.queued_keys().1, [b, a], "a2 queues behind b1");
    let mut out = Vec::new();
    assert_eq!(service.take_uploads(&mut out, 1), 1);
    assert_eq!((out[0].key, out[0].revision), (b, 1), "b1 waited longer");
    assert_eq!(service.take_uploads(&mut out, 1), 1);
    assert_eq!((out[1].key, out[1].revision), (a, 2));
    drop(out);
    teardown(&service);
}

/// F2: a replacement that fails removes the stale position and leaves no upload for the resource.
#[test]
fn f2_a_failed_replacement_leaves_no_stale_upload_position() {
    let service = service(Mode::Backend);
    let (a, b) = (create(&service), create(&service));
    step(&service).expect("a1");
    step(&service).expect("b1");
    let reservation = service.reserve_pixels(2, 2).expect("reserved");
    let bad = CpuPixels::premultiplied(reservation, [9, 0, 0, 1].repeat(4)).expect("length");
    service.replace_pixels(a, bad).expect("admitted");
    assert_eq!(service.queued_keys().1, [b]);
    step(&service).expect("a2 fails");
    assert_eq!(
        service.queued_keys().1,
        [b],
        "no stale position for the failed replacement"
    );
    assert_eq!(status(&service, a).state, StatusState::Failed);
    let offered: Vec<_> = uploads(&service)
        .iter()
        .map(|u| (u.key, u.revision))
        .collect();
    assert_eq!(offered, [(b, 1)]);
    teardown(&service);
}

/// F3: retiring one resource does the same bounded work whatever the backlog of unrelated queued resources.
#[test]
fn f3_maintain_retiring_one_resource_does_work_independent_of_the_backlog() {
    let mut costs = Vec::new();
    for backlog in [10_u32, 400, 3000] {
        let service = small(4096, 4096, Mode::Headless);
        let keys: Vec<_> = (0..backlog)
            .map(|_| {
                service
                    .create_from_pixels(opaque(&service, 1, 1))
                    .expect("admitted")
            })
            .collect();
        // Half have finished jobs (waiting would need a backend); the rest stay queued. The one to retire is in the middle.
        let target = keys[keys.len() / 2];
        let before = service.work_done();
        service.release(target).expect("released");
        let done = service.maintain(1);
        assert_eq!(done.started, 1);
        let after = service.work_done();
        costs.push((after.0 - before.0, after.1 - before.1));
        drop(keys);
        teardown(&service);
    }
    assert!(costs.windows(2).all(|pair| pair[0] == pair[1]), "{costs:?}");
    assert!(
        costs[0].1 <= 12,
        "a constant number of queue nodes: {costs:?}"
    );
}

/// F3: a bounded pull looks at a bounded number of queued resources, even when many are retiring and not yet cleaned up;
/// when its budget ends with work left it asks to be called again.
#[test]
fn f3_pulls_look_at_a_bounded_number_of_resources_and_ask_again_when_work_is_left() {
    let calls = Calls::default();
    let service = calls.service(Mode::Backend);
    let keys: Vec<_> = (0..120).map(|_| create(&service)).collect();
    while step(&service).is_some() {}
    assert_eq!(service.queued_keys().1.len(), 120);
    // The first 100 are retiring and `maintain` has not run: their positions are in the upload queue still.
    for key in &keys[..100] {
        service.release(*key).expect("released");
    }
    let mut taken = 0;
    let mut calls_made = 0;
    let mut out = Vec::new();
    while taken < 20 {
        let before = service.work_done().0;
        let wakes_before = calls.counts()[1];
        taken += service.take_uploads(&mut out, 1);
        calls_made += 1;
        let looked_at = service.work_done().0 - before;
        assert!(looked_at <= 1 + 8, "one pull looked at {looked_at}");
        if looked_at == 1 + 8 && taken < 20 {
            assert!(
                calls.counts()[1] > wakes_before,
                "a pull that ran out of budget asks to be called again"
            );
        }
        assert!(calls_made < 60, "the pulls do not make progress");
    }
    assert_eq!(out.iter().map(|u| u.key).collect::<Vec<_>>(), keys[100..]);
    drop(out);
    // The same for jobs: 100 more queued, the first 90 retiring and not cleaned up.
    let more: Vec<_> = (0..100).map(|_| create(&service)).collect();
    for key in &more[..90] {
        service.release(*key).expect("released");
    }
    let mut found = None;
    let mut tries = 0;
    while found.is_none() {
        let before = service.work_done().0;
        found = service.take_job();
        tries += 1;
        assert!(
            service.work_done().0 - before <= 8,
            "a job step looks at no more than 8 resources"
        );
        assert!(tries <= 20, "take_job does not make progress");
    }
    let job = found.expect("a job");
    assert_eq!(job.key(), more[90]);
    service.complete(job.run());
    teardown(&service);
}
