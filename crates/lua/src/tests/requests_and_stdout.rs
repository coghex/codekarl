//! Concurrent request/await scheduling and stdout flushing child-process tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// CK-57: requests separate from waits
// ---------------------------------------------------------------------------------------------

/// Gives the owner a host function per rendezvous (`meet_start()`, `meet_stop()`), and `spin_ms(n)`.
fn meet_functions(name: &str, meetings: &[(&'static str, &Arc<Rendezvous>)]) {
    let meetings: Vec<(&'static str, Arc<Rendezvous>)> = meetings
        .iter()
        .map(|(function, rendezvous)| (*function, Arc::clone(rendezvous)))
        .collect();
    hooks::register(
        name,
        Hooks {
            at: Box::new(|_, _| {}),
            install: Some(Box::new(move |lua: &Lua| {
                add_spin(lua)?;
                for (function, rendezvous) in &meetings {
                    let rendezvous = Arc::clone(rendezvous);
                    let meet = lua.create_function(move |_, ()| {
                        if rendezvous.meet() {
                            Ok(())
                        } else {
                            Err(mlua::Error::runtime("the other request never arrived"))
                        }
                    })?;
                    lua.globals().set(*function, meet)?;
                }
                Ok(())
            })),
        },
    );
}

fn new_rendezvous() -> Arc<Rendezvous> {
    Arc::new(Rendezvous {
        arrived: Mutex::new(0),
        changed: Condvar::new(),
        parties: 2,
    })
}

#[test]
fn requests_to_two_owners_are_in_flight_together() {
    let starting = new_rendezvous();
    let stopping = new_rendezvous();
    let script = "function startup() meet_start() end\nfunction shutdown() meet_stop() end\n";
    let mut owners = Vec::new();
    let mut dirs = Vec::new();
    for name in ["split_a", "split_b"] {
        meet_functions(name, &[("meet_start", &starting), ("meet_stop", &stopping)]);
        let (owner, dir) = spawn(name, script);
        owners.push(owner);
        dirs.push(dir);
    }
    for owner in &mut owners {
        owner.wait_ready(BOUND).expect("ready");
    }
    // Both `startup()` calls wait for each other: neither completes unless both requests are in flight.
    for owner in &mut owners {
        owner.request_start().expect("the request is sent at once");
        assert_eq!(owner.state(), VmState::Starting);
    }
    for owner in &mut owners {
        owner
            .await_started(BOUND)
            .expect("both starts completed together");
        assert_eq!(owner.state(), VmState::Started);
    }
    for owner in &mut owners {
        owner.request_stop().expect("the request is sent at once");
        assert_eq!(owner.state(), VmState::Stopping);
    }
    for owner in &mut owners {
        owner
            .await_stopped(BOUND)
            .expect("both stops completed together");
        assert!(owner.is_finished());
        assert_eq!(owner.state(), VmState::Finished);
    }
}

#[test]
fn a_sibling_is_observed_even_after_the_other_owners_deadline_is_used_up() {
    with_spin("split_slow");
    let (mut slow, _slow_dir) = spawn(
        "split_slow",
        &format!(
            "function shutdown() log.info('slow shutdown') {} end\n",
            spin(500)
        ),
    );
    let (mut quick, _quick_dir) = spawn(
        "split_quick",
        "function shutdown() log.info('quick shutdown') end\n",
    );
    slow.wait_ready(BOUND).expect("ready");
    quick.wait_ready(BOUND).expect("ready");
    slow.request_stop().expect("sent");
    quick.request_stop().expect("sent");
    let begun = Instant::now();
    assert_eq!(
        slow.await_stopped(Duration::from_millis(100)),
        Err(VmError::Deadline {
            owner: "split_slow".to_owned()
        })
    );
    assert!(begun.elapsed() < Duration::from_millis(400));
    // The quick owner's thread has ended by now (waiting for it needs no join of its own).
    let give_up = Instant::now() + BOUND;
    while !quick.is_finished() {
        assert!(Instant::now() < give_up, "the quick owner never finished");
        thread::yield_now();
    }
    // No time left, yet a result and a finished thread that are already there are seen: one
    // non-waiting observation.
    quick
        .await_stopped(Duration::ZERO)
        .expect("observed with a zero deadline");
    assert_eq!(quick.state(), VmState::Finished);
    // The slow owner was abandoned and ends later, by itself.
    assert_eq!(slow.state(), VmState::Ending);
    assert!(slow.wait_finished(BOUND));
    assert_eq!(records("split_quick"), ["INFO quick shutdown"]);
    assert_eq!(
        records("split_slow"),
        ["INFO slow shutdown"],
        "the running shutdown() was not interrupted; the thread ended after it returned"
    );
}

#[test]
fn each_new_call_in_a_wrong_state_is_refused_and_sends_nothing() {
    let (mut owner, _dir) = spawn(
        "split_legal",
        "function startup() log.info('startup') end\nfunction shutdown() log.info('shutdown') end\n",
    );
    // Initialising.
    expect_state(
        owner.request_start(),
        "request_start",
        VmState::Initialising,
    );
    expect_state(
        owner.await_started(BOUND),
        "await_started",
        VmState::Initialising,
    );
    expect_state(owner.request_stop(), "request_stop", VmState::Initialising);
    expect_state(
        owner.await_stopped(BOUND),
        "await_stopped",
        VmState::Initialising,
    );
    owner.wait_ready(BOUND).expect("ready");
    // Ready.
    expect_state(owner.await_started(BOUND), "await_started", VmState::Ready);
    expect_state(owner.await_stopped(BOUND), "await_stopped", VmState::Ready);
    owner.request_start().expect("sent");
    // Starting: a second request, and every other call, is refused.
    expect_state(owner.request_start(), "request_start", VmState::Starting);
    expect_state(owner.start(BOUND), "start", VmState::Starting);
    expect_state(owner.request_stop(), "request_stop", VmState::Starting);
    expect_state(owner.stop(BOUND), "stop", VmState::Starting);
    expect_state(
        owner.await_stopped(BOUND),
        "await_stopped",
        VmState::Starting,
    );
    expect_state(owner.wait_ready(BOUND), "wait_ready", VmState::Starting);
    owner.await_started(BOUND).expect("started");
    // Started.
    expect_state(owner.request_start(), "request_start", VmState::Started);
    expect_state(
        owner.await_started(BOUND),
        "await_started",
        VmState::Started,
    );
    expect_state(
        owner.await_stopped(BOUND),
        "await_stopped",
        VmState::Started,
    );
    owner.request_stop().expect("sent");
    // Stopping.
    expect_state(owner.request_start(), "request_start", VmState::Stopping);
    expect_state(
        owner.await_started(BOUND),
        "await_started",
        VmState::Stopping,
    );
    expect_state(owner.request_stop(), "request_stop", VmState::Stopping);
    expect_state(owner.start(BOUND), "start", VmState::Stopping);
    expect_state(owner.stop(BOUND), "stop", VmState::Stopping);
    owner.await_stopped(BOUND).expect("stopped");
    // Finished.
    expect_state(owner.request_start(), "request_start", VmState::Finished);
    expect_state(
        owner.await_started(BOUND),
        "await_started",
        VmState::Finished,
    );
    expect_state(owner.request_stop(), "request_stop", VmState::Finished);
    expect_state(
        owner.await_stopped(BOUND),
        "await_stopped",
        VmState::Finished,
    );
    assert_eq!(
        records("split_legal"),
        ["INFO startup", "INFO shutdown"],
        "each ran once: no refused call reached the script"
    );
}

#[test]
fn start_and_stop_are_the_request_followed_by_the_await_with_the_same_results() {
    let (mut owner, _dir) = spawn(
        "split_whole",
        "function startup() log.info('up') end\nfunction shutdown() error('down failed') end\n",
    );
    owner.wait_ready(BOUND).expect("ready");
    owner.start(BOUND).expect("started");
    assert_eq!(owner.state(), VmState::Started);
    let error = owner.stop(BOUND).expect_err("shutdown fails");
    assert!(
        script_error(&error, "split_whole")
            .0
            .contains("down failed")
    );
    assert_eq!(owner.state(), VmState::Ending);
    assert!(owner.wait_finished(BOUND));
}

#[test]
fn a_missed_await_deadline_abandons_the_request_like_start_and_stop_do() {
    with_spin("split_abandon");
    let (mut owner, _dir) = spawn(
        "split_abandon",
        &format!(
            "function startup() {} end\nfunction shutdown() log.info('shutdown called') end\n",
            spin(400)
        ),
    );
    owner.wait_ready(BOUND).expect("ready");
    owner.request_start().expect("sent");
    assert_eq!(
        owner.await_started(Duration::from_millis(80)),
        Err(VmError::Deadline {
            owner: "split_abandon".to_owned()
        })
    );
    assert_eq!(owner.state(), VmState::Ending);
    expect_state(owner.request_stop(), "request_stop", VmState::Ending);
    assert!(
        owner.wait_finished(BOUND),
        "the thread ends by itself after the call returns"
    );
    assert!(
        records("split_abandon").is_empty(),
        "shutdown() was not called"
    );
}

/// Kills and reaps the child on every path.
pub(super) struct Reaper(pub(super) Child);

impl Drop for Reaper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Reads a pipe on a thread and sends what arrives.
pub(super) fn pump(mut pipe: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut chunk = [0_u8; 4096];
        while let Ok(read) = pipe.read(&mut chunk) {
            if read == 0 || tx.send(chunk[..read].to_vec()).is_err() {
                break;
            }
        }
    });
    rx
}

/// Reads from `pipe` until `wanted` is in what was read, within `within`.
pub(super) fn read_until(
    pipe: &Receiver<Vec<u8>>,
    seen: &mut Vec<u8>,
    wanted: &str,
    within: Duration,
) -> bool {
    let give_up = Instant::now() + within;
    while !String::from_utf8_lossy(seen).contains(wanted) {
        let left = give_up.saturating_duration_since(Instant::now());
        match pipe.recv_timeout(left) {
            Ok(bytes) => seen.extend_from_slice(&bytes),
            Err(_) => return false,
        }
    }
    true
}

/// Runs the child in `mode` with all three standard streams piped, and returns whether `wanted`
/// was readable from its stdout pipe after `stop` returned and while the child was still alive.
fn child_writes(mode: &str, wanted: &str) -> bool {
    let exe = std::env::current_exe().expect("the test binary");
    let mut child = Command::new(exe)
        .args([
            "--exact",
            "tests::stdout_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("CK_LUA_CHILD", mode)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the child starts");
    let stdout = pump(child.stdout.take().expect("piped stdout"));
    let stderr = pump(child.stderr.take().expect("piped stderr"));
    let mut stdin = child.stdin.take().expect("piped stdin");
    let mut reaper = Reaper(child);
    // The child says on its stderr that `stop` has returned.
    let mut signalled = Vec::new();
    assert!(
        read_until(&stderr, &mut signalled, "stopped", BOUND),
        "the child never signalled that stop returned: {}",
        String::from_utf8_lossy(&signalled)
    );
    assert!(
        reaper
            .0
            .try_wait()
            .expect("the child can be polled")
            .is_none(),
        "the child must still be alive when its stdout is read"
    );
    let mut seen = Vec::new();
    let arrived = read_until(&stdout, &mut seen, wanted, Duration::from_secs(5));
    // Only now does the child get its go-ahead and exit (which would flush C stdout anyway).
    let _ = stdin.write_all(b"go\n");
    drop(stdin);
    let give_up = Instant::now() + BOUND;
    while reaper
        .0
        .try_wait()
        .expect("the child can be polled")
        .is_none()
    {
        assert!(
            Instant::now() < give_up,
            "the child did not exit after the go-ahead"
        );
        thread::sleep(Duration::from_millis(5));
    }
    arrived
}

#[test]
fn standard_print_arrives_on_a_piped_stdout() {
    assert!(child_writes("print", "a\t1\n"));
}

#[test]
fn deterministic_print_writes_function_and_coroutine_type_names() {
    assert!(child_writes("deterministic_print", "function\tthread\n"));
}

#[test]
fn the_owner_flushes_buffered_stdout_before_it_finishes() {
    assert!(
        child_writes("flush", "fragment"),
        "buffered io.stdout:write output must reach the pipe while the child is alive"
    );
}

#[test]
fn the_owner_flush_survives_a_script_that_replaces_io() {
    assert!(
        child_writes("flush_io_nil", "fragment"),
        "the stream captured at creation is flushed even after `io = nil`"
    );
}
