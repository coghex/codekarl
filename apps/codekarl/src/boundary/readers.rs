use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::failure_paths::{FakeProcess, shared_text};
use super::supervisor::{self, Supervised};

// Readers: ownership and actual completion on every path (review 2 B2)
// ---------------------------------------------------------------------------------------------

/// A flag a test opens; whatever waits on it does so with a bound, so a bug fails a test, not hangs it.
#[derive(Clone, Default)]
pub(super) struct Gate(Arc<AtomicBool>);

impl Gate {
    pub(super) fn open(&self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub(super) fn wait(&self) {
        let give_up = std::time::Instant::now() + Duration::from_secs(30);
        while !self.0.load(std::sync::atomic::Ordering::SeqCst)
            && std::time::Instant::now() < give_up
        {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// Opens its gate when dropped, so a failing test never leaves a reader blocked.
pub(super) struct OpenOnDrop(pub(super) Gate);

impl Drop for OpenOnDrop {
    fn drop(&mut self) {
        self.0.open();
    }
}

/// A stream whose read blocks until the gate opens, then ends.
pub(super) struct GatedRead(pub(super) Gate);

impl std::io::Read for GatedRead {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        self.0.wait();
        Ok(0)
    }
}

/// A stream that ends at once, and whose destructor blocks until the gate opens.
pub(super) struct EofThenSlowDrop(Gate);

impl std::io::Read for EofThenSlowDrop {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Ok(0)
    }
}

impl Drop for EofThenSlowDrop {
    fn drop(&mut self) {
        self.0.wait();
    }
}

/// Finishes the readers the leak registry holds for `label` within `grace`; the ones that ended leave it.
pub(super) fn drain_leaked(label: &str, grace: Duration) -> Result<(), String> {
    let give_up = std::time::Instant::now() + grace;
    let mine: Vec<_> = {
        let mut registry = supervisor::LEAKED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (mine, rest): (Vec<_>, Vec<_>) =
            registry.drain(..).partition(|(owner, _)| owner == label);
        *registry = rest;
        mine
    };
    let mut problems = Vec::new();
    let mut still = Vec::new();
    for (owner, mut reader) in mine {
        if let Err(problem) =
            reader.finish(give_up.saturating_duration_since(std::time::Instant::now()))
        {
            problems.push(problem);
            if reader.is_running() {
                still.push((owner, reader));
            }
        }
    }
    supervisor::LEAKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .extend(still);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

/// How many readers the registry holds for `label`.
pub(super) fn leaked(label: &str) -> usize {
    supervisor::LEAKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter(|(owner, _)| owner == label)
        .count()
}

/// A supervisor over a fake process and one gated reader, with short graces.
fn gated(process: FakeProcess, deadline: Duration) -> (Supervised<FakeProcess>, Gate) {
    let gate = Gate::default();
    let text = shared_text();
    let reader =
        supervisor::Reader::spawn(GatedRead(gate.clone()), Arc::clone(&text)).expect("a reader");
    let mut supervised = Supervised::from_parts(process, vec![reader], text, deadline);
    supervised.pipe_grace = Duration::from_millis(100);
    supervised.reap_budget = Duration::from_secs(1);
    (supervised, gate)
}

/// The registry holds this test's reader, and it can be finished once the gate opens.
pub(super) fn assert_kept_then_released(label: &str, gate: &Gate) {
    assert_eq!(
        leaked(label),
        1,
        "the reader is owned by the registry, not dropped"
    );
    assert!(
        drain_leaked(label, Duration::from_millis(50)).is_err(),
        "still blocked"
    );
    assert_eq!(leaked(label), 1, "and still owned");
    gate.open();
    drain_leaked(label, Duration::from_secs(5)).expect("it ended and was joined");
    assert_eq!(leaked(label), 0);
}

#[test]
fn a_reader_still_blocked_when_the_supervisor_is_dropped_is_reported_and_kept_not_detached() {
    let process = FakeProcess::new();
    let killed = Arc::clone(&process.killed);
    let (supervised, gate) = gated(process, Duration::from_secs(10));
    let _open = OpenOnDrop(gate.clone());
    let label = supervised.label.clone();
    let started = std::time::Instant::now();
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || drop(supervised)))
        .expect_err("the drop reports the reader that did not end");
    let message = payload
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_default();
    assert!(message.contains("did not exit within"), "{message}");
    assert!(message.contains("leak registry"), "{message}");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
    assert!(killed.load(std::sync::atomic::Ordering::SeqCst));
    assert_kept_then_released(&label, &gate);
}

#[test]
fn a_reader_at_eof_that_is_still_dropping_its_stream_has_not_ended() {
    let gate = Gate::default();
    let _open = OpenOnDrop(gate.clone());
    let mut reader =
        supervisor::Reader::spawn(EofThenSlowDrop(gate.clone()), shared_text()).expect("a reader");
    // The read ended at once; only the stream's destructor is held.
    std::thread::sleep(Duration::from_millis(100));
    let started = std::time::Instant::now();
    let error = reader
        .finish(Duration::from_millis(20))
        .expect_err("EOF is not the end: the stream is still being dropped");
    assert!(error.contains("did not exit within"), "{error}");
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "{:?}",
        started.elapsed()
    );
    assert!(reader.is_running(), "and the reader is still owned");
    gate.open();
    reader.finish(Duration::from_secs(5)).expect("now it ended");
    assert!(!reader.is_running());
}

#[test]
fn a_partial_spawn_failure_cleans_up_the_readers_already_started_and_the_process() {
    let gate = Gate::default();
    let _open = OpenOnDrop(gate.clone());
    let process = FakeProcess::new();
    let killed = Arc::clone(&process.killed);
    let calls = std::cell::Cell::new(0);
    let label = std::thread::current()
        .name()
        .unwrap_or("unnamed")
        .to_owned();
    let streams: Vec<Box<dyn std::io::Read + Send>> = vec![
        Box::new(GatedRead(gate.clone())),
        Box::new(GatedRead(gate.clone())),
    ];
    let result = Supervised::adopt(
        process,
        streams,
        Duration::from_secs(10),
        (Duration::from_millis(100), Duration::from_secs(1)),
        |stream, text| {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                supervisor::Reader::spawn(stream, text)
            } else {
                Err(std::io::Error::other("no threads left"))
            }
        },
    );
    let error = result.err().expect("the second reader cannot start");
    assert!(
        error.contains("a reader thread did not start: no threads left"),
        "{error}"
    );
    assert!(
        error.contains("leak registry"),
        "the first reader is accounted: {error}"
    );
    assert!(
        killed.load(std::sync::atomic::Ordering::SeqCst),
        "and the process was killed"
    );
    assert_kept_then_released(&label, &gate);
}

#[test]
fn a_pipe_timeout_in_finish_reports_the_reader_and_keeps_it() {
    let mut process = FakeProcess::new();
    process.exited = true;
    let (supervised, gate) = gated(process, Duration::from_secs(10));
    let _open = OpenOnDrop(gate.clone());
    let label = supervised.label.clone();
    let started = std::time::Instant::now();
    let error = supervised
        .finish()
        .expect_err("the pipe never reaches its end");
    assert!(error.contains("did not exit within"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
    assert_kept_then_released(&label, &gate);
}

#[test]
fn a_failed_poll_cleans_up_the_process_and_accounts_for_the_reader() {
    let mut process = FakeProcess::new();
    process.poll_fails = true;
    let killed = Arc::clone(&process.killed);
    let (supervised, gate) = gated(process, Duration::from_secs(10));
    let _open = OpenOnDrop(gate.clone());
    let label = supervised.label.clone();
    let error = supervised
        .finish()
        .expect_err("an unpollable process fails the case");
    assert!(error.contains("cannot poll the process"), "{error}");
    assert!(error.contains("leak registry"), "{error}");
    assert!(killed.load(std::sync::atomic::Ordering::SeqCst));
    assert_kept_then_released(&label, &gate);
}

#[test]
fn a_deadline_cleans_up_the_process_and_accounts_for_the_reader() {
    let (supervised, gate) = gated(FakeProcess::new(), Duration::from_millis(100));
    let _open = OpenOnDrop(gate.clone());
    let label = supervised.label.clone();
    let error = supervised
        .finish()
        .expect_err("the fake process never exits by itself");
    assert!(error.contains("outlived its deadline"), "{error}");
    assert!(error.contains("leak registry"), "{error}");
    assert_kept_then_released(&label, &gate);
}

#[test]
fn an_assertion_unwinding_through_a_supervisor_keeps_the_reader_owned_without_aborting() {
    let (supervised, gate) = gated(FakeProcess::new(), Duration::from_secs(10));
    let _open = OpenOnDrop(gate.clone());
    let label = supervised.label.clone();
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _held = supervised;
        panic!("an assertion failed in the case");
    }));
    let payload = unwound.expect_err("the case panicked");
    let message = payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .unwrap_or_default();
    assert!(
        message.contains("an assertion failed"),
        "the original failure is the panic: {message}"
    );
    assert_kept_then_released(&label, &gate);
}
