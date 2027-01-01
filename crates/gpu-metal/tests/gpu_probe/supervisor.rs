use std::{
    env, fs,
    io::Read,
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use super::{KILL_VARIABLE, LAYERS, PIPE_GRACE, REAP_GRACE, WORKER_FLAG};

/// How the supervised worker ended.
#[derive(Debug)]
pub(super) enum Outcome {
    Exited {
        code: Option<i32>,
        stdout: String,
        stderr: String,
    },
    /// The deadline passed; the worker's group was killed and is empty, and the worker is reaped.
    TimedOut { group: u32 },
    /// The deadline passed (or a descendant held the pipes) and the group could not be emptied. The
    /// worker itself is reaped; `detail` says what survived and why.
    Unterminated { group: u32, detail: String },
}

/// How the process group is terminated; `CK_GPU_TEST_KILL` selects a fault for the supervisor's own
/// proofs (`primary-broken`: the first command is missing, so the fallback must work; `none`: every
/// command fails). Ignored unless explicitly set.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Termination {
    Normal,
    PrimaryBroken,
    Disabled,
}

impl Termination {
    pub(super) fn from_env() -> Result<Self, String> {
        match env::var_os(KILL_VARIABLE) {
            None => Ok(Self::Normal),
            Some(value) => match value.to_str() {
                Some("primary-broken") => Ok(Self::PrimaryBroken),
                Some("none") => Ok(Self::Disabled),
                _ => Err(format!(
                    "{KILL_VARIABLE} must be primary-broken or none, not {}",
                    value.to_string_lossy()
                )),
            },
        }
    }
}

/// Runs a command and waits for it at most `PIPE_GRACE`; a command that does not finish is killed.
pub(super) fn status_of(command: &mut Command) -> Result<(), String> {
    let name = command.get_program().display().to_string();
    let mut child = command
        .spawn()
        .map_err(|error| format!("{name} could not run: {error}"))?;
    let expiry = Instant::now() + PIPE_GRACE;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("{name} exited with {status}")),
            Ok(None) if Instant::now() < expiry => thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.try_wait(); // reap if it is gone; never wait on it
                return Err(format!("{name} did not finish within {PIPE_GRACE:?}"));
            }
            Err(error) => return Err(format!("{name} could not be waited for: {error}")),
        }
    }
}

/// Kills every process in the group (the worker is its leader): `/bin/kill`, then the shell's own
/// `kill` if that fails. The result says whether either worked.
pub(super) fn kill_group(group: u32, termination: Termination) -> Result<(), String> {
    if termination == Termination::Disabled {
        return Err("group termination is disabled by the test fault".to_owned());
    }
    let primary = if termination == Termination::PrimaryBroken {
        "/nonexistent/kill"
    } else {
        "/bin/kill"
    };
    let first = status_of(Command::new(primary).args(["-KILL", "--", &format!("-{group}")]));
    let Err(first) = first else {
        return Ok(());
    };
    status_of(Command::new("/bin/sh").args(["-c", "kill -KILL -- \"-$0\"", &group.to_string()]))
        .map_err(|second| format!("{first}; then {second}"))
}

/// The ids of the processes still in the group.
pub(super) fn group_members(group: u32) -> Vec<u32> {
    let listing = Command::new("/bin/ps")
        .args(["-axo", "pid=,pgid="])
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default();
    listing
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace().map(str::parse::<u32>);
            match (fields.next(), fields.next()) {
                (Some(Ok(member)), Some(Ok(leader))) if leader == group => Some(member),
                _ => None,
            }
        })
        .collect()
}

/// Reads `stream` to its end on a thread of its own. Starting the thread can fail (and `fail` makes
/// it, for the fixture that proves the worker is already owned when that happens).
pub(super) fn drain<R: Read + Send + 'static>(
    stream: Option<R>,
    fail: bool,
) -> std::io::Result<mpsc::Receiver<String>> {
    if fail {
        return Err(std::io::Error::other(
            "injected: a drain thread cannot start",
        ));
    }
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut stream) = stream {
            // A read error leaves what arrived so far, which is what the report should show.
            let _ = stream.read_to_end(&mut bytes);
        }
        // The supervisor may have stopped waiting; nothing is left to tell then.
        let _ = sender.send(String::from_utf8_lossy(&bytes).into_owned());
    })?;
    Ok(receiver)
}

/// Waits at most `grace` for the worker to be reaped; `Ok(false)` if it is still running.
pub(super) fn reaped_within(child: &mut Child, grace: Duration) -> std::io::Result<bool> {
    let expiry = Instant::now() + grace;
    loop {
        if child.try_wait()?.is_some() {
            return Ok(true);
        }
        if Instant::now() >= expiry {
            return Ok(false);
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// The worker while the supervisor owns it, from the instant it is spawned. If the supervisor
/// returns for any reason with the worker not reaped (an error, a panic), dropping this kills the
/// group and the worker and reaps it, waiting at most `REAP_GRACE` per attempt.
struct Owned {
    child: Child,
    group: u32,
    pub(super) termination: Termination,
    /// Reaped, or deliberately abandoned after a reported failure to end it: nothing left to do.
    settled: bool,
    /// What the most recent group kill said.
    group_kill: Result<(), String>,
}

impl Owned {
    /// One attempt to end the worker: its group, then the worker itself (a denied or failed direct
    /// kill is reported, not ignored), then a bounded wait for it to be reaped. `Ok` means it was
    /// reaped; otherwise what went wrong.
    fn end(&mut self) -> Result<(), String> {
        let group = kill_group(self.group, self.termination);
        self.group_kill.clone_from(&group);
        let direct = match self.child.kill() {
            // Already exited: not a failure to end it.
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::InvalidInput => Ok(()),
            Err(error) => Err(error.to_string()),
        };
        match reaped_within(&mut self.child, REAP_GRACE) {
            Ok(true) => Ok(()),
            Ok(false) => Err(format!(
                "worker {} is still running after the kill attempts (group kill {group:?}, direct kill {direct:?})",
                self.group
            )),
            Err(error) => Err(format!(
                "worker {} could not be waited for: {error}",
                self.group
            )),
        }
    }

    /// Ends the worker with one retry (the second attempt escalates after the first had its chance).
    fn end_with_retry(&mut self) -> Result<(), String> {
        let first = self.end();
        let result = if first.is_ok() { first } else { self.end() };
        if result.is_ok() {
            self.settled = true;
        }
        result
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.settled
            && let Err(message) = self.end_with_retry()
        {
            // A destructor cannot return it; say so where the step's output is read.
            eprintln!("gpu_probe: cleanup failed: {message}");
        }
    }
}

/// Waits (bounded) for the group to be empty.
pub(super) fn group_emptied(group: u32) -> Result<(), Vec<u32>> {
    let expiry = Instant::now() + PIPE_GRACE;
    loop {
        let members = group_members(group);
        if members.is_empty() {
            return Ok(());
        }
        if Instant::now() >= expiry {
            return Err(members);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Ends the group after a deadline: kill it, reap the worker within a bound, then insist that the
/// group is empty, within a bound. A worker that cannot be ended is a reported failure naming it.
fn end_after_deadline(owned: &mut Owned) -> Outcome {
    let group = owned.group;
    if let Err(survivor) = owned.end_with_retry() {
        owned.settled = true; // reported here; the destructor must not try again
        return Outcome::Unterminated {
            group,
            detail: survivor,
        };
    }
    match (owned.group_kill.clone(), group_emptied(group)) {
        (Ok(()), Ok(())) => Outcome::TimedOut { group },
        (killed, emptied) => Outcome::Unterminated {
            group,
            detail: format!(
                "group {group} not emptied: kill result {killed:?}, survivors {:?}",
                emptied.err().unwrap_or_default()
            ),
        },
    }
}

/// What a supervised run needs; the defaults run a normal worker.
pub(super) struct Setup<'a> {
    pub(super) layers: bool,
    pub(super) extra: &'a [(&'a str, &'a str)],
    pub(super) deadline: Duration,
    pub(super) termination: Termination,
    /// Fixture-only: starting the drain threads fails.
    pub(super) drain_fails: bool,
    /// Fixture-only: the file the worker's group is written to once it is known.
    pub(super) group_file: Option<&'a Path>,
}

impl Setup<'_> {
    pub(super) fn new(deadline: Duration, termination: Termination) -> Self {
        Self {
            layers: true,
            extra: &[],
            deadline,
            termination,
            drain_fails: false,
            group_file: None,
        }
    }
}

/// Starts this executable as the worker, in its own process group, and waits at most the deadline.
/// The worker is owned from the instant it exists: every path after the spawn, including a failure
/// to start a drain thread, ends it, and every wait on it and on its output is bounded.
pub(super) fn supervise(setup: &Setup) -> std::io::Result<Outcome> {
    let Setup {
        layers,
        extra,
        deadline,
        termination,
        drain_fails,
        group_file,
    } = *setup;
    let mut command = Command::new(env::current_exe()?);
    command
        .arg(WORKER_FLAG)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for variable in LAYERS {
        if layers {
            command.env(variable, "1");
        } else {
            command.env_remove(variable);
        }
    }
    command.envs(extra.iter().copied());
    let child = command.spawn()?;
    let group = child.id();
    let mut owned = Owned {
        child,
        group,
        termination,
        settled: false,
        group_kill: Ok(()),
    };
    if let Some(file) = group_file {
        fs::write(file, group.to_string())?;
    }
    let stdout = drain(owned.child.stdout.take(), drain_fails)?;
    let stderr = drain(owned.child.stderr.take(), drain_fails)?;
    let expiry = Instant::now() + deadline;
    loop {
        if let Some(status) = owned.child.try_wait()? {
            owned.settled = true;
            // The pipes close when every member of the group is gone; a descendant that kept them
            // open must not hang the supervisor.
            let (Ok(stdout), Ok(stderr)) = (
                stdout.recv_timeout(PIPE_GRACE),
                stderr.recv_timeout(PIPE_GRACE),
            ) else {
                let killed = kill_group(group, termination);
                return Ok(Outcome::Unterminated {
                    group,
                    detail: format!(
                        "a descendant of the worker kept its output pipes open (kill result {killed:?})"
                    ),
                });
            };
            return Ok(Outcome::Exited {
                code: status.code(),
                stdout,
                stderr,
            });
        }
        if Instant::now() >= expiry {
            return Ok(end_after_deadline(&mut owned));
        }
        thread::sleep(Duration::from_millis(5));
    }
}
