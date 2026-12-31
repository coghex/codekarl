//! FIFO deferral queuing, capacity-event retry counts, and concurrent retry tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// Concurrent deferrals (r3, F1)
// ---------------------------------------------------------------------------------------------

/// Three file jobs taken (sequences 1, 2, 3) before any deferral exists are all refused, in the order 2, 3, 1: the
/// deferred queue holds 1, 2, 3 in that order with none lost or overwritten, no new file job is taken, a CPU job still
/// runs. Capacity returned once: job 1 alone is retried and, on success, job 2 is tried at once, then job 3; with only
/// enough bytes for one, job 1 runs and jobs 2 and 3 stay deferred until the next return; each job produces its
/// revision exactly once; every reservation is accounted at the end. Negative control: a single head slot loses job 2
/// or 3.
///
/// **One release is two capacity events**: dropping a revision first returns its bytes and then lowers its in-transit
/// count, and each is a capacity change that advances the epoch and wakes the loaders (`Capacity`'s documentation). If
/// the second event came after job 1 had succeeded and job 2 had been refused again, job 2 would be tried a third time,
/// correctly (`a_release_is_two_capacity_events_so_the_front_can_be_tried_a_third_time` forces that schedule). The test
/// therefore holds each retry at its attempt across the release that triggers it: both events land while that retry is
/// in flight (no second retry can start), and the job after it is then tried at once with the epoch already final, so
/// its count is exactly two on every schedule.
#[test]
fn concurrent_deferrals_queue_in_take_order_and_are_retried_one_at_a_time() {
    let mut rig = Rig::new(3, &[3072]);
    let holder = rig.holders[0];
    let files = rig.defer_three();
    let queued: Vec<(TextureKey, u64)> =
        rig.service.deferred().iter().map(|d| (d.0, d.2)).collect();
    assert_eq!(
        queued,
        vec![(files[0], 1), (files[1], 2), (files[2], 3)],
        "take order, none lost or overwritten"
    );
    for key in &files {
        assert_eq!(
            state(&rig.service, *key),
            StatusState::Pending,
            "deferred is pending"
        );
    }
    assert_eq!(
        rig.service.stats().cpu_pixels.reserved,
        48 * MIB,
        "a deferred job holds nothing image-sized"
    );

    // No new file job is taken while the queue is non-empty; a CPU job, admitted later, still runs.
    let extra = rig.load("small.png");
    rig.cpu_job_runs();
    assert_eq!(rig.script.count(Stage::BeforeAttempt, Some(extra)), 0);
    assert_eq!(state(&rig.service, extra), StatusState::Pending);

    // Capacity returned once: one release, two capacity events, both landing while job 1's retry is held at its attempt.
    let retry = rig.script.hold(Stage::BeforeAttempt, Some(files[0]));
    rig.release(holder);
    rig.script.wait_for(Stage::BeforeAttempt, Some(files[0]), 2);
    retry.open();
    wait_for_status(&rig.service, files[0], "job 1 ran", |s| {
        s.state == StatusState::Uploading
    });
    wait_until_described(
        "jobs 2 and 3 stay deferred",
        || {
            rig.service
                .deferred()
                .iter()
                .map(|d| (d.0, d.2))
                .collect::<Vec<_>>()
                == vec![(files[1], 2), (files[2], 3)]
                && rig.script.count(Stage::BeforeAttempt, Some(files[1])) == 2
        },
        || describe_deferrals(&rig, &files),
    );
    assert_eq!(
        rig.script.count(Stage::BeforeAttempt, Some(files[0])),
        2,
        "job 1: the refused attempt and its one retry"
    );
    assert_eq!(
        rig.script.count(Stage::BeforeAttempt, Some(files[1])),
        2,
        "job 2 was tried at once after job 1 succeeded, and refused again"
    );
    assert_eq!(
        rig.script.count(Stage::BeforeAttempt, Some(files[2])),
        1,
        "job 3 has not been tried: only the front is eligible"
    );
    rig.release_the_rest(&files, Some(extra));
    rig.finish();
}

/// Removes the service's transit hook on every path (a hook left in place would stall a later release).
struct TransitHook(ResourceService);

impl Drop for TransitHook {
    fn drop(&mut self) {
        self.0.set_transit_hook(None);
    }
}

/// Sets up the concurrent test's state: three file jobs deferred in the order 2, 3, 1 behind a 48 MiB holder, and a CPU job
/// (its 16 bytes are what leave a file job just short of the 32 MiB it needs).
fn three_deferred_and_a_cpu_job(rig: &mut Rig) -> Vec<TextureKey> {
    let files = rig.defer_three();
    rig.cpu_job_runs();
    files
}

/// The schedule that made the concurrent test's exact count unsatisfiable, forced. The release of the holder is two
/// capacity events (the return of its bytes, then the in-transit decrement); the transit hook holds the gap between them
/// until job 1 has succeeded, job 2 has been tried twice and the deferred queue is [job 2, job 3]. Then the decrement lands:
/// the epoch moves, the front (job 2) is eligible again and is tried a third time, correctly, and is deferred again in
/// front of job 3, which is still untried. (This is the state the old test's wait could never leave.)
#[test]
fn a_release_is_two_capacity_events_so_the_front_can_be_tried_a_third_time() {
    let mut rig = Rig::new(3, &[3072]);
    let holder = rig.holders[0];
    let files = three_deferred_and_a_cpu_job(&mut rig);
    let _hook = TransitHook(rig.service.clone());
    {
        let (service, script, keys) = (rig.service.clone(), rig.script.clone(), files.clone());
        rig.service.set_transit_hook(Some(Arc::new(move || {
            wait_until(
                "job 1 succeeded and job 2 was refused again, before the in-transit decrement",
                || {
                    state(&service, keys[0]) == StatusState::Uploading
                        && script.count(Stage::BeforeAttempt, Some(keys[1])) == 2
                        && service
                            .deferred()
                            .iter()
                            .map(|d| (d.0, d.2))
                            .collect::<Vec<_>>()
                            == vec![(keys[1], 2), (keys[2], 3)]
                },
            );
        })));
    }
    rig.release(holder);
    // Armed for this release only.
    rig.service.set_transit_hook(None);
    wait_until_described(
        "job 2 was tried a third time and deferred again in front of job 3",
        || {
            rig.script.count(Stage::BeforeAttempt, Some(files[1])) == 3
                && rig
                    .service
                    .deferred()
                    .iter()
                    .map(|d| (d.0, d.2))
                    .collect::<Vec<_>>()
                    == vec![(files[1], 2), (files[2], 3)]
                && !rig.service.retry_state().0
        },
        || describe_deferrals(&rig, &files),
    );
    assert_eq!(
        rig.script.count(Stage::BeforeAttempt, Some(files[2])),
        1,
        "job 3 is untried: only the front is eligible"
    );
    assert_eq!(
        state(&rig.service, files[1]),
        StatusState::Pending,
        "job 2 stays deferred"
    );
    rig.release_the_rest(&files, None);
    rig.finish();
}

/// The same hook with the fix's hold on job 1's retry: the hook waits only until job 1's retry is held at its attempt, so
/// the in-transit decrement lands while the retry is in flight (no second retry starts). After the hold is opened, job 1
/// succeeds and job 2 is tried at once with the epoch final: its count is exactly two and the queue is [job 2, job 3], on
/// this schedule as on every other.
#[test]
fn a_retry_held_across_the_release_makes_the_counts_independent_of_its_two_capacity_events() {
    let mut rig = Rig::new(3, &[3072]);
    let holder = rig.holders[0];
    let files = three_deferred_and_a_cpu_job(&mut rig);
    let _hook = TransitHook(rig.service.clone());
    {
        let (script, key) = (rig.script.clone(), files[0]);
        rig.service.set_transit_hook(Some(Arc::new(move || {
            script.wait_for(Stage::BeforeAttempt, Some(key), 2);
        })));
    }
    let retry = rig.script.hold(Stage::BeforeAttempt, Some(files[0]));
    rig.release(holder);
    rig.service.set_transit_hook(None);
    assert!(
        rig.service.retry_state().0,
        "the decrement landed while job 1's retry was in flight, and started no second one"
    );
    assert_eq!(
        rig.script.count(Stage::BeforeAttempt, Some(files[1])),
        1,
        "job 2 has not been tried again"
    );
    retry.open();
    wait_for_status(&rig.service, files[0], "job 1 ran", |s| {
        s.state == StatusState::Uploading
    });
    wait_until_described(
        "job 2 was tried at once and stays deferred",
        || {
            rig.service
                .deferred()
                .iter()
                .map(|d| (d.0, d.2))
                .collect::<Vec<_>>()
                == vec![(files[1], 2), (files[2], 3)]
                && rig.script.count(Stage::BeforeAttempt, Some(files[1])) == 2
        },
        || describe_deferrals(&rig, &files),
    );
    // A loader has evaluated the queues since (a CPU job ran): nothing made it a third time.
    rig.cpu_job_runs();
    assert_eq!(rig.script.count(Stage::BeforeAttempt, Some(files[1])), 2);
    assert_eq!(rig.script.count(Stage::BeforeAttempt, Some(files[2])), 1);
    assert_eq!(
        rig.service
            .deferred()
            .iter()
            .map(|d| (d.0, d.2))
            .collect::<Vec<_>>(),
        vec![(files[1], 2), (files[2], 3)]
    );
    rig.release_the_rest(&files, None);
    rig.finish();
}

/// During job 1's retry (held inside it): a capacity return does not start a second retry; a newer request for job 2's
/// resource replaces job 2 in place and waits in the ordinary queue; job 3's entry starting to retire drops job 3 at
/// `maintain`; and when the retry is let go, file admission reopens and the waiting request runs.
#[test]
fn during_a_retry_other_returns_do_not_start_another_and_requests_and_retirements_are_handled() {
    let mut rig = Rig::new(3, &[3072, 1024]);
    let (big, small) = (rig.holders[0], rig.holders[1]);
    let files = rig.defer_three();
    let jobs_before = rig.service.stats().jobs.reserved;
    let retry = rig.script.hold(Stage::BeforeAttempt, Some(files[0]));
    rig.release(big);
    rig.script.wait_for(Stage::BeforeAttempt, Some(files[0]), 2);
    assert!(rig.service.retry_state().0, "a retry is in flight");

    // (i) Another return: the epoch changes, no second retry starts.
    let epoch = rig.service.capacity_epoch();
    rig.release(small);
    assert!(rig.service.capacity_epoch() > epoch);
    rig.cpu_job_runs();
    assert_eq!(
        rig.script.count(Stage::BeforeAttempt, Some(files[1])),
        1,
        "job 2 was not retried during job 1's retry"
    );

    // (ii) A newer request for job 2's resource replaces it in place: its job slot passes on.
    assert_eq!(rig.service.reload(files[1]), Ok(2));
    assert_eq!(
        rig.deferred_keys(),
        vec![files[2]],
        "job 2 left the deferred queue"
    );
    assert_eq!(state(&rig.service, files[1]), StatusState::Pending);
    assert_eq!(
        rig.service.stats().jobs.reserved,
        jobs_before,
        "the reload took over job 2's slot: no new one"
    );

    // (iii) Job 3's resource starts to retire: `maintain` (a loader runs it) drops its deferred job.
    rig.service.release(files[2]).expect("released");
    wait_until("job 3 dropped from the deferred queue", || {
        rig.service.deferred().is_empty()
    });
    assert!(
        rig.service.retry_state().0,
        "the retry is still in flight: admission stays closed"
    );
    assert_eq!(
        rig.script.count(Stage::BeforeAttempt, Some(files[1])),
        1,
        "and the waiting request has not been taken"
    );

    // The retry is let go: it reserves, runs, and file admission reopens for the waiting request.
    retry.open();
    wait_for_status(&rig.service, files[0], "job 1 ran", |s| {
        s.state == StatusState::Uploading
    });
    // File admission reopened: the waiting request is taken; only a few bytes short, it waits for job 1's revision to
    // return, in its turn.
    wait_until("the replacing request was tried", || {
        rig.script.count(Stage::BeforeAttempt, Some(files[1])) == 2
    });
    assert!(!rig.service.retry_state().0);
    rig.backend().take_all(&rig.service);
    rig.release(files[0]);
    wait_for_status(&rig.service, files[1], "the replacing request ran", |s| {
        s.state == StatusState::Uploading && s.requested == 2
    });
    rig.finish();
}

/// A CPU job's status becomes Uploading before its job slot is returned. The helper waits for Completed, after the
/// ticket drops, so callers that inspect job counts cannot observe the publication window.
#[test]
fn cpu_job_runs_waits_for_the_published_job_to_complete() {
    let mut rig = Rig::new(1, &[]);
    let jobs_before = rig.service.stats().jobs.reserved;
    let key = rig.cpu_job();
    let published = rig.script.hold(Stage::Published, Some(key));
    rig.start();

    rig.script.wait_for(Stage::Published, Some(key), 1);
    assert_eq!(state(&rig.service, key), StatusState::Uploading);
    assert_eq!(rig.service.stats().jobs.reserved, jobs_before + 1);
    assert_eq!(rig.script.count(Stage::Completed, Some(key)), 0);

    let service = rig.service.clone();
    let script = rig.script.clone();
    let (returned_tx, returned_rx) = mpsc::channel();
    let waiter = thread::spawn(move || {
        wait_for_cpu_job_runs(&service, &script, key);
        returned_tx.send(()).expect("the CPU job helper returned");
    });

    assert!(
        returned_rx.try_recv().is_err(),
        "the CPU job helper must wait while Published is held"
    );
    assert_eq!(rig.script.count(Stage::Completed, Some(key)), 0);

    published.open();
    rig.script.wait_for(Stage::Completed, Some(key), 1);
    assert_eq!(rig.service.stats().jobs.reserved, jobs_before);
    returned_rx
        .recv_timeout(BOUND)
        .expect("the CPU job helper returns after Completed");
    waiter
        .join()
        .expect("the CPU job helper thread did not panic");
    rig.finish();
}

/// A retry whose resource starts to retire while it runs has its result discarded at `complete`, the retry mark clears,
/// and the next front is eligible at once (without any return of bytes).
#[test]
fn a_retry_discarded_because_its_resource_retires_hands_the_next_front_its_turn() {
    let mut rig = Rig::new(3, &[3072]);
    let holder = rig.holders[0];
    let files = rig.defer_three();
    let retry = rig.script.hold(Stage::BeforeAttempt, Some(files[0]));
    // The holder's bytes return: job 1's retry starts and is held before its attempt.
    rig.release(holder);
    rig.script.wait_for(Stage::BeforeAttempt, Some(files[0]), 2);
    // Job 1's resource starts to retire (a loader's `maintain` marks it discard-only) while its retry executes.
    rig.service.release(files[0]).expect("released");
    wait_until("job 1's retiring entry was seen", || {
        rig.service.stats().registry.retiring == 1 && !rig.service.retirement_pending()
    });
    let attempts_of_2 = rig.script.count(Stage::BeforeAttempt, Some(files[1]));
    retry.open();
    // Job 1's retry reserves, decodes and is discarded; the mark clears and job 2 is eligible at once.
    rig.script
        .wait_for(Stage::BeforeAttempt, Some(files[1]), attempts_of_2 + 1);
    wait_for_status(&rig.service, files[1], "job 2 ran", |s| {
        s.state == StatusState::Uploading
    });
    rig.finish();
}
