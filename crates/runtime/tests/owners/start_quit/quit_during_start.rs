//! Quit-flag detection during service start, owner spawn, readiness, and start polling.

use super::*;

// ---------------------------------------------------------------------------------------------
// A quit during start-up
// ---------------------------------------------------------------------------------------------

#[test]
fn a_flag_set_before_the_first_service_starts_nothing() {
    let (_serial, output) = scenario();
    for with_owners in [false, true] {
        let fakes = Fakes::new();
        let _cleanup = Cleanup(Arc::clone(&fakes));
        let quit = flag();
        quit.store(true, Ordering::SeqCst);
        let mut runtime = Runtime::new(vec![fakes.service("svc")]).with_quit(Arc::clone(&quit));
        if with_owners {
            runtime = runtime.with_owners(vec![fakes.spawn("a", Script::default())]);
        }
        let (report, records, calls) = drive_marked(output, &fakes, runtime);
        assert_eq!(report, clean_quit(&[]), "owners: {with_owners}");
        assert_eq!(
            records,
            [QUIT_RECORD, "INFO  runtime: shutdown complete"],
            "owners: {with_owners}"
        );
        assert!(calls.is_empty(), "nothing started or spawned: {calls:?}");
    }
}

#[test]
fn no_owners_and_the_flag_set_before_the_run_takes_the_quit_path() {
    let (_serial, output) = scenario();
    let fakes = Fakes::new();
    let quit = flag();
    quit.store(true, Ordering::SeqCst);
    let (report, records, calls) = drive_marked(
        output,
        &fakes,
        Runtime::new(Vec::new()).with_quit(Arc::clone(&quit)),
    );
    assert_eq!(report, clean_quit(&[]));
    assert_eq!(records, [QUIT_RECORD, "INFO  runtime: shutdown complete"]);
    assert!(calls.is_empty());
}

#[test]
fn the_last_service_setting_the_flag_with_no_owners_is_caught_by_the_final_check() {
    let (_serial, output) = scenario();
    let fakes = Fakes::new();
    let quit = flag();
    let (report, records, calls) = drive_marked(
        output,
        &fakes,
        Runtime::new(vec![
            fakes.service("first"),
            fakes.service_setting_quit("last", &quit),
        ])
        .with_quit(Arc::clone(&quit)),
    );
    assert_eq!(report, clean_quit(&[]));
    assert_eq!(
        records,
        [
            "INFO  runtime: started first",
            "INFO  runtime: started last",
            QUIT_RECORD,
            "INFO  runtime: stopped last",
            "INFO  runtime: stopped first",
            "INFO  runtime: shutdown complete",
        ]
    );
    assert_eq!(
        calls,
        ["start first", "start last", "stop last", "stop first"]
    );
}

#[test]
fn a_flag_set_before_a_spawn_spawns_no_more_and_cancels_the_ones_spawned() {
    let (_serial, output) = scenario();
    // Before the first spawn: a service sets it.
    let fakes = Fakes::new();
    let _cleanup = Cleanup(Arc::clone(&fakes));
    let quit = flag();
    let (report, records, calls) = drive_marked(
        output,
        &fakes,
        Runtime::new(vec![fakes.service_setting_quit("svc", &quit)])
            .with_owners(vec![
                fakes.spawn("a", Script::default()),
                fakes.spawn("b", Script::default()),
            ])
            .with_quit(Arc::clone(&quit)),
    );
    assert_eq!(report, clean_quit(&[]));
    assert_eq!(
        records,
        [
            "INFO  runtime: started svc",
            QUIT_RECORD,
            "INFO  runtime: stopped svc",
            "INFO  runtime: shutdown complete",
        ]
    );
    assert_eq!(calls, ["start svc", "stop svc"], "no owner was spawned");

    // Before the second spawn: the first owner's creation sets it.
    let fakes = Fakes::new();
    let _cleanup = Cleanup(Arc::clone(&fakes));
    let quit = flag();
    let (report, records, calls) = drive_marked(
        output,
        &fakes,
        Runtime::new(Vec::new())
            .with_owners(vec![
                fakes.spawn_setting_quit(
                    "a",
                    Script {
                        ends_on_cancel: true,
                        ..Script::default()
                    },
                    &quit,
                ),
                fakes.spawn("b", Script::default()),
            ])
            .with_quit(Arc::clone(&quit)),
    );
    assert_eq!(report, clean_quit(&[]));
    assert_eq!(records, [QUIT_RECORD, "INFO  runtime: shutdown complete"]);
    assert_eq!(
        calls,
        ["spawn a", "cancel a", "observed_finished a"],
        "b was never spawned, a was cancelled and observed, and no stop request was sent"
    );
}

#[test]
fn a_flag_set_before_a_request_start_sends_no_start_and_cancels_every_owner() {
    let (_serial, output) = scenario();
    // Set by the last readiness: the check before the first request_start sees it.
    let fakes = Fakes::new();
    let _cleanup = Cleanup(Arc::clone(&fakes));
    let quit = flag();
    let cancels = Script {
        ends_on_cancel: true,
        ..Script::default()
    };
    let (report, records, calls) = drive_marked(
        output,
        &fakes,
        Runtime::new(vec![fakes.service("svc")])
            .with_owners(vec![
                fakes.spawn(
                    "a",
                    Script {
                        sets_quit: Some((Arc::clone(&quit), QuitAt::ReadyResult)),
                        ..cancels.clone()
                    },
                ),
                fakes.spawn("b", cancels.clone()),
            ])
            .with_quit(Arc::clone(&quit)),
    );
    assert_eq!(report, clean_quit(&[]));
    assert_eq!(
        records,
        [
            "INFO  runtime: started svc",
            QUIT_RECORD,
            "INFO  runtime: stopped svc",
            "INFO  runtime: shutdown complete",
        ]
    );
    assert!(
        !calls.iter().any(|call| call.starts_with("request_")),
        "no request at all: {calls:?}"
    );
    assert!(
        has(&calls, "cancel a") && has(&calls, "cancel b"),
        "{calls:?}"
    );
    assert!(!has(&calls, "run"));

    // Set in the first request_start: the check before the second one sees it.
    let fakes = Fakes::new();
    let _cleanup = Cleanup(Arc::clone(&fakes));
    let quit = flag();
    let (report, _records, calls) = drive_marked(
        output,
        &fakes,
        Runtime::new(Vec::new())
            .with_owners(vec![
                fakes.spawn(
                    "a",
                    Script {
                        sets_quit: Some((Arc::clone(&quit), QuitAt::RequestStart)),
                        ..cancels.clone()
                    },
                ),
                fakes.spawn("b", cancels),
            ])
            .with_quit(Arc::clone(&quit)),
    );
    assert_eq!(report, clean_quit(&[]));
    assert!(has(&calls, "request_start a"), "{calls:?}");
    assert!(!has(&calls, "request_start b"), "{calls:?}");
    assert!(!calls.iter().any(|call| call.starts_with("request_stop")));
    assert!(
        has(&calls, "cancel a") && has(&calls, "cancel b"),
        "{calls:?}"
    );
    assert!(!has(&calls, "run"));
}

/// An owner stuck in the stage, which sets the flag in its n-th `Pending` poll and ends when cancelled.
fn stuck_then_quit(stage: &str, quit: &Arc<AtomicBool>) -> Script {
    let (at, ready, start) = match stage {
        "ready" => (QuitAt::ReadyPending(3), Step::Stuck, Step::Done),
        _ => (QuitAt::StartedPending(3), Step::Done, Step::Stuck),
    };
    Script {
        ready,
        start,
        ends_on_cancel: true,
        sets_quit: Some((Arc::clone(quit), at)),
        ..Script::default()
    }
}

#[test]
fn a_quit_while_an_owner_is_stuck_in_readiness_or_start_is_noticed_within_one_slice() {
    let (_serial, output) = scenario();
    for stage in ["ready", "start"] {
        let fakes = Fakes::new();
        let _cleanup = Cleanup(Arc::clone(&fakes));
        let quit = flag();
        let slice = Duration::from_millis(20);
        let begun = Instant::now();
        let (report, records, calls) = drive_marked(
            output,
            &fakes,
            Runtime::new(vec![fakes.service("svc")])
                .with_owners(vec![fakes.spawn("a", stuck_then_quit(stage, &quit))])
                // A long start deadline: only the quit can end the phase early.
                .with_owner_deadlines(
                    Duration::from_secs(20),
                    Duration::from_secs(5),
                    Duration::from_secs(1),
                )
                .with_poll_slice(slice)
                .with_quit(Arc::clone(&quit)),
        );
        assert!(
            begun.elapsed() < Duration::from_secs(5),
            "{stage}: {:?}",
            begun.elapsed()
        );
        assert_eq!(report, clean_quit(&[]), "{stage}");
        assert_eq!(
            records,
            [
                "INFO  runtime: started svc",
                QUIT_RECORD,
                "INFO  runtime: stopped svc",
                "INFO  runtime: shutdown complete",
            ],
            "{stage}"
        );
        assert!(!has(&calls, "run"), "{stage}");
        assert!(
            has(&calls, "cancel a") && has(&calls, "observed_finished a"),
            "{stage}: {calls:?}"
        );
        assert!(
            !calls.iter().any(|call| call.starts_with("request_stop")),
            "{stage}"
        );
        let gap = fakes.when("cancel a") - fakes.when("set quit a");
        assert!(
            gap < slice + Duration::from_millis(250),
            "{stage}: the quit was noticed {gap:?} after it was set"
        );
        assert!(
            fakes.waits().is_empty(),
            "{stage}: no abandoning wait: {:?}",
            fakes.waits()
        );
    }
}
