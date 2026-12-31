//! VM lifecycle, error/panic reporting, start deadlines, cancellation, state errors, and parallel init tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// 1. Lifecycle
// ---------------------------------------------------------------------------------------------

#[test]
fn a_full_lifecycle_calls_startup_and_shutdown_and_ends_the_thread() {
    let (mut owner, _dir) = spawn(
        "life_full",
        "log.info('main')\n\
         function startup() log.info('startup') end\n\
         function shutdown() log.info('shutdown') end\n",
    );
    assert_eq!(owner.state(), VmState::Initialising);
    owner.wait_ready(BOUND).expect("ready");
    assert_eq!(owner.state(), VmState::Ready);
    owner.start(BOUND).expect("started");
    assert_eq!(owner.state(), VmState::Started);
    owner.stop(BOUND).expect("stopped");
    assert_eq!(owner.state(), VmState::Finished);
    assert!(owner.is_finished());
    assert_eq!(
        records("life_full"),
        ["INFO main", "INFO startup", "INFO shutdown"]
    );
}

#[test]
fn a_script_without_startup_and_shutdown_still_runs_the_lifecycle() {
    let (mut owner, _dir) = spawn("life_bare", "log.info('main')\n");
    owner.wait_ready(BOUND).expect("ready");
    owner.start(BOUND).expect("started");
    owner.stop(BOUND).expect("stopped");
    assert!(owner.is_finished());
    assert_eq!(records("life_bare"), ["INFO main"]);
}

#[test]
fn the_state_is_lua_5_4_with_the_safe_standard_libraries() {
    let (mut owner, _dir) = spawn(
        "life_libs",
        "log.info(_VERSION)\n\
         log.info(type(io) .. ' ' .. type(string) .. ' ' .. type(os) .. ' ' .. type(debug))\n",
    );
    owner.wait_ready(BOUND).expect("ready");
    owner.stop(BOUND).expect("stopped");
    assert_eq!(
        records("life_libs"),
        ["INFO Lua 5.4", "INFO table table table nil"]
    );
}

// ---------------------------------------------------------------------------------------------
// 2. Script errors
// ---------------------------------------------------------------------------------------------

#[test]
fn a_syntax_error_and_a_main_chunk_error_are_script_errors_with_a_traceback() {
    for (name, source, expected) in [
        ("err_syntax", "this is not lua", "syntax"),
        (
            "err_main",
            "local function f() error('boom in main') end\nf()\n",
            "boom in main",
        ),
    ] {
        let dropped = track_state_drop(name, |_| {});
        let (mut owner, _dir) = spawn(name, source);
        let error = owner.wait_ready(BOUND).expect_err("initialisation fails");
        let (message, traceback) = script_error(&error, name);
        assert!(message.contains(expected), "{message}");
        assert!(!traceback.is_empty(), "{error}");
        assert_eq!(error.owner(), name);
        assert_eq!(owner.state(), VmState::Ending);
        assert!(owner.wait_finished(BOUND), "the thread ends");
        assert!(dropped.load(Ordering::SeqCst), "the state was dropped");
        assert_eq!(owner.state(), VmState::Finished);
    }
}

#[test]
fn an_error_in_startup_or_in_shutdown_is_a_script_error_and_the_thread_ends() {
    let (mut owner, _dir) = spawn(
        "err_start",
        "function startup() local x = nil; return x.field end\n",
    );
    owner.wait_ready(BOUND).expect("ready");
    let error = owner.start(BOUND).expect_err("startup fails");
    let (message, traceback) = script_error(&error, "err_start");
    assert!(message.contains("index a nil value"), "{message}");
    assert!(traceback.contains("stack traceback"), "{traceback}");
    assert_eq!(owner.state(), VmState::Ending);
    assert!(owner.wait_finished(BOUND));

    let (mut owner, _dir) = spawn(
        "err_stop",
        "function shutdown() error('shutdown boom') end\n",
    );
    owner.wait_ready(BOUND).expect("ready");
    owner.start(BOUND).expect("started");
    let error = owner.stop(BOUND).expect_err("shutdown fails");
    let (message, traceback) = script_error(&error, "err_stop");
    assert!(message.contains("shutdown boom"), "{message}");
    assert!(!traceback.is_empty());
    assert!(owner.wait_finished(BOUND));
}

// ---------------------------------------------------------------------------------------------
// 3. Panic
// ---------------------------------------------------------------------------------------------

#[test]
fn a_host_panic_is_reported_and_the_thread_ends_with_its_state_dropped() {
    let name = "panic_main";
    let dropped = track_state_drop(name, |point| {
        assert!(point != Point::AfterMain, "injected host panic");
    });
    let (mut owner, _dir) = spawn(name, "log.info('main')");
    let error = owner.wait_ready(BOUND).expect_err("the owner panicked");
    match &error {
        VmError::Panicked {
            owner: named,
            message,
        } => {
            assert_eq!(named, name);
            assert!(message.contains("injected host panic"), "{message}");
        }
        other => panic!("expected a panic, got {other:?}"),
    }
    assert_eq!(owner.state(), VmState::Ending);
    assert!(owner.wait_finished(BOUND));
    assert!(dropped.load(Ordering::SeqCst), "the state was dropped");
}

// ---------------------------------------------------------------------------------------------
// 4. Deadline and abandonment
// ---------------------------------------------------------------------------------------------

#[test]
fn a_start_deadline_abandons_the_request_and_the_hook_ends_the_endless_loop() {
    // CK-55 replaces CK-53's bounded-loop test: with the hook, the abandoned `startup()` is interrupted.
    let (mut owner, _dir) = spawn(
        "deadline",
        "function startup() while true do end end\nfunction shutdown() log.info('shutdown called') end\n",
    );
    owner.wait_ready(BOUND).expect("ready");
    let deadline = Duration::from_millis(100);
    let begun = Instant::now();
    let error = owner.start(deadline).expect_err("startup never returns");
    let took = begun.elapsed();
    assert_eq!(
        error,
        VmError::Deadline {
            owner: "deadline".to_owned()
        }
    );
    assert!(
        took >= deadline && took < Duration::from_millis(400),
        "{took:?}"
    );
    assert_eq!(owner.state(), VmState::Ending);
    // Not joined by the call; later requests are refused.
    assert!(matches!(
        owner.start(BOUND),
        Err(VmError::State { call: "start", .. })
    ));
    assert!(matches!(
        owner.stop(BOUND),
        Err(VmError::State { call: "stop", .. })
    ));
    // No `cancel()` call: the abandonment alone sets the flag, and the hook unwinds the loop.
    let ended = Instant::now();
    assert!(
        owner.wait_finished(BOUND),
        "the hook interrupts the loop and the thread ends"
    );
    assert!(
        ended.elapsed() < Duration::from_secs(3),
        "{:?}",
        ended.elapsed()
    );
    assert!(
        records("deadline").is_empty(),
        "shutdown() was not called: {:?}",
        records("deadline")
    );
    assert!(matches!(
        owner.start(BOUND),
        Err(VmError::State {
            state: VmState::Finished,
            ..
        })
    ));
}

// ---------------------------------------------------------------------------------------------
// 5. Readiness already reported
// ---------------------------------------------------------------------------------------------

#[test]
fn a_ready_report_that_arrived_earlier_is_consumed_at_once() {
    let reported = reported("early_ready");
    let (mut owner, _dir) = spawn("early_ready", "function startup() log.info('up') end");
    reported
        .recv_timeout(BOUND)
        .expect("the ready report was sent");
    assert_eq!(
        owner.state(),
        VmState::Initialising,
        "the handle has not consumed it"
    );
    let begun = Instant::now();
    owner
        .wait_ready(Duration::from_millis(500))
        .expect("ready at once");
    assert!(begun.elapsed() < Duration::from_millis(400));
    owner.start(BOUND).expect("start is legal now");
    owner.stop(BOUND).expect("stopped");
}

#[test]
fn a_main_chunk_error_reported_earlier_is_returned_at_once() {
    let reported = reported("early_error");
    let (mut owner, _dir) = spawn("early_error", "error('early failure')");
    reported
        .recv_timeout(BOUND)
        .expect("the failure report was sent");
    let begun = Instant::now();
    let error = owner
        .wait_ready(Duration::from_millis(500))
        .expect_err("failed");
    assert!(begun.elapsed() < Duration::from_millis(400));
    let (message, _) = script_error(&error, "early_error");
    assert!(message.contains("early failure"));
    assert!(owner.wait_finished(BOUND));
}

// ---------------------------------------------------------------------------------------------
// 6. Cancel
// ---------------------------------------------------------------------------------------------

#[test]
fn cancel_before_the_main_chunk_ends_the_thread_and_the_chunk_never_runs() {
    let (arrived, release) = hold_at("cancel_early", Point::BeforeMain);
    let (mut owner, _dir) = spawn("cancel_early", "log.info('main ran')");
    arrived
        .recv_timeout(BOUND)
        .expect("the thread reaches the barrier");
    owner.cancel();
    assert_eq!(owner.state(), VmState::Ending);
    release.send(()).expect("the thread is waiting");
    assert!(owner.wait_finished(BOUND));
    assert!(
        records("cancel_early").is_empty(),
        "the main chunk never ran"
    );
}

#[test]
fn cancel_while_idle_ends_the_thread_without_calling_shutdown() {
    for (name, started) in [("cancel_ready", false), ("cancel_started", true)] {
        let (mut owner, _dir) = spawn(
            name,
            "function startup() log.info('startup') end\n\
             function shutdown() log.info('shutdown') end\n",
        );
        owner.wait_ready(BOUND).expect("ready");
        if started {
            owner.start(BOUND).expect("started");
        }
        owner.cancel();
        assert!(owner.wait_finished(BOUND), "an idle owner ends promptly");
        let expected: &[&str] = if started { &["INFO startup"] } else { &[] };
        assert_eq!(records(name), expected, "shutdown() is not called");
    }
}

#[test]
fn cancel_during_a_main_chunk_interrupts_it_and_no_readiness_is_reported() {
    // CK-55 replaces CK-53's "the chunk completes": a running chunk is now interrupted by the hook.
    let (rig, entered) = rig("cancel_main");
    let (mut owner, _dir) = spawn(
        "cancel_main",
        "entered()\nfor i = 1, 400000000 do end\nlog.info('main done')\nfunction startup() log.info('startup') end\n",
    );
    let canceller = cancel_on_entry("cancel_main", entered);
    let error = owner
        .wait_ready(BOUND)
        .expect_err("the chunk is interrupted, not completed");
    assert_eq!(
        error,
        VmError::Cancelled {
            owner: "cancel_main".to_owned()
        }
    );
    canceller.join().expect("the canceller ends");
    assert!(owner.wait_finished(BOUND));
    assert!(
        records("cancel_main").is_empty(),
        "the chunk did not finish: no `main done`, no startup()"
    );
    assert!(rig.dropped.load(Ordering::SeqCst), "the state was dropped");
}

#[test]
fn dropping_an_owner_never_blocks() {
    // A finished thread is joined.
    let (mut owner, _dir) = spawn("drop_done", "");
    owner.wait_ready(BOUND).expect("ready");
    owner.stop(BOUND).expect("stopped");
    let begun = Instant::now();
    drop(owner);
    assert!(begun.elapsed() < Duration::from_millis(200));

    // A thread still running a bounded loop is detached.
    let name = "drop_running";
    let (entered, _) = signal_on_entered(name);
    let (owner, _dir) = spawn(name, &format!("entered()\n{}\n", spin(400)));
    entered
        .recv_timeout(BOUND)
        .expect("the main chunk is running");
    let begun = Instant::now();
    drop(owner);
    assert!(
        begun.elapsed() < Duration::from_millis(200),
        "{:?}",
        begun.elapsed()
    );
}

// ---------------------------------------------------------------------------------------------
// 7. Out of order
// ---------------------------------------------------------------------------------------------

pub(super) fn expect_state(result: Result<(), VmError>, call: &'static str, state: VmState) {
    match result {
        Err(VmError::State {
            call: refused,
            state: seen,
            ..
        }) => {
            assert_eq!((refused, seen), (call, state));
        }
        other => panic!("expected a state error for {call} in {state}, got {other:?}"),
    }
}

#[test]
fn every_illegal_call_returns_a_state_error_and_sends_nothing() {
    let name = "order";
    let (arrived, release) = hold_at(name, Point::BeforeMain);
    let (mut owner, _dir) = spawn(
        name,
        "function startup() log.info('startup') end\n\
         function shutdown() log.info('shutdown') end\n",
    );
    arrived
        .recv_timeout(BOUND)
        .expect("the thread is initialising");
    expect_state(owner.start(BOUND), "start", VmState::Initialising);
    expect_state(owner.stop(BOUND), "stop", VmState::Initialising);
    release.send(()).expect("release");
    owner.wait_ready(BOUND).expect("ready");
    expect_state(owner.wait_ready(BOUND), "wait_ready", VmState::Ready);
    owner.start(BOUND).expect("started");
    expect_state(owner.wait_ready(BOUND), "wait_ready", VmState::Started);
    expect_state(owner.start(BOUND), "start", VmState::Started);
    owner.cancel();
    expect_state(owner.wait_ready(BOUND), "wait_ready", VmState::Ending);
    expect_state(owner.start(BOUND), "start", VmState::Ending);
    expect_state(owner.stop(BOUND), "stop", VmState::Ending);
    assert!(owner.wait_finished(BOUND));
    expect_state(owner.wait_ready(BOUND), "wait_ready", VmState::Finished);
    expect_state(owner.start(BOUND), "start", VmState::Finished);
    expect_state(owner.stop(BOUND), "stop", VmState::Finished);
    assert_eq!(
        records(name),
        ["INFO startup"],
        "nothing illegal reached the script"
    );
}

// ---------------------------------------------------------------------------------------------
// 8. Two owners in parallel
// ---------------------------------------------------------------------------------------------

/// A rendezvous of `parties` threads that gives up after [`BOUND`] instead of waiting for ever.
pub(super) struct Rendezvous {
    pub(super) arrived: Mutex<usize>,
    pub(super) changed: Condvar,
    pub(super) parties: usize,
}

impl Rendezvous {
    pub(super) fn meet(&self) -> bool {
        let mut arrived = self.arrived.lock().unwrap_or_else(PoisonError::into_inner);
        *arrived += 1;
        self.changed.notify_all();
        let give_up = Instant::now() + BOUND;
        while *arrived < self.parties {
            let left = give_up.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            arrived = self
                .changed
                .wait_timeout(arrived, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        true
    }
}

fn meet_on(name: &str, rendezvous: &Arc<Rendezvous>) {
    let rendezvous = Arc::clone(rendezvous);
    hooks::register(
        name,
        Hooks {
            at: Box::new(|_, _| {}),
            install: Some(Box::new(move |lua: &Lua| {
                let rendezvous = Arc::clone(&rendezvous);
                let meet = lua.create_function(move |_, ()| {
                    if rendezvous.meet() {
                        Ok(())
                    } else {
                        Err(mlua::Error::runtime("the other owner never arrived"))
                    }
                })?;
                lua.globals().set("meet", meet)
            })),
        },
    );
}

#[test]
fn two_owners_initialise_in_parallel_and_one_failing_does_not_affect_the_other() {
    let rendezvous = Arc::new(Rendezvous {
        arrived: Mutex::new(0),
        changed: Condvar::new(),
        parties: 2,
    });
    meet_on("par_bad", &rendezvous);
    meet_on("par_good", &rendezvous);
    let (mut bad, _bad_dir) = spawn(
        "par_bad",
        "meet()\nfunction startup() error('bad owner fails') end\n",
    );
    let (mut good, _good_dir) = spawn(
        "par_good",
        "meet()\nfunction startup() log.info('good started') end\n\
         function shutdown() log.info('good stopped') end\n",
    );
    // Each main chunk waits for the other: they can only both become ready if they run at once.
    bad.wait_ready(BOUND).expect("the bad owner initialised");
    good.wait_ready(BOUND).expect("the good owner initialised");
    let error = bad
        .start(BOUND)
        .expect_err("the bad owner fails in startup");
    assert!(
        script_error(&error, "par_bad")
            .0
            .contains("bad owner fails")
    );
    good.start(BOUND).expect("the good owner starts");
    good.stop(BOUND).expect("the good owner stops cleanly");
    assert!(bad.wait_finished(BOUND));
    assert_eq!(
        records("par_good"),
        ["INFO good started", "INFO good stopped"]
    );
}
