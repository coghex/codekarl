use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use super::failure_paths::{FailingRead, FakeProcess, Kill, shared_text};
use super::readers::{
    Gate, GatedRead, OpenOnDrop, assert_kept_then_released, drain_leaked, leaked,
};
use super::supervisor::{self, Supervised};

// Raw split readers (CK-131 revision 1): the same ownership and cleanup, the streams kept apart as bytes
// ---------------------------------------------------------------------------------------------

/// Two gated byte readers (standard output and standard error) over `process`, with short graces.
fn gated_split(process: FakeProcess, deadline: Duration) -> (Supervised<FakeProcess>, Gate) {
    let gate = Gate::default();
    let streams: Vec<Box<dyn std::io::Read + Send>> = vec![
        Box::new(GatedRead(gate.clone())),
        Box::new(GatedRead(gate.clone())),
    ];
    let supervised = Supervised::adopt_split(
        process,
        streams,
        deadline,
        (Duration::from_millis(100), Duration::from_secs(1)),
        supervisor::Reader::spawn_bytes,
    )
    .expect("two readers start");
    (supervised, gate)
}

/// Both readers are owned by the registry, and both end once the gate opens.
fn assert_both_kept_then_released(label: &str, gate: &Gate) {
    assert_eq!(leaked(label), 2, "both readers are owned, none dropped");
    assert!(
        drain_leaked(label, Duration::from_millis(50)).is_err(),
        "still blocked"
    );
    assert_eq!(leaked(label), 2, "and still owned");
    gate.open();
    drain_leaked(label, Duration::from_secs(5)).expect("both ended and were joined");
    assert_eq!(leaked(label), 0);
}

#[test]
fn a_deadline_with_a_separately_held_pipe_accounts_for_every_reader() {
    // The shell is held past its deadline while a background process keeps both pipes open after the shell is
    // killed: the combined path the single-reader tests do not reach.
    let mut command = Command::new("sh");
    command.args(["-c", "sleep 3 & exec sleep 60"]);
    let mut supervised = Supervised::spawn_split(&mut command, Duration::from_millis(300))
        .expect("the child starts");
    supervised.pipe_grace = Duration::from_millis(300);
    let label = supervised.label.clone();
    let pid = i32::try_from(supervised.id()).expect("a pid");
    let started = std::time::Instant::now();
    let error = supervised
        .finish_split()
        .expect_err("the deadline passes with a pipe held");
    assert!(error.contains("outlived its deadline"), "{error}");
    assert!(
        !error.contains("kill failed"),
        "the child was reaped: {error}"
    );
    assert!(error.contains("did not exit within"), "{error}");
    assert!(error.contains("2 reader(s) did not end"), "{error}");
    assert!(error.contains("leak registry"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "within the deadline and the graces: {:?}",
        started.elapsed()
    );
    // SAFETY: signal 0 only asks whether the process exists; the pid is the reaped child's.
    let alive = unsafe { libc::kill(pid, 0) };
    assert_eq!(alive, -1, "the held child is gone");
    assert_eq!(leaked(&label), 2, "both readers are owned by the registry");
    drain_leaked(&label, Duration::from_secs(10))
        .expect("the readers end when the background process closes the pipes");
    assert_eq!(leaked(&label), 0);
}

#[test]
fn a_failed_kill_at_the_deadline_is_reported_and_every_reader_is_still_visited() {
    let mut process = FakeProcess::new();
    process.kill = Kill::Refused;
    let killed = Arc::clone(&process.killed);
    let (supervised, gate) = gated_split(process, Duration::from_millis(100));
    let _open = OpenOnDrop(gate.clone());
    let label = supervised.label.clone();
    let error = supervised
        .finish_split()
        .expect_err("the fake process never exits and cannot be killed");
    assert!(error.contains("outlived its deadline"), "{error}");
    assert!(
        error.contains("kill failed: injected kill failure"),
        "{error}"
    );
    assert!(error.contains("not reaped within"), "{error}");
    assert!(
        error.contains("leak registry"),
        "both readers reported: {error}"
    );
    assert!(
        killed.load(std::sync::atomic::Ordering::SeqCst),
        "a kill was tried"
    );
    assert_both_kept_then_released(&label, &gate);
}

#[test]
fn a_failed_poll_cleans_up_a_split_process_and_both_readers() {
    let mut process = FakeProcess::new();
    process.poll_fails = true;
    let (supervised, gate) = gated_split(process, Duration::from_secs(10));
    let _open = OpenOnDrop(gate.clone());
    let label = supervised.label.clone();
    let error = supervised
        .finish_split()
        .expect_err("an unpollable process fails the case");
    assert!(
        error.contains("cannot poll the process: injected poll failure"),
        "{error}"
    );
    assert!(error.contains("leak registry"), "{error}");
    assert_both_kept_then_released(&label, &gate);
}

#[test]
fn a_split_partial_spawn_failure_cleans_up_the_reader_already_started_and_the_process() {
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
    let error = Supervised::adopt_split(
        process,
        streams,
        Duration::from_secs(10),
        (Duration::from_millis(100), Duration::from_secs(1)),
        |stream, bytes| {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                supervisor::Reader::spawn_bytes(stream, bytes)
            } else {
                Err(std::io::Error::other("no threads left"))
            }
        },
    )
    .err()
    .expect("the second reader cannot start");
    assert!(
        error.contains("a reader thread did not start: no threads left"),
        "{error}"
    );
    assert!(error.contains("leak registry"), "{error}");
    assert!(killed.load(std::sync::atomic::Ordering::SeqCst));
    assert_kept_then_released(&label, &gate);
}

#[test]
fn a_read_error_on_one_split_stream_fails_the_case_and_still_visits_the_other() {
    let mut process = FakeProcess::new();
    process.exited = true;
    let streams: Vec<Box<dyn std::io::Read + Send>> = vec![
        Box::new(FailingRead(false)),
        Box::new(std::io::Cursor::new(b"err\xff".to_vec())),
    ];
    let supervised = Supervised::adopt_split(
        process,
        streams,
        Duration::from_secs(10),
        (Duration::from_secs(2), Duration::from_secs(1)),
        supervisor::Reader::spawn_bytes,
    )
    .expect("two readers start");
    let label = supervised.label.clone();
    let error = supervised
        .finish_split()
        .expect_err("a read error fails the case");
    assert!(
        error.contains("read error: injected read failure"),
        "{error}"
    );
    assert_eq!(leaked(&label), 0, "the other reader ended and was joined");
}

#[test]
fn the_raw_readers_keep_each_stream_apart_byte_for_byte() {
    let mut process = FakeProcess::new();
    process.exited = true;
    let streams: Vec<Box<dyn std::io::Read + Send>> = vec![
        Box::new(std::io::Cursor::new(vec![b'o', 0xff, 0x00, b'k'])),
        Box::new(std::io::Cursor::new(b"e\xfe".to_vec())),
    ];
    let seen = Supervised::adopt_split(
        process,
        streams,
        Duration::from_secs(10),
        (Duration::from_secs(2), Duration::from_secs(1)),
        supervisor::Reader::spawn_bytes,
    )
    .expect("two readers start")
    .finish_split()
    .expect("a clean finish");
    assert_eq!(seen.stdout, [b'o', 0xff, 0x00, b'k']);
    assert_eq!(seen.stderr, [b'e', 0xfe]);
    assert_eq!(seen.code, Some(0));
}

#[test]
fn an_unwind_through_a_split_supervisor_with_a_failing_kill_reports_without_a_second_panic() {
    let mut process = FakeProcess::new();
    process.kill = Kill::Refused;
    let (supervised, gate) = gated_split(process, Duration::from_secs(10));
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
        "the original failure is the panic, the cleanup failure is only reported: {message}"
    );
    assert_both_kept_then_released(&label, &gate);
}

// ---------------------------------------------------------------------------------------------
// Thread exit: no join that a thread-local destructor can hold (review 3 B2)
// ---------------------------------------------------------------------------------------------

thread_local! {
    /// A thread-local the stream below initialises while the thread reads, whose destructor is held.
    static SLOW: std::cell::RefCell<Option<SlowGuard>> = const { std::cell::RefCell::new(None) };
}

/// A thread-local value whose destructor blocks until the gate opens.
struct SlowGuard(Gate);

impl Drop for SlowGuard {
    fn drop(&mut self) {
        self.0.wait();
    }
}

/// A stream that ends at once, after initialising a thread-local whose destructor is held: the thread's
/// closure has returned and the stream is gone, but the thread has not exited.
struct EofWithSlowThreadLocal(Gate);

impl std::io::Read for EofWithSlowThreadLocal {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        SLOW.with(|slot| *slot.borrow_mut() = Some(SlowGuard(self.0.clone())));
        Ok(0)
    }
}

#[test]
fn thread_local_destructors_run_in_reverse_order_of_registration_on_this_platform() {
    // The ordering the supervisor's exit guard relies on, checked here rather than assumed: a guard
    // registered first runs last, after one registered later.
    use std::sync::Mutex as StdMutex;
    thread_local! {
        static FIRST: std::cell::RefCell<Option<Recorded>> = const { std::cell::RefCell::new(None) };
        static SECOND: std::cell::RefCell<Option<Recorded>> = const { std::cell::RefCell::new(None) };
    }
    struct Recorded(&'static str, Arc<StdMutex<Vec<&'static str>>>);
    impl Drop for Recorded {
        fn drop(&mut self) {
            self.1
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(self.0);
        }
    }
    let order = Arc::new(StdMutex::new(Vec::new()));
    let seen = Arc::clone(&order);
    std::thread::spawn(move || {
        FIRST.with(|slot| {
            *slot.borrow_mut() = Some(Recorded("first registered", Arc::clone(&seen)));
        });
        SECOND.with(|slot| *slot.borrow_mut() = Some(Recorded("second registered", seen)));
    })
    .join()
    .expect("the thread");
    assert_eq!(
        *order
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        ["second registered", "first registered"],
        "the guard registered first runs last"
    );
}

#[test]
fn a_reader_whose_thread_local_destructor_is_held_has_not_exited_and_finish_does_not_join() {
    let gate = Gate::default();
    let _open = OpenOnDrop(gate.clone());
    let mut reader = supervisor::Reader::spawn(EofWithSlowThreadLocal(gate.clone()), shared_text())
        .expect("a reader");
    // The read ended and the stream was dropped; the thread-local destructor is held.
    std::thread::sleep(Duration::from_millis(100));
    let started = std::time::Instant::now();
    let error = reader
        .finish(Duration::from_millis(20))
        .expect_err("the thread has not exited, so finish fails and does not join");
    assert!(error.contains("did not exit within"), "{error}");
    assert!(
        started.elapsed() < Duration::from_millis(250),
        "{:?}",
        started.elapsed()
    );
    assert!(reader.is_running(), "and the reader is still owned");
    gate.open();
    reader
        .finish(Duration::from_secs(5))
        .expect("now it exited and was joined");
    assert!(!reader.is_running());
}

#[test]
fn the_owning_supervisor_fails_closed_within_its_grace_while_a_thread_local_destructor_is_held() {
    let gate = Gate::default();
    let _open = OpenOnDrop(gate.clone());
    let text = shared_text();
    let reader = supervisor::Reader::spawn(EofWithSlowThreadLocal(gate.clone()), Arc::clone(&text))
        .expect("a reader");
    let mut process = FakeProcess::new();
    process.exited = true;
    let mut supervised =
        Supervised::from_parts(process, vec![reader], text, Duration::from_secs(10));
    supervised.pipe_grace = Duration::from_millis(20);
    let label = supervised.label.clone();
    std::thread::sleep(Duration::from_millis(100));
    let started = std::time::Instant::now();
    let error = supervised
        .finish()
        .expect_err("a reader that has not exited fails the case");
    assert!(error.contains("did not exit within"), "{error}");
    assert!(error.contains("leak registry"), "{error}");
    assert!(
        started.elapsed() < Duration::from_millis(250),
        "{:?}",
        started.elapsed()
    );
    assert_kept_then_released(&label, &gate);
}
