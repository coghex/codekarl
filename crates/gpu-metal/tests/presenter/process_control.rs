use super::{
    CHECKER_REPORT, CaseSet, Child, Command, CommandExt, DEADLINE, Duration, ExitStatus,
    FORWARDING_FIXTURE_PREFIX, Instant, OsString, PIPE_GRACE, Path, PathBuf, REAP_GRACE, Read,
    Stdio, TYPING_VARIABLE, VALIDATION_MARKERS, WORKER_FLAG, activation_watch, case_set, env, mpsc,
    thread,
};

// ---------------------------------------------------------------------------------------------

/// How long a helper program of the supervisor (`kill`, `ps`, `xcode-select`, `nm`) may run before it is
/// killed. After the kill it is reaped within `REAP_GRACE`, and its output within `PIPE_GRACE`.
pub(super) const HELPER_BUDGET: Duration = Duration::from_secs(2);

/// The helper programs the supervisor uses. The fixtures replace them with stalled or failing ones.
#[derive(Debug, Clone)]
pub(super) struct Tools {
    pub(super) kill: PathBuf,
    pub(super) shell: PathBuf,
    pub(super) ps: PathBuf,
    pub(super) xcode_select: PathBuf,
}

impl Tools {
    pub(super) fn system() -> Self {
        Self {
            kill: PathBuf::from("/bin/kill"),
            shell: PathBuf::from("/bin/sh"),
            ps: PathBuf::from("/bin/ps"),
            xcode_select: PathBuf::from("/usr/bin/xcode-select"),
        }
    }
}

/// What reading a stream to its end came to: all of its text, or the error that ended the read. Bytes read
/// before an error are not kept: a prefix that looks clean is no evidence of what the stream held.
pub(super) type Drained = Result<String, String>;

/// Reads `stream` to its end. An error is a failure that says how much had been read before it.
pub(super) fn read_all<R: Read>(stream: Option<R>) -> Drained {
    let mut bytes = Vec::new();
    if let Some(mut stream) = stream
        && let Err(error) = stream.read_to_end(&mut bytes)
    {
        return Err(format!("{error} (after {} bytes)", bytes.len()));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Reads `stream` to its end on a thread of its own, and sends the result: a read error is sent as such.
pub(super) fn drain<R: Read + Send + 'static>(
    stream: Option<R>,
) -> std::io::Result<mpsc::Receiver<Drained>> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new().spawn(move || {
        let _ = sender.send(read_all(stream));
    })?;
    Ok(receiver)
}

/// Waits at most `grace` for the child to be reaped; `Ok(false)` if it is still running.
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

/// Why a helper gave no answer. The kinds matter to callers: a helper that ran and exited unsuccessfully
/// (`pgrep` found no match, `kill -0` found no process) is an answer for some of them; one whose output
/// could not be read, or that did not finish, is never an answer.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum HelperError {
    /// It ran to its end and exited unsuccessfully (`code` is `None` when a signal ended it).
    Exit {
        name: String,
        status: String,
        code: Option<i32>,
    },
    /// Its output could not be read to the end (whatever its status said).
    Read { name: String, error: String },
    /// It could not be run, waited for, ended or drained in time.
    Other(String),
}

impl std::fmt::Display for HelperError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Exit { name, status, .. } => write!(formatter, "{name} exited with {status}"),
            Self::Read { name, error } => {
                write!(formatter, "{name}: its output could not be read: {error}")
            }
            Self::Other(text) => formatter.write_str(text),
        }
    }
}

impl From<HelperError> for String {
    fn from(error: HelperError) -> Self {
        error.to_string()
    }
}

/// What a finished helper came to, from its status and what reading its output gave. A failed read comes
/// first: with the output unread, neither a zero status nor an exit status of 1 means what it usually does.
pub(super) fn helper_result(
    name: &str,
    status: ExitStatus,
    output: Drained,
) -> Result<String, HelperError> {
    let text = output.map_err(|error| HelperError::Read {
        name: name.to_owned(),
        error,
    })?;
    if status.success() {
        Ok(text)
    } else {
        Err(HelperError::Exit {
            name: name.to_owned(),
            status: status.to_string(),
            code: status.code(),
        })
    }
}

/// A helper process while the supervisor owns it, from the instant it is spawned: if it is not settled
/// when this drops (an error, a panic), the helper is killed and reaped, waiting at most `REAP_GRACE`.
pub(super) struct Helper {
    pub(super) child: Child,
    pub(super) settled: bool,
}

impl Drop for Helper {
    fn drop(&mut self) {
        if !self.settled {
            let _ = self.child.kill();
            let _ = reaped_within(&mut self.child, REAP_GRACE);
        }
    }
}

/// Runs `program` and returns what it wrote to stdout. The helper is owned from the instant it is spawned,
/// and nothing about it can take longer than `budget` plus `REAP_GRACE` plus `PIPE_GRACE`: at the deadline
/// it is killed and reaped (or the failure to reap is the error), and its output is waited for only so
/// long. A helper that fails, times out or cannot be reaped is an error, never an empty answer.
pub(super) fn run_helper(
    program: &Path,
    args: &[&str],
    budget: Duration,
) -> Result<String, HelperError> {
    let name = program.display().to_string();
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let child = command
        .spawn()
        .map_err(|error| HelperError::Other(format!("{name} could not run: {error}")))?;
    let mut helper = Helper {
        child,
        settled: false,
    };
    let output = drain(helper.child.stdout.take()).map_err(|error| {
        HelperError::Other(format!("{name}: output could not be read: {error}"))
    })?;
    let expiry = Instant::now() + budget;
    let status = loop {
        match helper.child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < expiry => thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                let _ = helper.child.kill();
                return match reaped_within(&mut helper.child, REAP_GRACE) {
                    Ok(true) => {
                        helper.settled = true;
                        Err(HelperError::Other(format!(
                            "{name} did not finish within {budget:?}; it was killed"
                        )))
                    }
                    _ => Err(HelperError::Other(format!(
                        "{name} did not finish within {budget:?} and could not be reaped"
                    ))),
                };
            }
            Err(error) => {
                return Err(HelperError::Other(format!(
                    "{name} could not be waited for: {error}"
                )));
            }
        }
    };
    helper.settled = true;
    // A timeout here is a descendant holding the pipe open; a read error arrives as the answer.
    let output = output
        .recv_timeout(PIPE_GRACE)
        .map_err(|_| HelperError::Other(format!("{name}: its output pipe stayed open")))?;
    helper_result(&name, status, output)
}

/// Kills every process in the group (the worker is its leader): `kill`, then the shell's own. Both are
/// bounded helpers.
pub(super) fn kill_group(tools: &Tools, group: u32) -> Result<(), String> {
    let target = format!("-{group}");
    let first = run_helper(&tools.kill, &["-KILL", "--", &target], HELPER_BUDGET);
    let Err(first) = first else {
        return Ok(());
    };
    let group_text = group.to_string();
    run_helper(
        &tools.shell,
        &["-c", "kill -KILL -- \"-$0\"", &group_text],
        HELPER_BUDGET,
    )
    .map(drop)
    .map_err(|second| format!("{first}; then {second}"))
}

/// The ids of the processes in the group. Failing to list them is an error: not being able to look is
/// not evidence that the group is empty.
pub(super) fn group_members(tools: &Tools, group: u32) -> Result<Vec<u32>, String> {
    members_of(
        run_helper(&tools.ps, &["-axo", "pid=,pgid="], HELPER_BUDGET),
        group,
    )
}

/// [`group_members`] from what the listing helper gave: a listing that was not read to its end, whatever
/// its prefix shows, is an error and never an empty or a complete group.
pub(super) fn members_of(
    listing: Result<String, HelperError>,
    group: u32,
) -> Result<Vec<u32>, String> {
    let listing = listing?;
    Ok(listing
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace().map(str::parse::<u32>);
            match (fields.next(), fields.next()) {
                (Some(Ok(member)), Some(Ok(leader))) if leader == group => Some(member),
                _ => None,
            }
        })
        .collect())
}

/// The worker while the supervisor owns it, from the instant it is spawned. If the supervisor returns
/// for any reason with the worker not reaped (an error, a panic), dropping this kills the group and the
/// worker and reaps it, waiting at most `REAP_GRACE` per attempt.
pub(super) struct Owned {
    pub(super) child: Child,
    pub(super) group: u32,
    pub(super) tools: Tools,
    pub(super) settled: bool,
    /// What the most recent group kill said.
    pub(super) group_kill: Result<(), String>,
}

impl Owned {
    pub(super) fn end(&mut self) -> Result<(), String> {
        let group = kill_group(&self.tools, self.group);
        self.group_kill.clone_from(&group);
        let direct = match self.child.kill() {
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

    pub(super) fn end_with_retry(&mut self) -> Result<(), String> {
        let result = self.end().or_else(|_| self.end());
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
            eprintln!("presenter: cleanup failed: {message}");
        }
    }
}

/// How a supervised worker ended.
#[derive(Debug)]
pub(super) enum Outcome {
    Exited {
        code: Option<i32>,
        stdout: String,
        stderr: String,
    },
    /// The deadline passed; the worker's group was killed and is empty, and the worker is reaped.
    TimedOut,
    /// The deadline passed (or a descendant held the pipes) and the group could not be shown to be
    /// ended: it could not be killed, listed or emptied.
    Unterminated(String),
    /// The worker exited but a diagnostic stream could not be read to its end: whatever the status and the
    /// bytes read say, the case did not produce complete evidence.
    ReadFailed(String),
}

/// The outcome of a worker that exited, from what reading its two streams gave. A read error in either is
/// a failure naming the stream, even for a zero status and streams that look clean.
pub(super) fn exited(code: Option<i32>, stdout: Drained, stderr: Drained) -> Outcome {
    match (stdout, stderr) {
        (Ok(stdout), Ok(stderr)) => Outcome::Exited {
            code,
            stdout,
            stderr,
        },
        (stdout, stderr) => Outcome::ReadFailed(
            [("stdout", stdout), ("stderr", stderr)]
                .into_iter()
                .filter_map(|(stream, read)| {
                    read.err()
                        .map(|error| format!("the worker's {stream} could not be read: {error}"))
                })
                .collect::<Vec<_>>()
                .join("; "),
        ),
    }
}

/// The Xcode developer directory: `DEVELOPER_DIR` when it is set, else what `xcode-select -p` says (a
/// bounded helper).
pub(super) fn developer_dir(variable: Option<OsString>, tools: &Tools) -> Result<PathBuf, String> {
    match variable {
        Some(dir) if !dir.is_empty() => Ok(PathBuf::from(dir)),
        _ => developer_path(run_helper(&tools.xcode_select, &["-p"], HELPER_BUDGET)),
    }
}

/// The developer directory `xcode-select -p` printed; output that was not read to its end is an error.
pub(super) fn developer_path(printed: Result<String, HelperError>) -> Result<PathBuf, String> {
    Ok(PathBuf::from(printed?.trim()))
}

/// The Main Thread Checker library of the selected Xcode.
pub(super) fn checker_library(tools: &Tools) -> Result<PathBuf, String> {
    let developer = developer_dir(env::var_os("DEVELOPER_DIR"), tools)?;
    let library = developer.join("usr/lib/libMainThreadChecker.dylib");
    if library.is_file() {
        Ok(library)
    } else {
        Err(format!(
            "the Main Thread Checker library {} is missing; the full check needs the selected Xcode's",
            library.display()
        ))
    }
}

/// How a worker is started.
#[derive(Debug, Clone, Copy)]
pub(super) struct Run {
    /// How long it may run.
    pub(super) deadline: Duration,
    /// Whether the checker crashes the worker on a report (`MTC_CRASH_ON_REPORT`).
    pub(super) crash_on_report: bool,
    /// Whether the owner is typing without stopping while it runs.
    pub(super) typing: bool,
}

/// Starts this executable as the worker for `case`, in its own process group, with the checker inserted,
/// and waits at most `run.deadline`. Every path after the spawn ends the worker, and every wait is bounded.
pub(super) fn supervise(case: &str, run: Run, tools: &Tools) -> Result<Outcome, String> {
    let library = checker_library(tools)?;
    let mut command = Command::new(env::current_exe().map_err(|error| error.to_string())?);
    command
        .arg(WORKER_FLAG)
        .arg(case)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("DYLD_INSERT_LIBRARIES", &library);
    if run.crash_on_report {
        command.env("MTC_CRASH_ON_REPORT", "1");
    } else {
        command.env_remove("MTC_CRASH_ON_REPORT");
    }
    // Metal's validation layers, in from the first instant so no Metal object exists before they apply.
    command
        .env("MTL_DEBUG_LAYER", "1")
        .env("MTL_SHADER_VALIDATION", "1");
    if run.typing {
        command.env(TYPING_VARIABLE, "1");
    } else {
        command.env_remove(TYPING_VARIABLE);
    }
    let child = command
        .spawn()
        .map_err(|error| format!("the worker could not be started: {error}"))?;
    let group = child.id();
    let mut owned = Owned {
        child,
        group,
        tools: tools.clone(),
        settled: false,
        group_kill: Ok(()),
    };
    let stdout = drain(owned.child.stdout.take()).map_err(|error| error.to_string())?;
    let stderr = drain(owned.child.stderr.take()).map_err(|error| error.to_string())?;
    let expiry = Instant::now() + run.deadline;
    loop {
        if let Some(status) = owned.child.try_wait().map_err(|error| error.to_string())? {
            owned.settled = true;
            return Ok(finish_worker(status.code(), &stdout, &stderr, tools, group));
        }
        if Instant::now() >= expiry {
            return Ok(end_after_deadline(&mut owned));
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// A worker that exited: its two streams are waited for at most `PIPE_GRACE` each, and what they gave
/// decides the outcome. The pipes close when every member of the group is gone, so a descendant that kept
/// them open must not hang the supervisor (the group is killed and that is reported). A stream that could
/// not be read is a failure of its own, with the group killed as well, and it is reported with its stream
/// and its error even when the other stream did not finish.
pub(super) fn finish_worker(
    code: Option<i32>,
    stdout: &mpsc::Receiver<Drained>,
    stderr: &mpsc::Receiver<Drained>,
    tools: &Tools,
    group: u32,
) -> Outcome {
    // Each stream's result is kept on its own: a sibling that times out or disconnects must not hide a
    // read error already received.
    let (stdout, stderr) = (
        stdout.recv_timeout(PIPE_GRACE).ok(),
        stderr.recv_timeout(PIPE_GRACE).ok(),
    );
    let mut errors = Vec::new();
    for (stream, read) in [("stdout", &stdout), ("stderr", &stderr)] {
        if let Some(Err(error)) = read {
            errors.push(format!("the worker's {stream} could not be read: {error}"));
        }
    }
    if errors.is_empty() {
        if let (Some(stdout), Some(stderr)) = (stdout, stderr) {
            return exited(code, stdout, stderr);
        }
        let killed = kill_group(tools, group);
        return Outcome::Unterminated(format!(
            "a descendant of the worker kept its output pipes open (kill result {killed:?})"
        ));
    }
    if stdout.is_none() || stderr.is_none() {
        errors.push(
            "its other stream did not finish within the pipe grace, or its reader ended without a result"
                .to_owned(),
        );
    }
    // The streams may be held by a survivor that made them fail: end the group as well.
    let killed = kill_group(tools, group);
    Outcome::ReadFailed(format!("{} (kill result {killed:?})", errors.join("; ")))
}

/// Ends the group after a deadline: kill it, reap the worker, then insist that the group is shown to be
/// empty. A group that cannot be killed or listed is reported as not ended.
pub(super) fn end_after_deadline(owned: &mut Owned) -> Outcome {
    let group = owned.group;
    if let Err(survivor) = owned.end_with_retry() {
        owned.settled = true;
        return Outcome::Unterminated(survivor);
    }
    if let Err(killed) = owned.group_kill.clone() {
        return Outcome::Unterminated(format!("group {group} could not be killed: {killed}"));
    }
    let expiry = Instant::now() + PIPE_GRACE;
    loop {
        match group_members(&owned.tools, group) {
            Err(error) => {
                return Outcome::Unterminated(format!(
                    "group {group} could not be listed: {error}"
                ));
            }
            Ok(members) if members.is_empty() => return Outcome::TimedOut,
            Ok(members) if Instant::now() >= expiry => {
                return Outcome::Unterminated(format!("group {group} not emptied: {members:?}"));
            }
            Ok(_) => thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// `Ok` when a case's worker passed: it exited 0 and the checker reported nothing.
pub(super) fn judge(case: &str, outcome: &Outcome) -> Result<(), String> {
    match outcome {
        Outcome::TimedOut => Err(format!(
            "{case} timed out after {} s and the worker's process group was killed",
            DEADLINE.as_secs()
        )),
        Outcome::Unterminated(detail) => Err(format!(
            "{case} did not finish and its process group could not be ended: {detail}"
        )),
        Outcome::ReadFailed(detail) => Err(format!(
            "{case}: its diagnostics are incomplete, so the case cannot pass: {detail}"
        )),
        Outcome::Exited {
            code,
            stdout,
            stderr,
        } => {
            if stderr.contains(CHECKER_REPORT) {
                return Err(format!(
                    "{case}: the Main Thread Checker reported:\n{stderr}"
                ));
            }
            if let Some(line) = stderr.lines().find(|line| {
                VALIDATION_MARKERS
                    .iter()
                    .any(|marker| line.contains(marker))
            }) {
                return Err(format!(
                    "{case}: Metal validation reported: {line}\n{stderr}"
                ));
            }
            if *code == Some(0) {
                Ok(())
            } else {
                Err(format!(
                    "{case}: the worker ended with {code:?}; stdout {stdout:?}, stderr {stderr:?}"
                ))
            }
        }
    }
}

pub(super) fn run_case(name: &str, typing: bool) -> Result<(), String> {
    run_case_with_target(name, typing, presenter_group_for_case(name))
}

pub(super) fn run_case_with_target(name: &str, typing: bool, target: &str) -> Result<(), String> {
    let run = Run {
        deadline: DEADLINE,
        crash_on_report: true,
        typing,
    };
    let outcome = supervise(name, run, &Tools::system())?;
    if let Outcome::Exited { stdout, stderr, .. } = &outcome {
        let captured = format!("{stdout}\n{stderr}");
        let forwarded = activation_watch::forwarded_external_summaries(
            target,
            name,
            if typing { "typing" } else { "quiet" },
            &captured,
        );
        for line in &forwarded {
            println!("{line}");
        }
        if name.starts_with(FORWARDING_FIXTURE_PREFIX) {
            activation_watch::check_fixture_forwarding(
                target,
                name,
                if typing { "typing" } else { "quiet" },
                &forwarded,
            )?;
        }
    }
    judge(name, &outcome)
}

pub(super) fn presenter_group_for_case(name: &str) -> &'static str {
    match name {
        "external_forwarding_fixture_window_core" => return "metal.window-core",
        "external_forwarding_fixture_window_scene" => return "metal.window-scene",
        "external_forwarding_fixture_window_compat" => return "metal.window-compat",
        "external_forwarding_fixture_window_instanced" => return "metal.window-instanced",
        _ => {}
    }
    match case_set(name) {
        CaseSet::WindowCore => "metal.window-core",
        CaseSet::WindowScene => "metal.window-scene",
        CaseSet::WindowCompat => "metal.window-compat",
        CaseSet::WindowInstanced => "metal.window-instanced",
        CaseSet::Gpu => "metal.gpu",
    }
}

// -- The supervisor's own checks ----------------------------------------------------------------
