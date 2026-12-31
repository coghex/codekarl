//! Logger behaviour: lossless admission with back-pressure, `log_within`, `try_log`, a stalled or
//! failing sink, flush accounting and loss.
//!
//! Every test that blocks something does so through the logger's private rendezvous hooks
//! ([`Probe`]) or the sink's own entry counters, never a sleep or a snapshot of a flag, and releases
//! or detaches everything it blocked before it ends.

use std::collections::HashSet;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::*;

mod admission_and_deadlines;
mod await_errors;
mod basics_and_flush;
mod reserve_publication;
mod sink_panics;

const LOGGER_SOURCE: &str = include_str!("../logger.rs");
const SHARED_SOURCE: &str = include_str!("shared.rs");

/// The longest any test waits for something that must happen.
const BOUND: Duration = Duration::from_secs(5);
/// The longest a deliberately blocked sink write waits before giving up on its test.
const SINK_PATIENCE: Duration = Duration::from_secs(30);

fn settings() -> Settings {
    Settings {
        filter: Filter::new(Level::Trace),
        timestamps: false,
        colour: false,
    }
}

/// What a `flush` of the test sink does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FlushMode {
    Succeed,
    Fail,
    /// Block until the mode changes.
    Hold,
}

/// How often a panic payload whose `Drop` panics was dropped, and the thread of each drop.
type BombCounts = (Arc<AtomicUsize>, Arc<Mutex<Vec<thread::ThreadId>>>);

struct SinkState {
    output: Vec<u8>,
    flushes: usize,
    flush_mode: FlushMode,
    /// Writes that may complete; a write beyond this blocks until it is raised.
    allowed: usize,
    /// A write that is released fails with `BrokenPipe` instead of completing.
    fail_writes: bool,
    /// A write that is released panics instead of completing.
    panic_writes: bool,
    /// A write that panics does so with a payload whose `Drop` panics: counted in `.0`, with the thread
    /// of each drop listed in `.1`.
    bomb: Option<BombCounts>,
    completed: usize,
    started: usize,
}

/// A sink that records its output and can hold writes back: a write completes only while fewer than
/// `allowed` writes have completed.
#[derive(Clone)]
struct TestSink(Arc<(Mutex<SinkState>, Condvar)>);

impl TestSink {
    fn new() -> Self {
        Self(Arc::new((
            Mutex::new(SinkState {
                output: Vec::new(),
                flushes: 0,
                flush_mode: FlushMode::Succeed,
                allowed: usize::MAX,
                fail_writes: false,
                panic_writes: false,
                bomb: None,
                completed: 0,
                started: 0,
            }),
            Condvar::new(),
        )))
    }

    fn allow(&self, writes: usize) {
        let (state, changed) = &*self.0;
        state.lock().expect("must be Ok or Some").allowed = writes;
        changed.notify_all();
    }

    fn set_flush_mode(&self, mode: FlushMode) {
        let (state, changed) = &*self.0;
        state.lock().expect("must be Ok or Some").flush_mode = mode;
        changed.notify_all();
    }

    /// How many times the sink's `flush` has been entered.
    fn flushes(&self) -> usize {
        self.0.0.lock().expect("must be Ok or Some").flushes
    }

    fn output(&self) -> String {
        String::from_utf8(self.0.0.lock().expect("must be Ok or Some").output.clone())
            .expect("must be Ok or Some")
    }

    /// Makes every write fail with `BrokenPipe`, including a blocked one, and releases it.
    fn fail_writes(&self) {
        let (state, changed) = &*self.0;
        let mut state = state.lock().expect("must be Ok or Some");
        state.fail_writes = true;
        state.allowed = usize::MAX;
        changed.notify_all();
    }

    /// Makes every write panic, including a blocked one, and releases it.
    fn panic_writes(&self) {
        let (state, changed) = &*self.0;
        let mut state = state.lock().expect("must be Ok or Some");
        state.panic_writes = true;
        state.allowed = usize::MAX;
        changed.notify_all();
    }

    /// Makes every write panic with a payload whose `Drop` panics, including a blocked one, and releases
    /// it. Returns the count of that payload's drops and the thread of each.
    fn panic_writes_with_a_bomb(&self) -> BombCounts {
        let drops = Arc::new(AtomicUsize::new(0));
        let threads = Arc::new(Mutex::new(Vec::new()));
        self.0.0.lock().expect("must be Ok or Some").bomb =
            Some((Arc::clone(&drops), Arc::clone(&threads)));
        self.panic_writes();
        (drops, threads)
    }

    /// Waits (bounded) until at least `writes` writes have begun.
    fn wait_started(&self, writes: usize) {
        let (state, changed) = &*self.0;
        let give_up = Instant::now() + BOUND;
        let mut state = state.lock().expect("must be Ok or Some");
        while state.started < writes {
            let left = give_up.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "the sink never began write {writes}");
            state = changed
                .wait_timeout(state, left)
                .expect("must be Ok or Some")
                .0;
        }
    }

    fn started(&self) -> usize {
        self.0.0.lock().expect("must be Ok or Some").started
    }

    fn boxed(&self) -> Box<dyn Write + Send> {
        Box::new(self.clone())
    }
}

impl Write for TestSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let (state, changed) = &*self.0;
        let mut state = state.lock().expect("must be Ok or Some");
        state.started += 1;
        changed.notify_all();
        let give_up = Instant::now() + SINK_PATIENCE;
        while state.completed >= state.allowed && Instant::now() < give_up {
            state = changed
                .wait_timeout(state, Duration::from_millis(20))
                .expect("must be Ok or Some")
                .0;
        }
        if state.fail_writes {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        if state.panic_writes {
            // Unlock first: a panic with the lock held would poison it for the test's own reads.
            let bomb = state.bomb.take();
            drop(state);
            if let Some((drops, threads)) = bomb {
                std::panic::panic_any(unwind::Bomb::new(&drops, &threads));
            }
            panic!("the test sink panics in write");
        }
        state.output.extend_from_slice(buf);
        state.completed += 1;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let (state, changed) = &*self.0;
        let mut state = state.lock().expect("must be Ok or Some");
        state.flushes += 1;
        changed.notify_all();
        let give_up = Instant::now() + SINK_PATIENCE;
        while state.flush_mode == FlushMode::Hold && Instant::now() < give_up {
            state = changed
                .wait_timeout(state, Duration::from_millis(20))
                .expect("must be Ok or Some")
                .0;
        }
        if state.flush_mode == FlushMode::Fail {
            Err(io::ErrorKind::BrokenPipe.into())
        } else {
            Ok(())
        }
    }
}

/// A sink whose write (or flush) fails.
struct FailingSink {
    write: bool,
}

impl Write for FailingSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.write {
            Err(io::ErrorKind::BrokenPipe.into())
        } else {
            Ok(buf.len())
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.write {
            Ok(())
        } else {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }
}

fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let give_up = Instant::now() + BOUND;
    while !ready() {
        assert!(Instant::now() < give_up, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

/// The total of every `<n> record(s) dropped` report written so far.
fn reported_drops(sink: &TestSink) -> u64 {
    sink.output()
        .lines()
        .filter_map(|line| {
            line.strip_prefix("WARN  log: ")?
                .strip_suffix(" record(s) dropped")?
                .parse::<u64>()
                .ok()
        })
        .sum()
}

fn logger(sink: &TestSink, capacity: usize) -> Logger {
    Logger::with_capacity(sink.boxed(), settings(), capacity).expect("must be Ok or Some")
}

// ---------------------------------------------------------------------------------------------
// CK-47: lossless admission with back-pressure, `log_within` and `try_log`.
// ---------------------------------------------------------------------------------------------

/// Releases a held sink when dropped, so that a failing test never leaves a thread blocked.
struct Release(TestSink);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.allow(usize::MAX);
        self.0.set_flush_mode(FlushMode::Succeed);
    }
}

/// Lets every emitter waiting for space go when dropped (they drop their record), so that a failing
/// test or a broken wake-up ends with an assertion instead of a hang.
struct WakeWaiters<'a>(&'a Logger);

impl Drop for WakeWaiters<'_> {
    fn drop(&mut self) {
        self.0.rescue_waiters();
    }
}

/// Waits (bounded) for the first probe event `wanted` accepts, skipping the others.
fn next_probe(probes: &mpsc::Receiver<Probe>, wanted: impl Fn(Probe) -> bool) -> Probe {
    let give_up = Instant::now() + BOUND;
    loop {
        let left = give_up.saturating_duration_since(Instant::now());
        match probes.recv_timeout(left) {
            Ok(probe) if wanted(probe) => return probe,
            Ok(_) => {}
            Err(error) => panic!("the awaited rendezvous never happened: {error}"),
        }
    }
}

fn is_space_wait(probe: Probe) -> bool {
    matches!(probe, Probe::SpaceWait(_))
}

/// Waits (bounded) until `count` different threads are waiting for space.
fn wait_for_space_waiters(probes: &mpsc::Receiver<Probe>, count: usize) {
    let mut waiting = HashSet::new();
    while waiting.len() < count {
        if let Probe::SpaceWait(thread) = next_probe(probes, is_space_wait) {
            waiting.insert(thread);
        }
    }
}

/// A logger of capacity `capacity` whose sink holds its first write: record `r0` is in the writer's
/// hands and `capacity` more fill the queue, so the queue is full and nothing drains. Returns the
/// guard that releases the sink.
fn stalled_and_full(sink: &TestSink, logger: &Logger, capacity: usize) -> Release {
    let release = Release(sink.clone());
    logger.log(Level::Info, "test", "r0");
    sink.wait_started(1);
    for number in 1..=capacity {
        logger.log(Level::Info, "test", format_args!("r{number}"));
    }
    release
}

/// A deadline `delta` from now.
fn ahead(delta: Duration) -> Instant {
    Instant::now() + delta
}

// ---------------------------------------------------------------------------------------------
// CK-52: error records are reserved, delivered by sequence number, and awaited.
// ---------------------------------------------------------------------------------------------

/// A deadline that has already passed.
fn expired() -> Instant {
    Instant::now()
        .checked_sub(Duration::from_millis(5))
        .expect("the clock has run for more than 5 ms")
}

fn error(logger: &Logger, text: &str, deadline: Instant) -> Admission {
    logger.log_within(Level::Error, "test", text, deadline)
}

/// Admits an error to the reserve: the queue lock is taken, so the one normal attempt of an expired
/// deadline fails and the record falls back. The call runs on a bounded worker while this thread keeps
/// the guard, so a regression that waited for the lock fails the test instead of hanging it: the
/// assertion's unwinding drops the guard, which lets the detached worker finish.
fn reserve_error(logger: &Arc<Logger>, text: &str) -> Admission {
    let held = logger.hold_queue();
    let worker = Arc::clone(logger);
    let text = text.to_owned();
    let admission = bounded("an error call while the queue lock is held", move || {
        error(&worker, &text, expired())
    });
    drop(held);
    admission
}

/// The sink's output lines.
fn lines(sink: &TestSink) -> Vec<String> {
    sink.output().lines().map(str::to_owned).collect()
}

/// Runs `body` on a thread and returns its result, failing the test (instead of hanging it) if it does
/// not finish within [`BOUND`]. The thread is detached on failure; the caller's guards release it.
fn bounded<T: Send + 'static>(what: &str, body: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, finished) = mpsc::channel();
    thread::spawn(move || {
        let _ = done.send(body());
    });
    finished
        .recv_timeout(BOUND)
        .unwrap_or_else(|_| panic!("{what} did not finish within {BOUND:?}"))
}

/// Sets up a logger whose writer is blocked in the first write of `r0`, and returns the pieces.
fn stalled_in_r0(capacity: usize) -> (TestSink, Arc<Logger>, Release) {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = Arc::new(logger(&sink, capacity));
    let release = Release(sink.clone());
    logger.log(Level::Info, "test", "r0");
    sink.wait_started(1);
    (sink, logger, release)
}
