//! Non-abandoning lifecycle polling and state-refusal tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// 1. Non-abandoning polls
// ---------------------------------------------------------------------------------------------

#[test]
fn polls_do_not_cancel_a_slow_main_chunk_or_a_slow_startup() {
    let name = "poll_slow";
    let (arrived, release) = hold_points(name, &[Point::BeforeMain, Point::BeforeStartup]);
    let (mut owner, _dir) = spawn(
        name,
        "function startup() log.info('up') end\nfunction shutdown() log.info('down') end\n",
    );
    let flag = hooks::cancel_flag(name);
    assert_eq!(arrived.recv_timeout(BOUND), Ok(Point::BeforeMain));
    let sent = hooks::sent_so_far(name);
    for _ in 0..8 {
        assert_eq!(poll_ready(&mut owner), Ok(Progress::Pending));
        assert!(
            !flag.load(Ordering::SeqCst),
            "a poll never sets the cancel flag"
        );
        assert_eq!(owner.state(), VmState::Initialising);
    }
    assert_eq!(owner.poll_ready(Duration::ZERO), Ok(Progress::Pending));
    assert_eq!(hooks::sent_so_far(name), sent, "a poll sends no command");
    release.send(()).expect("release the main chunk");
    poll_until_done(&mut owner, poll_ready).expect("ready");
    assert_eq!(owner.state(), VmState::Ready);

    owner.request_start().expect("sent");
    assert_eq!(arrived.recv_timeout(BOUND), Ok(Point::BeforeStartup));
    let sent = hooks::sent_so_far(name);
    for _ in 0..8 {
        assert_eq!(poll_started(&mut owner), Ok(Progress::Pending));
        assert!(!flag.load(Ordering::SeqCst));
        assert_eq!(owner.state(), VmState::Starting);
    }
    assert_eq!(hooks::sent_so_far(name), sent);
    release.send(()).expect("release startup");
    poll_until_done(&mut owner, poll_started).expect("started");
    assert_eq!(owner.state(), VmState::Started);

    owner.stop(BOUND).expect("the VM stops normally");
    assert_eq!(owner.state(), VmState::Finished);
    assert_eq!(records(name), ["INFO up", "INFO down"]);
}

#[test]
fn a_failing_main_chunk_and_a_failing_startup_are_reported_through_the_poll() {
    let (mut owner, _dir) = spawn("poll_fail_main", "error('main broke')");
    let error = poll_until_done(&mut owner, poll_ready).expect_err("the main chunk failed");
    let (message, traceback) = script_error(&error, "poll_fail_main");
    assert!(message.contains("main broke"), "{message}");
    assert!(traceback.contains("stack traceback"), "{traceback}");
    assert_eq!(owner.state(), VmState::Ending);
    assert!(matches!(
        owner.poll_ready(Duration::ZERO),
        Err(VmError::State {
            call: "poll_ready",
            state: VmState::Ending,
            ..
        })
    ));

    let (mut owner, _dir) = spawn(
        "poll_fail_start",
        "function startup() error('start broke') end",
    );
    owner.wait_ready(BOUND).expect("ready");
    owner.request_start().expect("sent");
    let error = poll_until_done(&mut owner, poll_started).expect_err("startup failed");
    assert!(
        script_error(&error, "poll_fail_start")
            .0
            .contains("start broke")
    );
    assert_eq!(owner.state(), VmState::Ending);

    // A panic is reported through the poll as `wait_ready` reports it.
    let name = "poll_panic";
    let dropped = track_state_drop(name, |point| {
        assert!(point != Point::AfterMain, "injected host panic");
    });
    let (mut owner, _dir) = spawn(name, "log.info('main')");
    let error = poll_until_done(&mut owner, poll_ready).expect_err("the owner panicked");
    assert!(
        matches!(&error, VmError::Panicked { message, .. } if message.contains("injected host panic")),
        "{error:?}"
    );
    assert_eq!(owner.state(), VmState::Ending);
    assert!(owner.wait_finished(BOUND));
    assert!(dropped.load(Ordering::SeqCst));
}

#[test]
fn a_zero_poll_observes_an_arrived_report_and_a_later_wait_still_sees_one() {
    let name = "poll_zero";
    let reported = reported(name);
    let (mut owner, _dir) = spawn(name, "function startup() end");
    reported.recv_timeout(BOUND).expect("the thread reported");
    assert_eq!(owner.poll_ready(Duration::ZERO), Ok(Progress::Done));
    assert_eq!(owner.state(), VmState::Ready);
    owner.stop(BOUND).expect("stopped");

    // Pending leaves the request in flight: `wait_ready` still consumes the report.
    let name = "poll_then_wait";
    let (arrived, release) = hold_points(name, &[Point::BeforeMain]);
    let (mut owner, _dir) = spawn(name, "");
    assert_eq!(arrived.recv_timeout(BOUND), Ok(Point::BeforeMain));
    assert_eq!(owner.poll_ready(Duration::ZERO), Ok(Progress::Pending));
    release.send(()).expect("release");
    owner.wait_ready(BOUND).expect("ready after a pending poll");
    assert_eq!(owner.state(), VmState::Ready);
}

#[test]
fn the_existing_waits_still_abandon_on_a_missed_deadline() {
    let name = "poll_then_abandon";
    let (arrived, release) = hold_points(name, &[Point::BeforeMain]);
    let (mut owner, _dir) = spawn(name, "");
    let flag = hooks::cancel_flag(name);
    assert_eq!(arrived.recv_timeout(BOUND), Ok(Point::BeforeMain));
    assert_eq!(owner.poll_ready(Duration::ZERO), Ok(Progress::Pending));
    assert!(!flag.load(Ordering::SeqCst));
    assert_eq!(
        owner.wait_ready(Duration::ZERO),
        Err(VmError::Deadline {
            owner: name.to_owned()
        })
    );
    assert!(
        flag.load(Ordering::SeqCst),
        "the wait abandoned the request"
    );
    assert_eq!(owner.state(), VmState::Ending);
    release.send(()).expect("release");
    assert!(owner.wait_finished(BOUND));
}

#[test]
fn polls_in_the_wrong_state_are_refused_and_send_nothing() {
    fn refused(result: Result<Progress, VmError>, call: &'static str, state: VmState) {
        match result {
            Err(VmError::State {
                call: named,
                state: at,
                ..
            }) => {
                assert_eq!((named, at), (call, state));
            }
            other => panic!("expected a state error for {call}, got {other:?}"),
        }
    }
    let name = "poll_states";
    let (mut owner, _dir) = spawn(name, "function startup() end");
    let sent = hooks::sent_so_far(name);
    refused(
        owner.poll_started(Duration::ZERO),
        "poll_started",
        VmState::Initialising,
    );
    owner.wait_ready(BOUND).expect("ready");
    refused(
        owner.poll_ready(Duration::ZERO),
        "poll_ready",
        VmState::Ready,
    );
    refused(
        owner.poll_started(Duration::ZERO),
        "poll_started",
        VmState::Ready,
    );
    assert_eq!(hooks::sent_so_far(name), sent);
    owner.request_start().expect("sent");
    refused(
        owner.poll_ready(Duration::ZERO),
        "poll_ready",
        VmState::Starting,
    );
    poll_until_done(&mut owner, poll_started).expect("started");
    refused(
        owner.poll_ready(Duration::ZERO),
        "poll_ready",
        VmState::Started,
    );
    refused(
        owner.poll_started(Duration::ZERO),
        "poll_started",
        VmState::Started,
    );
    owner.request_stop().expect("sent");
    refused(
        owner.poll_ready(Duration::ZERO),
        "poll_ready",
        VmState::Stopping,
    );
    refused(
        owner.poll_started(Duration::ZERO),
        "poll_started",
        VmState::Stopping,
    );
    owner.await_stopped(BOUND).expect("stopped");
    refused(
        owner.poll_ready(Duration::ZERO),
        "poll_ready",
        VmState::Finished,
    );
    refused(
        owner.poll_started(Duration::ZERO),
        "poll_started",
        VmState::Finished,
    );
    let after = hooks::sent_so_far(name);
    assert_eq!(
        (after.start, after.stop),
        (1, 1),
        "only the two real requests were sent"
    );
}
