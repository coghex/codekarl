//! Endless-loop interruption, coroutine/pcall cancellation, and uninterruptible limit-child tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// CK-55: the instruction hook, the wrappers and the interruption
// ---------------------------------------------------------------------------------------------

/// What a hook test watches besides the `entered()` signal: `block()` released by a channel, and the
/// flag a sentinel in the state sets when the state is dropped.
pub(super) struct Rig {
    pub(super) release: Sender<()>,
    pub(super) dropped: Arc<AtomicBool>,
}

/// Registers hooks for `name`: a sentinel in the state, and the host functions `entered()` (signals the
/// returned receiver), `block()` (blocks on a channel for at most [`BOUND`]) and `spin_ms(n)`.
pub(super) fn rig(name: &str) -> (Rig, Receiver<()>) {
    let dropped = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&dropped);
    let (entered_tx, entered) = mpsc::channel();
    let entered_tx = Mutex::new(entered_tx);
    let (release, release_rx) = mpsc::channel();
    let release_rx = Arc::new(Mutex::new(release_rx));
    hooks::register(
        name,
        Hooks {
            at: Box::new(move |point, lua| {
                if let (Point::StateCreated, Some(lua)) = (point, lua) {
                    let sentinel = lua
                        .create_userdata(Sentinel(Arc::clone(&flag)))
                        .expect("a sentinel");
                    lua.globals().set("sentinel", sentinel).expect("a global");
                }
            }),
            install: Some(Box::new(move |lua: &Lua| {
                add_spin(lua)?;
                let sender = entered_tx
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                lua.globals().set(
                    "entered",
                    lua.create_function(move |_, ()| {
                        let _ = sender.send(());
                        Ok(())
                    })?,
                )?;
                let receiver = Arc::clone(&release_rx);
                lua.globals().set(
                    "block",
                    lua.create_function(move |_, ()| {
                        let _ = receiver
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .recv_timeout(BOUND);
                        Ok(())
                    })?,
                )
            })),
        },
    );
    (Rig { release, dropped }, entered)
}

/// Sets the owner's cancel flag from another thread once the script has signalled `entered()`, so the
/// waiting call on this thread sees the cancellation arrive while it waits. Call after `spawn`.
pub(super) fn cancel_on_entry(name: &str, entered: Receiver<()>) -> thread::JoinHandle<()> {
    let flag = hooks::cancel_flag(name);
    thread::spawn(move || {
        if entered.recv_timeout(BOUND).is_ok() {
            flag.store(true, Ordering::SeqCst);
        }
    })
}

fn cancelled(name: &str) -> VmError {
    VmError::Cancelled {
        owner: name.to_owned(),
    }
}

/// Asserts the end of an interrupted owner: the thread ends, and the state was dropped.
fn assert_ended(owner: &mut VmOwner, rig: &Rig) {
    assert!(
        owner.wait_finished(BOUND),
        "the interrupted owner's thread ends"
    );
    assert!(rig.dropped.load(Ordering::SeqCst), "the state was dropped");
}

#[test]
fn an_endless_loop_is_interrupted_in_the_main_chunk_startup_and_shutdown() {
    // The main chunk: cancel during `wait_ready`.
    let (r, entered) = rig("loop_main");
    let (mut owner, _dir) = spawn("loop_main", "entered()\nwhile true do end\n");
    let canceller = cancel_on_entry("loop_main", entered);
    assert_eq!(owner.wait_ready(BOUND), Err(cancelled("loop_main")));
    canceller.join().expect("canceller");
    assert_eq!(owner.state(), VmState::Ending);
    assert_ended(&mut owner, &r);

    // `startup()`: cancel during `start`.
    let (r, entered) = rig("loop_start");
    let (mut owner, _dir) = spawn(
        "loop_start",
        "function startup() entered() while true do end end\n",
    );
    owner.wait_ready(BOUND).expect("ready");
    let canceller = cancel_on_entry("loop_start", entered);
    assert_eq!(owner.start(BOUND), Err(cancelled("loop_start")));
    canceller.join().expect("canceller");
    assert_ended(&mut owner, &r);

    // `shutdown()`: cancel during `stop`.
    let (r, entered) = rig("loop_stop");
    let (mut owner, _dir) = spawn(
        "loop_stop",
        "function shutdown() entered() while true do end end\n",
    );
    owner.wait_ready(BOUND).expect("ready");
    owner.start(BOUND).expect("started");
    let canceller = cancel_on_entry("loop_stop", entered);
    assert_eq!(owner.stop(BOUND), Err(cancelled("loop_stop")));
    canceller.join().expect("canceller");
    assert_ended(&mut owner, &r);
}

/// The protected-call counterexamples: each loops forever and survives a hook that only raises.
const PROTECTED: [(&str, &str); 8] = [
    (
        "prot_pcall",
        "entered() while true do pcall(function() while true do end end) end",
    ),
    (
        "prot_xpcall",
        "entered() while true do xpcall(function() while true do end end, function(e) return 'handled' end) end",
    ),
    (
        "prot_resume",
        "entered() local co = coroutine.create(function() while true do end end) while true do coroutine.resume(co) end",
    ),
    (
        "prot_close",
        "entered() local function inner() while true do end end local x <close> = setmetatable({}, {__close = function() while true do end end}) inner()",
    ),
    (
        "prot_masking",
        "entered() while true do pcall(function() local x <close> = setmetatable({}, {__close = function() error('masked') end}) while true do end end) end",
    ),
    (
        "prot_handler_value",
        "entered() while true do xpcall(function() while true do end end, function(e) return 'an ordinary value' end) end",
    ),
    (
        "prot_handler_swallows",
        "entered() while true do xpcall(function() while true do end end, function(e) end) end",
    ),
    (
        "prot_coclose",
        "entered() while true do local co = coroutine.create(function() local x <close> = setmetatable({}, {__close = function() error('x') end}) coroutine.yield() end) coroutine.resume(co) pcall(coroutine.close, co) end",
    ),
];

#[test]
fn protected_calls_do_not_save_a_script_from_cancellation() {
    for (name, script) in PROTECTED {
        let (r, entered) = rig(name);
        let (mut owner, _dir) = spawn(name, script);
        let canceller = cancel_on_entry(name, entered);
        assert_eq!(
            owner.wait_ready(BOUND),
            Err(cancelled(name)),
            "{name}: {script}"
        );
        canceller.join().expect("canceller");
        assert_ended(&mut owner, &r);
    }
}

#[test]
fn an_endless_loop_inside_a_coroutine_is_interrupted() {
    let (r, entered) = rig("coroutine_loop");
    let (mut owner, _dir) = spawn(
        "coroutine_loop",
        "function startup() entered() local f = coroutine.wrap(function() while true do end end) f() end\n",
    );
    owner.wait_ready(BOUND).expect("ready");
    let canceller = cancel_on_entry("coroutine_loop", entered);
    assert_eq!(owner.start(BOUND), Err(cancelled("coroutine_loop")));
    canceller.join().expect("canceller");
    assert_ended(&mut owner, &r);
}

/// Expressions whose results the standard protected-call functions define; the summary is the same
/// text from the wrapped functions (in an owner, flag clear) and from the standard ones (a plain state).
const WRAPPER_SUMMARY: &str = "
local out = {}
local function note(label, ...)
  local parts = {}
  for i = 1, select('#', ...) do
    local v = select(i, ...)
    parts[#parts + 1] = type(v) == 'table' and 'table' or (tostring(v):gsub('^.*:%d+: ', ''))
  end
  out[#out + 1] = label .. '=' .. table.concat(parts, ',')
end
note('pcall-error', pcall(error, 'x'))
note('pcall-table', pcall(error, {}))
note('pcall-ok', pcall(function(...) return ... end, 1, 2, 3))
note('pcall-none', pcall(function() end))
note('xpcall-handler', xpcall(error, function(m) return 'H:' .. tostring(m) end, 'boom'))
note('xpcall-ok', xpcall(function(a, b) return a + b end, print, 3, 4))
local bad = coroutine.create(function() error('inside') end)
note('resume-error', coroutine.resume(bad))
note('resume-dead', coroutine.resume(bad))
local good = coroutine.create(function(a) local b = coroutine.yield(a + 1) return b * 2 end)
note('resume-1', coroutine.resume(good, 1))
note('resume-2', coroutine.resume(good, 5))
note('close-dead', coroutine.close(good))
local pending = coroutine.create(function() local x <close> = setmetatable({}, {__close = function() error('closing') end}) coroutine.yield() end)
coroutine.resume(pending)
note('close-pending', coroutine.close(pending))
return table.concat(out, ';')
";

#[test]
fn with_the_flag_clear_the_wrappers_return_exactly_what_the_standard_functions_return() {
    let plain: String = Lua::new()
        .load(WRAPPER_SUMMARY)
        .eval()
        .expect("the standard functions run the summary");
    let (mut owner, _dir) = spawn(
        "wrapped_same",
        &format!("log.info((function() {WRAPPER_SUMMARY} end)())"),
    );
    owner.wait_ready(BOUND).expect("ready");
    owner.stop(BOUND).expect("stopped");
    assert_eq!(records("wrapped_same"), [format!("INFO {plain}")]);
    assert!(
        plain.contains("pcall-error=false,x") && plain.contains("close-dead=true"),
        "{plain}"
    );
}

#[test]
fn raising_the_interruption_text_with_the_flag_clear_is_an_ordinary_script_error() {
    let (mut owner, _dir) = spawn("text_only", "error('ck-lua: interrupted')");
    let error = owner.wait_ready(BOUND).expect_err("an ordinary error");
    let (message, _traceback) = script_error(&error, "text_only");
    assert!(message.contains("ck-lua: interrupted"), "{message}");
    assert!(matches!(error, VmError::Script { .. }));
}

/// Runs this test binary again for one stuck-owner case (`limit_child` does the work) and waits for its
/// report. The child's owner thread is stuck for good, so the reaper kills and reaps the child.
fn run_limit_child(case: &str) {
    let exe = std::env::current_exe().expect("the test binary");
    let child = Command::new(exe)
        .args([
            "--exact",
            "tests::limit_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("CK_LUA_LIMIT_CHILD", case)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the child starts");
    let mut reaper = Reaper(child);
    let stdout = pump(reaper.0.stdout.take().expect("piped stdout"));
    let mut seen = Vec::new();
    let marker = format!("limit-ok {case}");
    assert!(
        read_until(&stdout, &mut seen, &marker, BOUND),
        "the child did not report: {}",
        String::from_utf8_lossy(&seen)
    );
}

#[test]
fn an_endless_loop_in_a_gc_finalizer_cannot_be_interrupted_and_ends_as_a_missed_deadline() {
    run_limit_child("gc");
}

#[test]
fn an_endless_close_handler_of_the_interrupted_frame_cannot_be_interrupted() {
    run_limit_child("close");
}

#[test]
fn a_blocking_host_call_is_not_interrupted_until_it_returns() {
    let (r, entered) = rig("blocked");
    let (mut owner, _dir) = spawn("blocked", "entered()\nblock()\nwhile true do end\n");
    let canceller = cancel_on_entry("blocked", entered);
    canceller.join().expect("the cancel was set after entry");
    // Cancelled, but the host function has not returned: the thread does not end.
    assert!(
        !owner.wait_finished(Duration::from_millis(300)),
        "a blocking host function is outside the hook"
    );
    // Released (on every path the host function also gives up by itself after BOUND), it ends.
    r.release.send(()).expect("the host function is waiting");
    assert_eq!(owner.wait_ready(BOUND), Err(cancelled("blocked")));
    assert_ended(&mut owner, &r);
}

#[test]
fn with_the_flag_clear_a_long_loop_gives_the_right_result() {
    let (mut owner, _dir) = spawn(
        "no_interference",
        "local sum = 0 for i = 1, 100000 do sum = sum + i end log.info(sum)\n",
    );
    owner.wait_ready(BOUND).expect("ready");
    owner.stop(BOUND).expect("stopped");
    assert_eq!(records("no_interference"), ["INFO 5000050000"]);
}
