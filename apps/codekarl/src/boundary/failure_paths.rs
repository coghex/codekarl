use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::run;
use super::supervision::count;
use super::supervisor::{self, Supervised};

// The supervisor's own failure paths (review 1 B2)
// ---------------------------------------------------------------------------------------------

/// A process the supervisor tests drive: it can fail to be killed, fail to be polled, or never exit.
pub(super) struct FakeProcess {
    pub(super) kill: Kill,
    pub(super) poll_fails: bool,
    /// The process has exited (a kill that works makes it exit).
    pub(super) exited: bool,
    pub(super) killed: Arc<AtomicBool>,
}

/// What a kill does to the fake process.
#[derive(Clone, Copy)]
pub(super) enum Kill {
    /// It works: the process exits.
    Works,
    /// It is refused: an error, and the process is left as it was.
    Refused,
}

impl FakeProcess {
    pub(super) fn new() -> Self {
        Self {
            kill: Kill::Works,
            poll_fails: false,
            exited: false,
            killed: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl supervisor::Process for FakeProcess {
    fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        use std::os::unix::process::ExitStatusExt;
        if self.poll_fails {
            return Err(std::io::Error::other("injected poll failure"));
        }
        Ok(self.exited.then(|| std::process::ExitStatus::from_raw(0)))
    }

    fn kill(&mut self) -> std::io::Result<()> {
        self.killed.store(true, std::sync::atomic::Ordering::SeqCst);
        match self.kill {
            Kill::Refused => Err(std::io::Error::other("injected kill failure")),
            Kill::Works => {
                self.exited = true;
                Ok(())
            }
        }
    }
}

/// A stream that yields some bytes and then fails.
pub(super) struct FailingRead(pub(super) bool);

impl std::io::Read for FailingRead {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.0 {
            return Err(std::io::Error::other("injected read failure"));
        }
        self.0 = true;
        let partial = b"partial output";
        buffer[..partial.len()].copy_from_slice(partial);
        Ok(partial.len())
    }
}

pub(super) fn shared_text() -> Arc<std::sync::Mutex<String>> {
    Arc::new(std::sync::Mutex::new(String::new()))
}

#[test]
fn a_child_held_past_the_run_bound_is_killed_and_reaped_within_the_budget() {
    let mut command = Command::new("sh");
    command.args(["-c", "echo ready; exec sleep 60"]);
    let mut supervised =
        Supervised::spawn(command, Duration::from_millis(400)).expect("the child starts");
    supervised
        .wait_for("ready", Duration::from_secs(10))
        .expect("the child says it is ready");
    let pid = i32::try_from(supervised.id()).expect("a pid");
    let started = std::time::Instant::now();
    let error = supervised
        .finish()
        .expect_err("the child outlives its deadline");
    assert!(error.contains("outlived its deadline"), "{error}");
    assert!(error.contains("killed and reaped"), "{error}");
    assert!(
        started.elapsed() < Duration::from_millis(400) + supervisor::REAP_BUDGET,
        "within the deadline and the reap budget: {:?}",
        started.elapsed()
    );
    // SAFETY: signal 0 only asks whether the process still exists; the pid is the reaped child's.
    let alive = unsafe { libc::kill(pid, 0) };
    assert_eq!(alive, -1, "the child is gone");
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ESRCH),
        "and was reaped, not left a zombie"
    );
}

#[test]
fn a_pipe_read_error_fails_the_case_and_never_counts_as_complete_output() {
    let text = shared_text();
    let reader =
        supervisor::Reader::spawn(FailingRead(false), Arc::clone(&text)).expect("a reader");
    let mut process = FakeProcess::new();
    process.exited = true;
    let supervised = Supervised::from_parts(process, vec![reader], text, Duration::from_secs(10));
    let error = supervised
        .finish()
        .expect_err("a read error fails the case");
    assert!(
        error.contains("read error: injected read failure"),
        "{error}"
    );
    assert!(
        error.contains("partial output"),
        "the partial text is shown, not accepted: {error}"
    );
}

#[test]
fn a_failed_kill_and_a_process_that_never_exits_are_reported_within_the_budget() {
    let mut process = FakeProcess::new();
    process.kill = Kill::Refused;
    let started = std::time::Instant::now();
    let error = supervisor::kill_and_reap(&mut process, Duration::from_millis(150))
        .expect_err("it cannot be reaped");
    assert!(
        error.contains("kill failed: injected kill failure"),
        "{error}"
    );
    assert!(error.contains("not reaped within"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn a_failed_kill_of_a_process_that_is_gone_is_still_reported() {
    let mut process = FakeProcess::new();
    process.kill = Kill::Refused;
    process.exited = true;
    let error = supervisor::kill_and_reap(&mut process, Duration::from_millis(150))
        .expect_err("the failed kill is reported even though the process is gone");
    assert!(error.contains("kill failed"), "{error}");
}

#[test]
fn a_failure_to_inspect_the_process_fails_closed() {
    let mut process = FakeProcess::new();
    process.poll_fails = true;
    let started = std::time::Instant::now();
    let supervised =
        Supervised::from_parts(process, Vec::new(), shared_text(), Duration::from_secs(10));
    let error = supervised
        .finish()
        .expect_err("an unpollable process fails the case");
    assert!(
        error.contains("cannot poll the process: injected poll failure"),
        "{error}"
    );
    // At once: not by waiting out the deadline and failing then.
    assert!(!error.contains("outlived its deadline"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn a_reader_that_never_ends_is_reported_and_stays_accounted_until_it_does() {
    let (stream, writer) = supervisor::pipe_locked(&supervisor::spawn_guard()).expect("a pipe");
    let mut reader = supervisor::Reader::spawn(stream, shared_text()).expect("a reader");
    let started = std::time::Instant::now();
    let error = reader
        .finish(Duration::from_millis(150))
        .expect_err("the pipe is still open");
    assert!(error.contains("did not exit within"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
    // Closing the write end lets the thread end; it is then joined, not abandoned.
    drop(writer);
    reader
        .finish(Duration::from_secs(5))
        .expect("the reader ended and was joined");
}

#[test]
fn dropping_a_supervised_process_kills_and_reaps_it_with_a_bound() {
    let process = FakeProcess::new();
    let killed = Arc::clone(&process.killed);
    let supervised =
        Supervised::from_parts(process, Vec::new(), shared_text(), Duration::from_secs(10));
    drop(supervised);
    assert!(
        killed.load(std::sync::atomic::Ordering::SeqCst),
        "the drop killed the process"
    );
}

#[test]
fn every_late_callback_failure_is_logged_once_not_only_the_first() {
    let (seen, _dir) = run("two_late_failures");
    assert_eq!(seen.code, Some(1), "{}", seen.stdout);
    // The first is the run's failure, the second a record of its own; neither hides the other.
    assert_eq!(
        count(&seen.stdout, "run failed: ui callback opened failed: "),
        1,
        "{}",
        seen.stdout
    );
    assert_eq!(
        count(&seen.stdout, "late callback failure"),
        1,
        "{}",
        seen.stdout
    );
    assert_eq!(
        count(&seen.stdout, "ui callback close_request failed: "),
        1,
        "{}",
        seen.stdout
    );
    assert_eq!(
        count(&seen.stdout, "close callback failure"),
        1,
        "{}",
        seen.stdout
    );
    assert_eq!(count(&seen.stdout, "run failed:"), 1, "{}", seen.stdout);
    assert_eq!(
        count(&seen.stdout, "stack traceback"),
        2,
        "one traceback each: {}",
        seen.stdout
    );
}
