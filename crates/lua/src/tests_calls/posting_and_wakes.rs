//! Posted callback execution, ordering, cancellation, and report-wake tests.

use super::*;

#[test]
fn post_checks_state_then_disconnection_then_the_limit_and_a_refusal_sends_nothing() {
    let name = "post_order";
    let probe = Probe::new();
    let wakes = Wakes::new();
    let (mut owner, _dir) = probe.spawn(
        name,
        "ext.on_blocker(function() ext.count() ext.entered() ext.block() return 'done' end)\n\
         ext.on_echo(function(...) ext.count() return ... end)\n\
         ext.on_boom(function() ext.count() ext.boom() end)\n",
        1,
        Some(wakes.wake()),
    );
    // take_result is legal in every state and never waits.
    assert!(owner.take_result().is_none());
    state_refused(owner.post("echo", Vec::new()), VmState::Initialising);
    owner.wait_ready(BOUND).expect("ready");
    state_refused(owner.post("echo", Vec::new()), VmState::Ready);
    owner.request_start().expect("sent");
    state_refused(owner.post("echo", Vec::new()), VmState::Starting);
    owner.await_started(BOUND).expect("started");
    assert_eq!(hooks::sent_so_far(name).call, 0, "no refusal sent a call");

    // Started, within the limit: sent.
    let first = owner.post("blocker", Vec::new()).expect("posted");
    assert_eq!(first.get(), 1);
    assert_eq!(hooks::sent_so_far(name).call, 1);
    probe
        .entered
        .recv_timeout(BOUND)
        .expect("the callback runs");
    // At the limit with the call running: Full, and nothing is sent (proved by the send count and by
    // the callback's run count, which a stray send would raise once the callback is released).
    for _ in 0..3 {
        assert_eq!(
            owner.post("echo", Vec::new()),
            Err(VmError::Full {
                owner: name.to_owned()
            })
        );
    }
    assert_eq!(hooks::sent_so_far(name).call, 1);
    assert_eq!(owner.in_flight(), 1);
    probe.release.send(()).expect("release the callback");
    wakes.wait_for(3); // ready, started, the call's result
    // The result is waiting in the handle: it still counts as in flight.
    assert_eq!(
        owner.post("echo", Vec::new()),
        Err(VmError::Full {
            owner: name.to_owned()
        })
    );
    assert_eq!(hooks::sent_so_far(name).call, 1);
    assert_eq!(probe.calls(), 1, "only the first call ever ran");
    let result = owner.take_result().expect("the result");
    assert_eq!((result.id, result.callback.as_str()), (first, "blocker"));
    assert_eq!(returned(&result), [text("done")]);
    assert!(owner.take_result().is_none());
    // Taking the result freed the place.
    let second = owner
        .post("echo", vec![ConfigValue::Integer(7)])
        .expect("posted again");
    assert!(second > first);
    assert_eq!(returned(&next_result(&mut owner)), [int(7)]);
    assert_eq!(probe.calls(), 2);

    // The thread ends (a panic in the callback) while the handle is still Started and at its limit:
    // Disconnected comes before Full, and nothing is sent.
    owner.post("boom", Vec::new()).expect("posted");
    wait_thread_ended(&owner);
    assert_eq!(owner.state(), VmState::Started);
    let sent = hooks::sent_so_far(name);
    assert_eq!(sent.call, 3);
    assert_eq!(
        owner.post("echo", Vec::new()),
        Err(VmError::Disconnected {
            owner: name.to_owned()
        })
    );
    assert_eq!(
        hooks::sent_so_far(name),
        sent,
        "the refusal sent nothing, not even to the dead thread"
    );
    assert_eq!(
        probe.calls(),
        3,
        "the callback ran once more for boom, and no more"
    );
    assert!(
        owner.take_result().is_none(),
        "the panicked call has no result"
    );
    // The terminal report is seen through the legal lifecycle waits.
    owner.request_stop().expect("sent");
    let error = owner
        .await_stopped(BOUND)
        .expect_err("the panic is the terminal report");
    assert!(
        matches!(&error, VmError::Panicked { message, .. } if message.contains("boom msg")),
        "{error:?}"
    );
    assert_eq!(owner.state(), VmState::Ending);
    assert!(owner.wait_finished(BOUND));
    assert_eq!(owner.in_flight(), 0, "nothing is in flight once Finished");
    state_refused(owner.post("echo", Vec::new()), VmState::Finished);
    assert_eq!(hooks::sent_so_far(name).call, 3);
}

#[test]
fn a_stale_started_handle_below_its_limit_is_disconnected_too_and_ending_is_a_state_error() {
    let name = "post_stale";
    let probe = Probe::new();
    let (mut owner, _dir) = probe.started(name, "ext.on_boom(function() ext.boom() end)", 4);
    owner.post("boom", Vec::new()).expect("posted");
    wait_thread_ended(&owner);
    assert!(matches!(
        owner.post("boom", Vec::new()),
        Err(VmError::Disconnected { .. })
    ));
    assert_eq!(hooks::sent_so_far(name).call, 1);

    let (mut owner, _dir) = probe.started("post_ending", "ext.on_echo(function() end)", 4);
    owner.cancel();
    state_refused(owner.post("echo", Vec::new()), VmState::Ending);
    assert!(owner.wait_finished(BOUND));
    assert_eq!(hooks::sent_so_far("post_ending").call, 0);
}

#[test]
fn results_come_back_in_posting_order_with_ids_values_and_nil_positions() {
    let probe = Probe::new();
    let (mut owner, _dir) = probe.started(
        "post_results",
        "ext.on_add(function(a, b) return a + b end)\n\
         ext.on_echo(function(...) return ... end)\n\
         ext.on_shape(function(which)\n\
           if which == 1 then return\n\
           elseif which == 2 then return nil\n\
           elseif which == 3 then return nil, false, nil\n\
           else return {1, {a = 'x'}}, 2.5, 'tail' end\n\
         end)\n",
        16,
    );
    let calls = [
        (
            "add",
            vec![ConfigValue::Integer(2), ConfigValue::Integer(3)],
        ),
        (
            "echo",
            vec![
                ConfigValue::String("a\u{0}b".to_owned()),
                ConfigValue::Bool(true),
            ],
        ),
        ("nothing", vec![ConfigValue::Integer(1)]),
        ("shape", vec![ConfigValue::Integer(1)]),
        ("shape", vec![ConfigValue::Integer(2)]),
        ("shape", vec![ConfigValue::Integer(3)]),
        ("shape", vec![ConfigValue::Integer(4)]),
        (
            "echo",
            vec![ConfigValue::Table(
                [(
                    "k".to_owned(),
                    ConfigValue::Array(vec![ConfigValue::Float(0.5)]),
                )]
                .into(),
            )],
        ),
    ];
    let mut ids = Vec::new();
    for (callback, args) in &calls {
        ids.push(owner.post(callback, args.clone()).expect("posted"));
    }
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]), "ordered ids");
    let results: Vec<CallResult> = calls.iter().map(|_| next_result(&mut owner)).collect();
    for ((result, id), (callback, _)) in results.iter().zip(&ids).zip(&calls) {
        assert_eq!((result.id, result.callback.as_str()), (*id, *callback));
    }
    assert_eq!(returned(&results[0]), [int(5)]);
    assert_eq!(
        returned(&results[1]),
        [text("a\u{0}b"), Some(ConfigValue::Bool(true))]
    );
    assert_eq!(results[2].outcome, CallOutcome::NotRegistered);
    assert_eq!(returned(&results[3]), []);
    assert_eq!(returned(&results[4]), [None]);
    assert_eq!(
        returned(&results[5]),
        [None, Some(ConfigValue::Bool(false)), None]
    );
    assert_eq!(
        returned(&results[6]),
        [
            Some(ConfigValue::Array(vec![
                ConfigValue::Integer(1),
                ConfigValue::Table([("a".to_owned(), ConfigValue::String("x".to_owned()))].into())
            ])),
            Some(ConfigValue::Float(2.5)),
            text("tail")
        ]
    );
    assert_eq!(
        returned(&results[7]),
        [Some(ConfigValue::Table(
            [(
                "k".to_owned(),
                ConfigValue::Array(vec![ConfigValue::Float(0.5)])
            )]
            .into()
        ))]
    );
    assert_eq!(owner.in_flight(), 0);
    owner.stop(BOUND).expect("stopped");
}

#[test]
fn a_return_value_that_cannot_be_converted_fails_the_call_and_the_vm_keeps_serving() {
    let probe = Probe::new();
    let (mut owner, _dir) = probe.started(
        "post_invalid",
        "ext.on_invalid(function(which)\n\
           if which == 1 then return 'fine', string.char(255)\n\
           elseif which == 2 then return {[string.char(255)] = 1}\n\
           elseif which == 3 then return print\n\
           elseif which == 4 then return 1, {1, 2, [4] = 4}\n\
           else return {nested = {'ok', string.char(0xC3)}} end\n\
         end)\n\
         ext.on_touch(function() return 'still serving' end)\n",
        8,
    );
    let expected = [
        (1, "return value #2: not valid UTF-8"),
        (
            2,
            "return value #1: a table key is not valid UTF-8 (at .<key>)",
        ),
        (3, "return value #1: a function cannot be converted"),
        (4, "return value #2: a table with mixed or other keys"),
        (5, "return value #1: not valid UTF-8 (at .nested[2])"),
    ];
    for (which, wanted) in expected {
        owner
            .post("invalid", vec![ConfigValue::Integer(which)])
            .expect("posted");
        let result = next_result(&mut owner);
        match result.outcome {
            CallOutcome::Failed { message, traceback } => {
                assert_eq!(message, wanted);
                assert!(
                    traceback.contains("no Lua frame was running"),
                    "{traceback}"
                );
            }
            other => panic!("case {which}: expected a failed call, got {other:?}"),
        }
        owner.post("touch", Vec::new()).expect("posted");
        assert_eq!(returned(&next_result(&mut owner)), [text("still serving")]);
        assert_eq!(owner.state(), VmState::Started);
    }
    owner.stop(BOUND).expect("stopped");
}

#[test]
fn a_failing_callback_is_caught_and_not_rolled_back_and_the_vm_keeps_serving() {
    let probe = Probe::new();
    let (mut owner, _dir) = probe.started(
        "post_failing",
        "ext.on_fail(function() touched = 'set before raising' ext.count() error('callback broke') end)\n\
         ext.on_touched(function() return touched end)\n\
         ext.on_echo(function(...) return ... end)\n\
         function shutdown() log.info('shutdown still runs') end\n",
        4,
    );
    owner.post("fail", Vec::new()).expect("posted");
    let failed = next_result(&mut owner);
    match &failed.outcome {
        CallOutcome::Failed { message, traceback } => {
            assert!(message.contains("callback broke"), "{message}");
            assert!(traceback.contains("stack traceback"), "{traceback}");
        }
        other => panic!("expected a failed call, got {other:?}"),
    }
    assert_eq!(
        owner.state(),
        VmState::Started,
        "posting does not change the state"
    );
    owner.post("touched", Vec::new()).expect("posted");
    assert_eq!(
        returned(&next_result(&mut owner)),
        [text("set before raising")],
        "what the callback did before failing is not undone"
    );
    owner
        .post("echo", vec![ConfigValue::Integer(1)])
        .expect("posted");
    assert_eq!(returned(&next_result(&mut owner)), [int(1)]);
    owner.stop(BOUND).expect("shutdown() still runs");
    assert_eq!(records("post_failing"), ["INFO shutdown still runs"]);
}

#[test]
fn a_call_posted_before_request_stop_runs_before_shutdown_and_its_result_survives_the_wait() {
    let probe = Probe::new();
    let (mut owner, _dir) = probe.started(
        "post_before_stop",
        "ext.on_note(function(n) log.info('call ' .. n) return n end)\n\
         function shutdown() log.info('shutdown') end\n",
        4,
    );
    for n in 1..=3 {
        owner
            .post("note", vec![ConfigValue::Integer(n)])
            .expect("posted");
    }
    owner.request_stop().expect("sent");
    owner.await_stopped(BOUND).expect("stopped");
    assert_eq!(owner.state(), VmState::Finished);
    assert_eq!(
        records("post_before_stop"),
        ["INFO call 1", "INFO call 2", "INFO call 3", "INFO shutdown"]
    );
    // The results arrived while the handle waited for the stop: kept, not mistaken for it.
    for n in 1..=3 {
        let result = owner.take_result().expect("a kept result");
        assert_eq!(returned(&result), [int(n)]);
    }
    assert!(owner.take_result().is_none());
    assert_eq!(owner.in_flight(), 0);
}

#[test]
fn cancel_interrupts_a_looping_callback_and_a_queued_call_and_neither_yields_a_result() {
    let probe = Probe::new();
    let (mut owner, _dir) = probe.started(
        "post_cancel",
        "ext.on_forever(function() ext.entered() while true do end end)\n\
         ext.on_echo(function() ext.count() end)\n",
        4,
    );
    owner.post("forever", Vec::new()).expect("posted");
    owner.post("echo", Vec::new()).expect("posted");
    probe
        .entered
        .recv_timeout(BOUND)
        .expect("the loop is running");
    owner.cancel();
    assert!(
        owner.wait_finished(BOUND),
        "the hook ends the loop and the thread ends"
    );
    assert!(owner.take_result().is_none());
    assert_eq!(owner.in_flight(), 0, "once Finished nothing is in flight");
    assert_eq!(probe.calls(), 0, "the queued call never ran");
    state_refused(owner.post("echo", Vec::new()), VmState::Finished);
}

#[test]
fn a_panic_in_a_posted_callback_is_owner_fatal_also_under_pcall_and_xpcall() {
    let cases = [
        (
            "post_panic_direct",
            "ext.on_boom(function() ext.boom() ext.mark('after') end)",
        ),
        (
            "post_panic_pcall",
            "ext.on_boom(function() pcall(ext.boom) ext.mark('after') end)",
        ),
        (
            "post_panic_xpcall",
            "ext.on_boom(function() xpcall(ext.boom, function(e) ext.mark('handler') return e end) ext.mark('after') end)",
        ),
        (
            "post_panic_resume",
            "ext.on_boom(function() coroutine.resume(coroutine.create(ext.boom)) ext.mark('after') end)",
        ),
    ];
    for (name, script) in cases {
        let probe = Probe::new();
        let (mut owner, _dir) = probe.started(name, script, 2);
        owner.post("boom", Vec::new()).expect("posted");
        owner.request_stop().expect("sent");
        let error = owner.await_stopped(BOUND).expect_err(name);
        assert!(
            matches!(&error, VmError::Panicked { owner: named, message }
                if named == name && message.contains("boom msg")),
            "{name}: {error:?}"
        );
        assert!(owner.wait_finished(BOUND), "{name}");
        assert!(
            owner.take_result().is_none(),
            "{name}: no result for the panicked call"
        );
        assert_eq!(owner.in_flight(), 0, "{name}");
        assert!(probe.marks().is_empty(), "{name}: {:?}", probe.marks());
    }
}

// ---------------------------------------------------------------------------------------------
// 4. The report wake
// ---------------------------------------------------------------------------------------------

#[test]
fn the_report_wake_runs_on_the_owner_thread_after_each_report_and_once_at_the_end() {
    let name = "wake_all";
    let owner_thread: Arc<Mutex<Option<ThreadId>>> = Arc::new(Mutex::new(None));
    let recorded = Arc::clone(&owner_thread);
    hooks::register(
        name,
        Hooks {
            at: Box::new(move |point, _| {
                if point == Point::StateCreated {
                    *lock(&recorded) = Some(thread::current().id());
                }
            }),
            install: None,
        },
    );
    let probe = Probe::new();
    let wakes = Wakes::new();
    let (mut owner, _dir) = probe.spawn(
        name,
        "ext.on_echo(function(...) return ... end)\n\
         function startup() end\nfunction shutdown() end\n",
        2,
        Some(wakes.wake()),
    );
    owner.wait_ready(BOUND).expect("ready");
    wakes.wait_for(1); // ready
    owner.start(BOUND).expect("started");
    wakes.wait_for(2); // the start result
    owner
        .post("echo", vec![ConfigValue::Integer(1)])
        .expect("posted");
    wakes.wait_for(3); // the call result
    assert_eq!(returned(&next_result(&mut owner)), [int(1)]);
    owner.request_stop().expect("sent");
    wakes.wait_for(4); // the stop result
    owner.await_stopped(BOUND).expect("stopped");
    // `await_stopped` returned after the thread was observed finished, so the final wake has run.
    assert_eq!(wakes.count(), 5, "ready, start, call, stop, and the end");
    let owner_thread = lock(&owner_thread).expect("the owner thread's id");
    let threads = lock(&wakes.threads).clone();
    assert!(
        threads.iter().all(|id| *id == owner_thread),
        "every wake ran on the owner thread"
    );
    assert_ne!(owner_thread, thread::current().id());
}

#[test]
fn a_failure_wakes_and_so_does_the_end_and_a_cancelled_idle_owner_wakes_only_at_the_end() {
    let probe = Probe::new();
    let wakes = Wakes::new();
    let (mut owner, _dir) = probe.spawn("wake_failure", "error('broke')", 0, Some(wakes.wake()));
    owner.wait_ready(BOUND).expect_err("the main chunk failed");
    assert!(owner.wait_finished(BOUND));
    assert_eq!(wakes.count(), 2, "the failure report and the end");

    let wakes = Wakes::new();
    let (mut owner, _dir) = probe.spawn("wake_cancel", "", 0, Some(wakes.wake()));
    owner.wait_ready(BOUND).expect("ready");
    wakes.wait_for(1);
    owner.cancel();
    assert!(owner.wait_finished(BOUND));
    assert_eq!(wakes.count(), 2, "ready, and the end (no result was sent)");
}

#[test]
fn a_panicking_wake_changes_no_outcome() {
    let probe = Probe::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let wake: Wake = Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
        panic!("the wake panics");
    });
    let (mut owner, _dir) = probe.spawn(
        "wake_panics",
        "ext.on_echo(function(...) return ... end)\nfunction shutdown() log.info('down') end",
        2,
        Some(Arc::clone(&wake)),
    );
    owner.wait_ready(BOUND).expect("ready");
    owner.start(BOUND).expect("started");
    owner
        .post("echo", vec![ConfigValue::Integer(9)])
        .expect("posted");
    assert_eq!(returned(&next_result(&mut owner)), [int(9)]);
    owner.stop(BOUND).expect("stopped");
    assert_eq!(records("wake_panics"), ["INFO down"]);
    assert_eq!(calls.load(Ordering::SeqCst), 5, "every wake was attempted");

    let (mut owner, _dir) =
        probe.spawn("wake_panics_fail", "error('still reported')", 0, Some(wake));
    let error = owner
        .wait_ready(BOUND)
        .expect_err("the failure is still reported");
    assert!(
        script_error(&error, "wake_panics_fail")
            .0
            .contains("still reported")
    );
    assert!(owner.wait_finished(BOUND));
}
