//! Multi-owner isolation, post-panic guard, and teardown panic handling tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// 5. Independence
// ---------------------------------------------------------------------------------------------

#[test]
fn calls_to_one_owner_do_not_run_on_or_wait_for_the_other() {
    let slow = Probe::new();
    let quick = Probe::new();
    let (mut a, _dir_a) = slow.started(
        "indep_a",
        "ext.on_blocker(function() ext.entered() ext.block() return 'a done' end)",
        2,
    );
    let (mut b, _dir_b) = quick.started(
        "indep_b",
        "ext.on_echo(function(...) ext.count() return ... end)",
        2,
    );
    a.post("blocker", Vec::new()).expect("posted");
    slow.entered
        .recv_timeout(BOUND)
        .expect("a is inside its callback");
    // While `a` is stuck in its callback, `b` serves calls and stops.
    b.post("echo", vec![ConfigValue::Integer(4)])
        .expect("posted");
    assert_eq!(returned(&next_result(&mut b)), [int(4)]);
    assert_eq!(quick.calls(), 1);
    assert_eq!(slow.calls(), 0);
    b.stop(BOUND).expect("b stops while a is busy");
    assert!(a.take_result().is_none(), "a's call has not finished");
    slow.release.send(()).expect("release a");
    assert_eq!(returned(&next_result(&mut a)), [text("a done")]);
    a.stop(BOUND).expect("a stops");
}

#[test]
fn a_panic_raised_from_a_finalizer_cannot_unwind_into_the_script_but_still_ends_the_owner_as_a_panic()
 {
    // Lua turns an error in a `__gc` finalizer into a warning, so the script goes on and finishes
    // normally; the recorded panic still decides the outcome.
    let probe = Probe::new();
    let (mut owner, _dir) = probe.spawn(
        "panic_gc_main",
        "setmetatable({}, {__gc = function() ext.boom() end})\ncollectgarbage()\n",
        0,
        None,
    );
    let error = owner.wait_ready(BOUND).expect_err("the finalizer panicked");
    assert!(
        matches!(&error, VmError::Panicked { message, .. } if message.contains("boom msg")),
        "{error:?}"
    );
    assert!(owner.wait_finished(BOUND));

    let (mut owner, _dir) = probe.started(
        "panic_gc_call",
        "ext.on_boom(function()\n\
           setmetatable({}, {__gc = function() ext.boom() end})\n\
           collectgarbage()\n\
           return 'returned normally'\n\
         end)\n",
        2,
    );
    owner.post("boom", Vec::new()).expect("posted");
    owner.request_stop().expect("sent");
    let error = owner
        .await_stopped(BOUND)
        .expect_err("the owner ended as a panic");
    assert!(
        matches!(&error, VmError::Panicked { message, .. } if message.contains("boom msg")),
        "{error:?}"
    );
    assert!(owner.wait_finished(BOUND));
    assert!(
        owner.take_result().is_none(),
        "the call that panicked has no result"
    );
}

// ---------------------------------------------------------------------------------------------
// Fix 1: wrappers independent of script globals, and panics during teardown
// ---------------------------------------------------------------------------------------------

#[test]
fn rebinding_or_removing_type_neither_bypasses_the_post_panic_guard_nor_breaks_xpcall() {
    let rebinds = [
        (
            "rebind_type_fn",
            "type = function() return 'not-function' end",
        ),
        ("rebind_type_nil", "type = nil"),
        (
            "rebind_many",
            "type = nil select = nil assert = nil error = nil tostring = nil pcall = nil \
             setmetatable = nil getmetatable = nil rawequal = nil next = nil _G.xpcall = nil",
        ),
    ];
    for (name, rebind) in rebinds {
        let probe = Probe::new();
        let (mut owner, _dir) = probe.spawn(
            name,
            &format!(
                "local xpcall, mark, boom = xpcall, ext.mark, ext.boom\n\
                 {rebind}\n\
                 xpcall(boom, function(e) mark('handler') return e end)\n\
                 mark('after')\n"
            ),
            0,
            None,
        );
        let error = owner.wait_ready(BOUND).expect_err(name);
        assert!(
            matches!(&error, VmError::Panicked { message, .. } if message.contains("boom msg")),
            "{name}: {error:?}"
        );
        assert!(owner.wait_finished(BOUND));
        assert!(probe.marks().is_empty(), "{name}: {:?}", probe.marks());
    }
}

#[test]
fn an_ordinary_xpcall_and_pcall_still_work_after_type_and_friends_are_removed() {
    let probe = Probe::new();
    let (mut owner, _dir) = probe.spawn(
        "ordinary_xpcall",
        "local xpcall, pcall, mark, tostring = xpcall, pcall, ext.mark, tostring\n\
         type = nil\n\
         local ok, v = xpcall(function(a, b) return a + b end, function(e) return e end, 3, 4)\n\
         assert(ok == true and v == 7)\n\
         local ok2, e2 = xpcall(function() error('x', 0) end, function(e) mark('handler') return 'handled ' .. e end)\n\
         assert(ok2 == false and e2 == 'handled x', tostring(e2))\n\
         assert(select('#', xpcall(function() return 1, 2, 3 end, print)) == 4)\n\
         local ok3 = pcall(error, 'y')\n\
         assert(ok3 == false)\n\
         assert(not pcall(xpcall))\n\
         mark('done')\n",
        0,
        None,
    );
    owner
        .wait_ready(BOUND)
        .expect("the standard behaviour is preserved");
    assert_eq!(probe.marks(), ["handler", "done"]);
}

#[test]
fn a_finite_close_handler_may_still_run_after_a_host_panic_and_the_outcome_stays_panicked() {
    let probe = Probe::new();
    let (mut owner, _dir) = probe.spawn(
        "panic_close",
        "local function f()\n\
           local guard <close> = setmetatable({}, {__close = function() ext.mark('closed') end})\n\
           pcall(ext.boom)\n\
           ext.mark('after')\n\
         end\n\
         f()\n\
         ext.mark('later')\n",
        0,
        None,
    );
    let error = owner.wait_ready(BOUND).expect_err("panicked");
    assert!(
        matches!(&error, VmError::Panicked { message, .. } if message.contains("boom msg")),
        "{error:?}"
    );
    assert!(owner.wait_finished(BOUND));
    assert_eq!(probe.marks(), ["closed"], "cleanup ran; nothing else did");
}

#[test]
fn setters_reject_two_arguments_and_register_nothing() {
    let probe = Probe::new();
    let (mut owner, _dir) = probe.started(
        "setter_two",
        "local ok, err = pcall(ext.on_add, function() return 1 end, function() return 2 end)\n\
         assert(ok == false and tostring(err):find('bad argument', 1, true), tostring(err))\n",
        2,
    );
    owner.post("add", Vec::new()).expect("posted");
    assert_eq!(next_result(&mut owner).outcome, CallOutcome::NotRegistered);
    owner.stop(BOUND).expect("stopped");
}

#[test]
fn a_host_panic_during_state_drop_makes_stop_return_panicked_never_ok() {
    let probe = Probe::new();
    let name = "teardown_stop";
    let wakes = Wakes::new();
    let (mut owner, _dir) = probe.spawn(
        name,
        "keeper = setmetatable({}, {__gc = function() ext.boom() end})\n",
        0,
        Some(wakes.wake()),
    );
    owner
        .wait_ready(BOUND)
        .expect("ready: nothing has panicked yet");
    owner.start(BOUND).expect("started");
    let error = owner
        .stop(BOUND)
        .expect_err("the finalizer panicked during the drop");
    assert!(
        matches!(&error, VmError::Panicked { owner: named, message }
            if named == name && message.contains("boom msg")),
        "{error:?}"
    );
    assert!(owner.wait_finished(BOUND));
    assert_eq!(owner.state(), VmState::Finished);
    assert!(
        records(name).is_empty(),
        "the panic was reported to the caller, so it is not also logged: {:?}",
        records(name)
    );
    // The final wake still comes after the state drop and after the failure report.
    assert_eq!(
        wakes.count(),
        4,
        "ready, start, the failed stop, and the end"
    );
}

/// The record a teardown panic leaves when an earlier failure was already selected as the outcome.
const TEARDOWN_RECORD: &str = "ERROR host function panicked during teardown: owned boom msg";

#[test]
fn a_failure_selected_before_teardown_stands_and_the_teardown_panic_is_logged_once() {
    // The rule is about selection, not delivery: the failure is chosen before the state is dropped (the
    // report is only sent after the drop), it stays the primary cause, and the late panic gets one record.
    let probe = Probe::new();

    // A Lua error in the main chunk.
    let name = "teardown_after_main_error";
    let (mut owner, _dir) = probe.spawn(
        name,
        "keeper = setmetatable({}, {__gc = function() ext.boom_text() end})\n\
         error('original Lua failure')\n",
        0,
        None,
    );
    let error = owner.wait_ready(BOUND).expect_err("the main chunk failed");
    assert!(
        script_error(&error, name)
            .0
            .contains("original Lua failure"),
        "{error:?}"
    );
    assert!(owner.wait_finished(BOUND));
    assert_eq!(records(name), [TEARDOWN_RECORD]);

    // A Lua error in `shutdown()`: readiness succeeds, the stop fails with the Lua error, not with the
    // teardown panic, and the teardown panic is logged.
    let name = "teardown_after_shutdown_error";
    let (mut owner, _dir) = probe.spawn(
        name,
        "keeper = setmetatable({}, {__gc = function() ext.boom_text() end})\n\
         function shutdown() error('shutdown Lua failure') end\n",
        0,
        None,
    );
    owner
        .wait_ready(BOUND)
        .expect("ready: nothing has failed yet");
    owner.start(BOUND).expect("started");
    let error = owner
        .stop(BOUND)
        .expect_err("shutdown() raised a Lua error");
    assert!(
        script_error(&error, name)
            .0
            .contains("shutdown Lua failure"),
        "{error:?}"
    );
    assert!(owner.wait_finished(BOUND));
    assert_eq!(records(name), [TEARDOWN_RECORD]);

    // An earlier host panic.
    let name = "teardown_after_panic";
    let (mut owner, _dir) = probe.spawn(
        name,
        "keeper = setmetatable({}, {__gc = function() ext.boom_text() end})\next.boom()\n",
        0,
        None,
    );
    let error = owner.wait_ready(BOUND).expect_err("panicked");
    assert!(
        matches!(&error, VmError::Panicked { message, .. } if message == "boom msg"),
        "{error:?}"
    );
    assert!(owner.wait_finished(BOUND));
    assert_eq!(records(name), [TEARDOWN_RECORD]);
}

#[test]
fn a_teardown_panic_of_a_cancelled_owner_has_no_caller_to_tell_so_it_is_logged() {
    let probe = Probe::new();
    let name = "teardown_cancelled";
    let (mut owner, _dir) = probe.spawn(
        name,
        "keeper = setmetatable({}, {__gc = function() ext.boom() end})\n",
        0,
        None,
    );
    owner.wait_ready(BOUND).expect("ready");
    owner.cancel();
    assert!(owner.wait_finished(BOUND));
    assert_eq!(
        records(name),
        ["ERROR host function panicked during teardown: boom msg"]
    );
}
