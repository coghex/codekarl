//! `ck-lua` behaviour: the lifecycle, errors, panics, deadlines and abandonment, readiness already
//! reported, cancel, illegal calls, two owners in parallel, the host surface and stdout.
//!
//! Every wait has a deadline. Fixtures that could leave a thread running bound it (a script loop that
//! ends by the clock, or a child process that is killed and reaped). The hooks in `hooks.rs` hold the
//! owner thread at chosen points, so no test relies on a sleep to reach a state.

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use mlua::{Lua, UserData};

use crate::hooks::{self, Hooks, Point};
use crate::{ConfigValue, VmError, VmOwner, VmSettings, VmState};

/// The longest a test waits for something that must happen.
const BOUND: Duration = Duration::from_secs(10);

// ---------------------------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------------------------

/// A temporary directory for fixture scripts, removed when dropped.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "ck-lua-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&path).expect("a temporary directory");
        Self(path)
    }

    fn script(&self, source: &str) -> PathBuf {
        let path = self.0.join("entry.lua");
        std::fs::write(&path, source).expect("the fixture script");
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn empty_config() -> ConfigValue {
    ConfigValue::Table(BTreeMap::new())
}

/// Spawns an owner called `name` on `source`; the directory must outlive the owner's reads.
fn spawn_with(name: &str, source: &str, config: ConfigValue) -> (VmOwner, Dir) {
    // The capture logger must be installed before any script can call `log.*`.
    let _ = buffer();
    let dir = Dir::new();
    let entry = dir.script(source);
    let owner = VmOwner::spawn(VmSettings::new(name, entry, config)).expect("the thread starts");
    (owner, dir)
}

fn spawn(name: &str, source: &str) -> (VmOwner, Dir) {
    spawn_with(name, source, empty_config())
}

/// What the capture logger wrote.
fn buffer() -> &'static Arc<Mutex<Vec<u8>>> {
    static BUFFER: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();
    BUFFER.get_or_init(|| {
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let logger = ck_log::Logger::new(
            Box::new(Capture(Arc::clone(&buffer))),
            ck_log::Settings {
                filter: ck_log::Filter::new(ck_log::Level::Trace),
                timestamps: false,
                colour: false,
            },
        )
        .expect("the logger starts");
        ck_log::install(logger).expect("no other logger is installed in this test process");
        buffer
    })
}

struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The records written in category `lua.<name>`, as `LEVEL text`, after the logger has flushed.
fn records(name: &str) -> Vec<String> {
    let buffer = buffer();
    let logger = ck_log::installed().expect("the capture logger is installed");
    assert_eq!(
        logger.flush(BOUND),
        ck_log::FlushOutcome::Complete,
        "the capture logger flushes"
    );
    let text = String::from_utf8(
        buffer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone(),
    )
    .expect("log output is UTF-8");
    let marker = format!(" lua.{name}: ");
    text.lines()
        .filter_map(|line| {
            let (level, message) = line.split_once(&marker)?;
            Some(format!("{} {message}", level.trim()))
        })
        .collect()
}

/// A value that records when it is dropped, to show the Lua state was dropped.
struct Sentinel(Arc<AtomicBool>);

impl UserData for Sentinel {}

impl Drop for Sentinel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Puts a [`Sentinel`] into the state when it is created and returns the flag its drop sets.
fn track_state_drop(name: &str, extra: impl Fn(Point) + Send + Sync + 'static) -> Arc<AtomicBool> {
    let dropped = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&dropped);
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
                extra(point);
            }),
            install: None,
        },
    );
    dropped
}

/// A one-shot hold: `arrived` fires when the thread reaches `point`, and the thread then waits for
/// the release (at most [`BOUND`], so a broken test cannot hang it).
fn hold_at(name: &str, point: Point) -> (Receiver<()>, Sender<()>) {
    let (arrived_tx, arrived) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let state = Mutex::new((Some(arrived_tx), Some(release_rx)));
    hooks::register(
        name,
        Hooks {
            at: Box::new(move |at, _| {
                if at != point {
                    return;
                }
                let (tx, rx) = {
                    let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
                    (state.0.take(), state.1.take())
                };
                if let (Some(tx), Some(rx)) = (tx, rx) {
                    let _ = tx.send(());
                    let _ = rx.recv_timeout(BOUND);
                }
            }),
            install: None,
        },
    );
    (arrived, release)
}

/// Gives the owner a global `entered()` that signals the test and returns; and counts reports.
fn signal_on_entered(name: &str) -> (Receiver<()>, Arc<AtomicUsize>) {
    let (entered_tx, entered) = mpsc::channel();
    let entered_tx = Mutex::new(entered_tx);
    let reports = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&reports);
    hooks::register(
        name,
        Hooks {
            at: Box::new(move |point, _| {
                if point == Point::Reported {
                    counted.fetch_add(1, Ordering::SeqCst);
                }
            }),
            install: Some(Box::new(move |lua: &Lua| {
                let sender = entered_tx
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                let entered = lua.create_function(move |_, ()| {
                    let _ = sender.send(());
                    Ok(())
                })?;
                add_spin(lua)?;
                lua.globals().set("entered", entered)
            })),
        },
    );
    (entered, reports)
}

fn script_error(error: &VmError, owner: &str) -> (String, String) {
    match error {
        VmError::Script {
            owner: named,
            message,
            traceback,
        } => {
            assert_eq!(named, owner);
            (message.clone(), traceback.clone())
        }
        other => panic!("expected a script error, got {other:?}"),
    }
}

/// A script call that busy-waits for `ms` of wall-clock time (`os.clock` is process CPU time, which
/// parallel tests would make race ahead). The host function behind it ends by the clock, so the
/// fixture is bounded.
fn spin(ms: u64) -> String {
    format!("spin_ms({ms})")
}

/// Adds `spin_ms(n)` to the state.
fn add_spin(lua: &Lua) -> mlua::Result<()> {
    let spin = lua.create_function(|_, ms: u64| {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            std::hint::spin_loop();
        }
        Ok(())
    })?;
    lua.globals().set("spin_ms", spin)
}

/// Gives the owner `spin_ms(n)`.
fn with_spin(name: &str) {
    hooks::register(
        name,
        Hooks {
            at: Box::new(|_, _| {}),
            install: Some(Box::new(add_spin)),
        },
    );
}

/// Lets the owner reach the report, and waits until it has been sent.
fn reported(name: &str) -> Receiver<()> {
    let (reported_tx, reported) = mpsc::channel();
    let reported_tx = Mutex::new(reported_tx);
    hooks::register(
        name,
        Hooks {
            at: Box::new(move |point, _| {
                if point == Point::Reported {
                    let _ = reported_tx
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .send(());
                }
            }),
            install: None,
        },
    );
    reported
}

/// The child's side of the no-logger test: no logger is installed in this process (it runs only this
/// test), and a script logs values whose `__tostring` fails and has a side effect.
#[test]
fn no_logger_child() {
    if std::env::var("CK_LUA_NOLOGGER_CHILD").is_err() {
        return;
    }
    assert!(ck_log::installed().is_none(), "this process has no logger");
    let (mut owner, _dir) = spawn_without_logger(
        "nolog",
        "local ran = false\n\
         local trap = setmetatable({}, {__tostring = function() ran = true error('must not run') end})\n\
         log.error(trap) log.warn(trap) log.info(trap) log.debug(trap) log.trace(trap)\n\
         log.info(1.0)\n\
         if ran then error('__tostring ran with no logger installed') end\n\
         function startup() log.info(trap) if ran then error('ran in startup') end end\n\
         function shutdown() log.info(trap) end\n",
    );
    owner.wait_ready(BOUND).expect("ready: log.* did nothing");
    owner.start(BOUND).expect("started");
    owner.stop(BOUND).expect("stopped");
    println!("no-logger-ok");
}

/// Like [`spawn`], but without installing the capture logger.
fn spawn_without_logger(name: &str, source: &str) -> (VmOwner, Dir) {
    let dir = Dir::new();
    let entry = dir.script(source);
    let owner =
        VmOwner::spawn(VmSettings::new(name, entry, empty_config())).expect("the thread starts");
    (owner, dir)
}

/// The child's side of the stuck-owner tests. `startup()` runs a loop the hook cannot enter, and is
/// abandoned by a 300 ms deadline: the owner is not observed finished, the child reports, and the
/// parent kills it.
/// - `gc`: a table whose `__gc` loops forever, collected. Lua disables hooks in finalizers.
/// - `close`: a `__close` handler of a variable in the very frame the hook interrupts. `mlua` raises a
///   hook's error path clears the stack with `lua_settop` before `lua_error` (0 on its reserved-failure
///   path, 1 on its new-failure path), which closes that frame's own variables inside the hook, where
///   hooks are disabled. (A variable in an outer frame is closed during the unwind, hooks on.)
#[test]
fn limit_child() {
    let Ok(case) = std::env::var("CK_LUA_LIMIT_CHILD") else {
        return;
    };
    let startup = match case.as_str() {
        "gc" => {
            "function startup() local t = setmetatable({}, {__gc = function() entered() while true do end end}) t = nil collectgarbage() collectgarbage() end\n"
        }
        "close" => {
            "function startup() local x <close> = setmetatable({}, {__close = function() entered() while true do end end}) while true do end end\n"
        }
        other => panic!("unknown case {other}"),
    };
    let (_rig, entered) = rig("stuck");
    let (mut owner, _dir) = spawn("stuck", startup);
    owner.wait_ready(BOUND).expect("ready");
    let error = owner
        .start(Duration::from_millis(300))
        .expect_err("the loop never returns");
    // The handler was really entered (it signals before it loops), so the owner is stuck in it and not
    // somewhere else.
    entered
        .recv_timeout(BOUND)
        .expect("the finalizer or __close handler was entered");
    assert_eq!(
        error,
        VmError::Deadline {
            owner: "stuck".to_owned()
        }
    );
    assert!(
        !owner.wait_finished(Duration::from_millis(500)),
        "an owner stuck where hooks are off is not observed finished"
    );
    println!("limit-ok {case}");
}

// ---------------------------------------------------------------------------------------------
// 10. Stdout, in a child process
// ---------------------------------------------------------------------------------------------

/// The child's side of the stdout tests. The parent re-runs this test binary on exactly this test
/// with `CK_LUA_CHILD` set; without it the test does nothing.
#[test]
fn stdout_child() {
    let Ok(mode) = std::env::var("CK_LUA_CHILD") else {
        return;
    };
    if mode == "deterministic_print" {
        let dir = Dir::new();
        let entry = dir.script(
            "local callback = function() end\nlocal thread = coroutine.create(function() end)\nprint(callback, thread)\n",
        );
        let mut settings = VmSettings::new("child", entry, empty_config());
        settings.profile = crate::Profile::Deterministic;
        let mut owner = VmOwner::spawn(settings).expect("the thread starts");
        owner
            .wait_ready(BOUND)
            .expect("the deterministic entry runs");
        owner.start(BOUND).expect("started");
        owner.stop(BOUND).expect("stopped");
        eprintln!("stopped");
        let mut go = String::new();
        let _ = io::stdin().read_line(&mut go);
        return;
    }
    let script = match mode.as_str() {
        "print" => "print('a', 1)",
        "flush" => "io.stdout:setvbuf('full')\nio.stdout:write('fragment')\n",
        "flush_io_nil" => "io.stdout:setvbuf('full')\nio.stdout:write('fragment')\nio = nil\n",
        other => panic!("unknown child mode {other}"),
    };
    let (mut owner, _dir) = spawn("child", script);
    owner.wait_ready(BOUND).expect("ready");
    owner.start(BOUND).expect("started");
    owner.stop(BOUND).expect("stopped");
    // Tell the parent on the separate pipe, then stay alive until it has read the stdout pipe.
    eprintln!("stopped");
    let mut go = String::new();
    let _ = io::stdin().read_line(&mut go);
}

mod cancellation;
mod config_and_logging;
mod lifecycle;
mod requests_and_stdout;

use self::cancellation::{cancel_on_entry, rig};
use self::lifecycle::{Rendezvous, expect_state};
use self::requests_and_stdout::{Reaper, pump, read_until};

#[path = "tests_calls.rs"]
mod calls;
#[path = "tests_profile.rs"]
mod profile;

#[path = "tests_modules.rs"]
mod modules;
