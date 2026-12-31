//! CK-59: non-abandoning polls, host extensions, posted callback calls and the report wake.
//!
//! Every wait is bounded. A fixture that blocks a callback releases it when its `Probe` drops, so a
//! failed assertion cannot leave a worker waiting longer than `BOUND`; owners cancel when dropped.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use mlua::{Lua, LuaOptions, StdLib};

use super::{
    BOUND, Dir, Hooks, Point, hooks, records, reported, script_error, spawn, track_state_drop,
};
use crate::runner::Wake;
use crate::{
    CallOutcome, CallResult, ConfigValue, Extension, HostFunction, Progress, VmError, VmOwner,
    VmSettings, VmState,
};

// ---------------------------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------------------------

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn host(
    function: impl Fn(&[Option<ConfigValue>]) -> Result<Vec<ConfigValue>, String>
    + Send
    + Sync
    + 'static,
) -> HostFunction {
    Arc::new(function)
}

#[derive(Default)]
struct ExitHoldState {
    entered: bool,
    released: bool,
}

struct ExitHold(Arc<(Mutex<ExitHoldState>, std::sync::Condvar)>);

impl Drop for ExitHold {
    fn drop(&mut self) {
        let (state, changed) = &*self.0;
        let mut state = lock(state);
        state.entered = true;
        changed.notify_all();
        while !state.released {
            state = changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

thread_local! {
    static EXIT_HOLD: RefCell<Option<ExitHold>> = const { RefCell::new(None) };
}

fn exit_hold_extension(gate: Arc<(Mutex<ExitHoldState>, std::sync::Condvar)>) -> Extension {
    Extension::new("hold").function(
        "mark",
        host(move |_| {
            EXIT_HOLD.with(|slot| *slot.borrow_mut() = Some(ExitHold(Arc::clone(&gate))));
            Ok(Vec::new())
        }),
    )
}

#[test]
fn exit_watch_signals_without_taking_the_owner_handle_lock() {
    let (mut owner, _dir) = spawn("exit_watch_lock", "");
    owner.wait_ready(BOUND).expect("ready");
    owner.request_stop().expect("stop requested");
    let watch = owner.exit_watch();
    let observed = watch.clone();
    let shared = Arc::new(Mutex::new(owner));
    let held = lock(&shared);
    let (sent, received) = mpsc::channel();
    let waiter = thread::spawn(move || {
        let _ = sent.send(watch.wait(BOUND));
    });
    assert_eq!(received.recv_timeout(BOUND), Ok(true));
    drop(held);
    waiter.join().expect("watch waiter returns");
    assert!(lock(&shared).wait_finished(Duration::ZERO));
    assert!(
        observed.wait(Duration::ZERO),
        "zero duration observes a set signal"
    );
}

#[test]
fn wait_finished_deadline_does_not_join_a_held_later_tls_destructor() {
    let gate = Arc::new((
        Mutex::new(ExitHoldState::default()),
        std::sync::Condvar::new(),
    ));
    let dir = Dir::new();
    let mut settings = VmSettings::new(
        "held_exit_tls",
        dir.script("hold.mark()"),
        super::empty_config(),
    );
    settings
        .extensions
        .push(exit_hold_extension(Arc::clone(&gate)));
    let mut owner = VmOwner::spawn(settings).expect("the thread starts");
    owner.wait_ready(BOUND).expect("the extension ran");
    owner.request_stop().expect("stop requested");
    assert_eq!(
        owner.poll_stopped(BOUND).expect("stop report"),
        Progress::Done
    );

    let (state, changed) = &*gate;
    let state = lock(state);
    let (mut state, timeout) = changed
        .wait_timeout_while(state, BOUND, |state| !state.entered)
        .unwrap_or_else(PoisonError::into_inner);
    assert!(
        state.entered && !timeout.timed_out(),
        "the TLS destructor enters"
    );
    assert!(!owner.wait_finished(Duration::from_millis(20)));
    state.released = true;
    changed.notify_all();
    drop(state);
    assert!(owner.wait_finished(BOUND));
}

/// Holds the owner thread at each of `points` (every time it reaches one) until the test releases it,
/// at most `BOUND` per hold. `arrived` says which point the thread is at.
fn hold_points(name: &str, points: &'static [Point]) -> (Receiver<Point>, Sender<()>) {
    let (arrived_tx, arrived) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let state = Mutex::new((arrived_tx, release_rx));
    hooks::register(
        name,
        Hooks {
            at: Box::new(move |at, _| {
                if points.contains(&at) {
                    let state = lock(&state);
                    let _ = state.0.send(at);
                    let _ = state.1.recv_timeout(BOUND);
                }
            }),
            install: None,
        },
    );
    (arrived, release)
}

/// Spawns an owner on `source` with settings adjusted by `adjust`.
fn spawn_with_settings(
    name: &str,
    source: &str,
    adjust: impl FnOnce(&mut VmSettings),
) -> (VmOwner, Dir) {
    let _ = super::buffer();
    let dir = Dir::new();
    let entry = dir.script(source);
    let mut settings = VmSettings::new(name, entry, super::empty_config());
    adjust(&mut settings);
    (VmOwner::spawn(settings).expect("the thread starts"), dir)
}

/// What the host functions of the `ext` table record, and the gates they wait on.
struct Probe {
    /// `ext.count()` calls.
    calls: Arc<AtomicUsize>,
    /// The arguments of every `ext.record(...)` call.
    seen: Arc<Mutex<Vec<Vec<Option<ConfigValue>>>>>,
    /// The names passed to `ext.mark(name)`.
    marks: Arc<Mutex<Vec<String>>>,
    /// Lets `ext.block()` return (once per send).
    release: Sender<()>,
    /// Signalled by `ext.entered()`.
    entered: Receiver<()>,
    gate: Arc<Mutex<Receiver<()>>>,
    entered_tx: Arc<Mutex<Sender<()>>>,
}

impl Drop for Probe {
    fn drop(&mut self) {
        for _ in 0..16 {
            let _ = self.release.send(());
        }
    }
}

/// The callback names `kit` has a setter `ext.on_<name>` for.
const CALLBACKS: [&str; 12] = [
    "add", "echo", "fail", "forever", "blocker", "shape", "touch", "touched", "boom", "wrap",
    "invalid", "note",
];

impl Probe {
    fn new() -> Self {
        let (release, gate) = mpsc::channel();
        let (entered_tx, entered) = mpsc::channel();
        Self {
            calls: Arc::new(AtomicUsize::new(0)),
            seen: Arc::new(Mutex::new(Vec::new())),
            marks: Arc::new(Mutex::new(Vec::new())),
            release,
            entered,
            gate: Arc::new(Mutex::new(gate)),
            entered_tx: Arc::new(Mutex::new(entered_tx)),
        }
    }

    fn marks(&self) -> Vec<String> {
        lock(&self.marks).clone()
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    /// The extension `ext`: host functions `record`, `count`, `mark`, `boom`, `boom_text`, `fail`,
    /// `pair`, `sum`, `block`, `entered` and `spin`, and a setter `on_<name>` for each of `CALLBACKS`.
    fn kit(&self) -> Extension {
        let seen = Arc::clone(&self.seen);
        let calls = Arc::clone(&self.calls);
        let marks = Arc::clone(&self.marks);
        let gate = Arc::clone(&self.gate);
        let entered = Arc::clone(&self.entered_tx);
        let mut extension = Extension::new("ext")
            .function(
                "record",
                host(move |args| {
                    lock(&seen).push(args.to_vec());
                    Ok(Vec::new())
                }),
            )
            .function(
                "count",
                host(move |_| {
                    let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
                    Ok(vec![ConfigValue::Integer(i64::try_from(n).expect("small"))])
                }),
            )
            .function(
                "mark",
                host(move |args| {
                    if let Some(Some(ConfigValue::String(name))) = args.first() {
                        lock(&marks).push(name.clone());
                    }
                    Ok(Vec::new())
                }),
            )
            .function("boom", host(|_| panic!("boom msg")))
            .function(
                "boom_text",
                host(|_| std::panic::panic_any(String::from("owned boom msg"))),
            )
            .function("fail", host(|_| Err("the host said no".to_owned())))
            .function(
                "pair",
                host(|_| {
                    Ok(vec![
                        ConfigValue::Integer(1),
                        ConfigValue::String("two".to_owned()),
                        ConfigValue::Table(
                            [(
                                "k".to_owned(),
                                ConfigValue::Array(vec![ConfigValue::Bool(true)]),
                            )]
                            .into(),
                        ),
                    ])
                }),
            )
            .function(
                "sum",
                host(|args| match args {
                    [Some(ConfigValue::Integer(a)), Some(ConfigValue::Integer(b))] => {
                        Ok(vec![ConfigValue::Integer(a + b)])
                    }
                    other => Err(format!("sum wants two integers, got {other:?}")),
                }),
            )
            .function(
                "block",
                host(move |_| {
                    let _ = lock(&gate).recv_timeout(BOUND);
                    Ok(Vec::new())
                }),
            )
            .function(
                "entered",
                host(move |_| {
                    let _ = lock(&entered).send(());
                    Ok(Vec::new())
                }),
            )
            .function(
                "spin",
                host(|args| {
                    let Some(Some(ConfigValue::Integer(ms))) = args.first() else {
                        return Err("spin wants milliseconds".to_owned());
                    };
                    let end =
                        Instant::now() + Duration::from_millis(u64::try_from(*ms).unwrap_or(0));
                    while Instant::now() < end {
                        std::hint::spin_loop();
                    }
                    Ok(Vec::new())
                }),
            );
        for name in CALLBACKS {
            extension = extension.callback(&format!("on_{name}"), name);
        }
        extension
    }

    /// Spawns an owner with the kit, `limit` calls in flight and the optional wake.
    fn spawn(&self, name: &str, source: &str, limit: usize, wake: Option<Wake>) -> (VmOwner, Dir) {
        let extension = self.kit();
        spawn_with_settings(name, source, move |settings| {
            settings.extensions = vec![extension];
            settings.call_limit = limit;
            settings.on_report = wake;
        })
    }

    /// An owner brought to Started.
    fn started(&self, name: &str, source: &str, limit: usize) -> (VmOwner, Dir) {
        let (mut owner, dir) = self.spawn(name, source, limit, None);
        owner.wait_ready(BOUND).expect("ready");
        owner.start(BOUND).expect("started");
        (owner, dir)
    }
}

/// The next result, waiting at most `BOUND` (`take_result` itself never waits).
fn next_result(owner: &mut VmOwner) -> CallResult {
    let end = Instant::now() + BOUND;
    loop {
        if let Some(result) = owner.take_result() {
            return result;
        }
        assert!(Instant::now() < end, "no call result arrived");
        thread::sleep(Duration::from_millis(1));
    }
}

fn returned(result: &CallResult) -> &[Option<ConfigValue>] {
    match &result.outcome {
        CallOutcome::Returned(values) => values,
        other => panic!("expected a returned value, got {other:?}"),
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "it builds the expected `Option` element of a returned value list"
)]
fn int(value: i64) -> Option<ConfigValue> {
    Some(ConfigValue::Integer(value))
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "it builds the expected `Option` element of a returned value list"
)]
fn text(value: &str) -> Option<ConfigValue> {
    Some(ConfigValue::String(value.to_owned()))
}

/// Polls `poll` in 10 ms slices until it is no longer `Pending`; returns how many slices were pending.
fn poll_until_done(
    owner: &mut VmOwner,
    mut poll: impl FnMut(&mut VmOwner) -> Result<Progress, VmError>,
) -> Result<usize, VmError> {
    let end = Instant::now() + BOUND;
    let mut pending = 0;
    loop {
        match poll(owner)? {
            Progress::Done => return Ok(pending),
            Progress::Pending => pending += 1,
        }
        assert!(Instant::now() < end, "the poll never completed");
    }
}

fn poll_ready(owner: &mut VmOwner) -> Result<Progress, VmError> {
    owner.poll_ready(Duration::from_millis(10))
}

fn poll_started(owner: &mut VmOwner) -> Result<Progress, VmError> {
    owner.poll_started(Duration::from_millis(10))
}

// ---------------------------------------------------------------------------------------------
// 3. Posted calls
// ---------------------------------------------------------------------------------------------

fn state_refused(result: Result<crate::CallId, VmError>, state: VmState) {
    match result {
        Err(VmError::State {
            call: "post",
            state: at,
            ..
        }) => assert_eq!(at, state),
        other => panic!("expected a state error in {state}, got {other:?}"),
    }
}

/// Waits (bounded) until the owner's thread has ended, without observing it through the handle's
/// `wait_finished`, so the handle stays Started.
fn wait_thread_ended(owner: &VmOwner) {
    let end = Instant::now() + BOUND;
    while !owner.is_finished() {
        assert!(Instant::now() < end, "the owner thread never ended");
        thread::sleep(Duration::from_millis(1));
    }
}

/// Counts report wakes and records the thread each ran on.
struct Wakes {
    count: Arc<AtomicUsize>,
    threads: Arc<Mutex<Vec<ThreadId>>>,
}

impl Wakes {
    fn new() -> Self {
        Self {
            count: Arc::new(AtomicUsize::new(0)),
            threads: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn wake(&self) -> Wake {
        let count = Arc::clone(&self.count);
        let threads = Arc::clone(&self.threads);
        Arc::new(move || {
            lock(&threads).push(thread::current().id());
            count.fetch_add(1, Ordering::SeqCst);
        })
    }

    fn count(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }

    fn wait_for(&self, wanted: usize) {
        let end = Instant::now() + BOUND;
        while self.count() < wanted {
            assert!(
                Instant::now() < end,
                "only {} of {wanted} wakes happened",
                self.count()
            );
            thread::sleep(Duration::from_millis(1));
        }
    }
}

#[path = "tests_calls/extensions.rs"]
mod extensions;
#[path = "tests_calls/isolation_and_teardown.rs"]
mod isolation_and_teardown;
#[path = "tests_calls/polling.rs"]
mod polling;
#[path = "tests_calls/posting_and_wakes.rs"]
mod posting_and_wakes;

#[path = "tests_failure.rs"]
mod failure;

#[path = "tests_tables.rs"]
mod tables;

#[path = "tests_payload.rs"]
mod payload;

#[path = "tests_completion.rs"]
mod completion;

#[path = "tests_observer.rs"]
mod observer;
