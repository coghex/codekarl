use super::process_control::{
    Drained, HELPER_BUDGET, Helper, HelperError, Outcome, Run, Tools, developer_dir,
    developer_path, drain, exited, finish_worker, helper_result, judge, members_of, read_all,
    reaped_within, run_helper, supervise,
};
use super::{
    AtomicUsize, CHECKER_REPORT, Command, DEADLINE, Duration, ExitStatus, Instant, Ordering,
    PIPE_GRACE, Path, PathBuf, REAP_GRACE, Read, Stdio, env, mpsc, thread,
};

/// A directory of fixture helper scripts, removed when dropped.
pub(super) struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = env::temp_dir().join(format!(
            "ck-window-cocoa-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&path).expect("a scratch directory");
        Self(path)
    }

    /// An executable script with this body.
    fn script(&self, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = self.0.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("a helper script");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("an executable helper script");
        path
    }

    /// A helper that records its pid in `pids/<name>` and then stalls (the `exec` leaves no child behind).
    fn stalled(&self, name: &str) -> (PathBuf, PathBuf) {
        let pid_file = self.0.join(format!("{name}.pid"));
        let script = self.script(
            name,
            &format!("echo $$ > '{}'\nexec /bin/sleep 60", pid_file.display()),
        );
        (script, pid_file)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Whether a stalled helper (this script, which records its pid in `pid_file`) is still running.
///
/// Under load the supervisor can kill the helper before its shell runs the line that records the pid
/// (or between that line's truncate and write). Such a helper never reached its `exec`, so a survivor
/// would still be the shell running the script: it is looked for by the script's unique path.
pub(super) fn running(script: &Path, pid_file: &Path) -> Result<bool, String> {
    let text = match std::fs::read_to_string(pid_file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("the helper's pid file could not be read: {error}")),
    };
    let pid = text.trim();
    if pid.is_empty() {
        return script_running(script);
    }
    // `kill -0` exits 0 only for a process that exists.
    pid_verdict(
        run_helper(Path::new("/bin/kill"), &["-0", pid], HELPER_BUDGET),
        pid,
    )
}

/// Whether process `pid` exists, from `kill -0`: success is yes and its own unsuccessful exit is no;
/// anything else (a read error, a stall, a failure to run) cannot tell and is an error.
pub(super) fn pid_verdict(result: Result<String, HelperError>, pid: &str) -> Result<bool, String> {
    match result {
        Ok(_) => Ok(true),
        Err(HelperError::Exit { .. }) => Ok(false),
        Err(error) => Err(format!(
            "could not tell whether process {pid} still runs: {error}"
        )),
    }
}

/// Whether some process runs this script, by its path; fails closed when that cannot be told.
pub(super) fn script_running(script: &Path) -> Result<bool, String> {
    script_running_with(Path::new("/usr/bin/pgrep"), script)
}

/// [`script_running`] with the `pgrep` to run (a fake one in the checks of its error handling).
pub(super) fn script_running_with(pgrep: &Path, script: &Path) -> Result<bool, String> {
    let path = script.display().to_string();
    // `-f` takes an extended regular expression over the whole command line (`/bin/sh <script>` for a
    // shell script), so the path is matched literally and whole. Run directly (no shell wrapper), the
    // pattern is only in pgrep's own arguments, and pgrep never matches itself.
    let mut pattern = String::from("^(/bin/sh )?");
    for character in path.chars() {
        if "\\.^$|?*+()[]{}".contains(character) {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern.push_str("( |$)");
    pgrep_verdict(
        run_helper(pgrep, &["-f", "--", &pattern], HELPER_BUDGET),
        &path,
    )
}

/// What `pgrep` said: it exits 0 when a process matches and 1 when none does, and otherwise on an error.
/// Only a complete read of an exit of 1 is "none"; an output that could not be read is an error.
pub(super) fn pgrep_verdict(
    result: Result<String, HelperError>,
    path: &str,
) -> Result<bool, String> {
    match result {
        Ok(_) => Ok(true),
        Err(HelperError::Exit { code: Some(1), .. }) => Ok(false),
        Err(error) => Err(format!("could not tell whether {path} still runs: {error}")),
    }
}

/// A hanging worker is killed and reaped at its deadline, and leaves no process behind.
pub(super) fn check_a_hung_worker_is_killed() -> Result<(), String> {
    let run = Run {
        deadline: Duration::from_secs(2),
        crash_on_report: true,
        typing: false,
    };
    match supervise("hang", run, &Tools::system())? {
        Outcome::TimedOut => Ok(()),
        other => Err(format!(
            "a hung worker should time out cleanly, got {other:?}"
        )),
    }
}

/// The checker is live in the worker: an `AppKit` call off the main thread is reported, and with
/// crash-on-report the worker does not end successfully.
pub(super) fn check_the_checker_reports_a_violation() -> Result<(), String> {
    let mut run = Run {
        deadline: DEADLINE,
        crash_on_report: false,
        typing: false,
    };
    let stderr = match supervise("checker_control", run, &Tools::system())? {
        Outcome::Exited { stderr, .. } => stderr,
        Outcome::ReadFailed(detail) => {
            return Err(format!(
                "the control worker's diagnostics could not be read: {detail}"
            ));
        }
        other => return Err(format!("the control worker did not exit: {other:?}")),
    };
    if !stderr.contains(CHECKER_REPORT) {
        return Err(format!(
            "the checker reported nothing for a call off the main thread; stderr {stderr:?}"
        ));
    }
    run.crash_on_report = true;
    match supervise("checker_control", run, &Tools::system())? {
        Outcome::Exited { code: Some(0), .. } => {
            Err("with crash-on-report the control worker still ended successfully".to_owned())
        }
        Outcome::Exited { .. } => Ok(()),
        Outcome::ReadFailed(detail) => Err(format!(
            "the crashing control worker's diagnostics could not be read: {detail}"
        )),
        other => Err(format!(
            "the crashing control worker did not exit: {other:?}"
        )),
    }
}

/// The longest the faulty-helper checks may take: the worker's deadline, a helper's budget, its reap and
/// pipe waits, and a margin.
pub(super) const FAULT_BOUND: Duration = Duration::from_secs(14);

/// A stalled or failing `ps` after a hung worker's deadline is a bounded, reported failure (not an empty
/// group), within `FAULT_BOUND`, and leaves neither the worker nor the helper running.
pub(super) fn check_a_faulty_process_list_is_bounded_and_fails_closed() -> Result<(), String> {
    let scratch = Scratch::new();
    let (stalled, pid_file) = scratch.stalled("stalled-ps");
    let failing = scratch.script("failing-ps", "exit 1");
    for (label, ps) in [("stalled", stalled.clone()), ("failing", failing)] {
        let tools = Tools {
            ps,
            ..Tools::system()
        };
        let run = Run {
            deadline: Duration::from_secs(2),
            crash_on_report: true,
            typing: false,
        };
        let started = Instant::now();
        let outcome = supervise("hang", run, &tools)?;
        let took = started.elapsed();
        match outcome {
            Outcome::Unterminated(detail) if detail.contains("could not be listed") => {}
            other => {
                return Err(format!(
                    "a {label} process list must be a reported failure, got {other:?}"
                ));
            }
        }
        if took > FAULT_BOUND {
            return Err(format!(
                "a {label} process list took {took:?}, over {FAULT_BOUND:?}"
            ));
        }
    }
    if running(&stalled, &pid_file)? {
        return Err("the stalled process-list helper is still running".to_owned());
    }
    // The worker itself was ended: nothing of that run is left in a group the system tools can see.
    Ok(())
}

/// A stalled `kill` helper (and a failing shell fallback) cannot stall the supervisor either.
pub(super) fn check_a_stalled_kill_helper_is_bounded() -> Result<(), String> {
    let scratch = Scratch::new();
    let (stalled, pid_file) = scratch.stalled("stalled-kill");
    let failing = scratch.script("failing-shell", "exit 1");
    let tools = Tools {
        kill: stalled.clone(),
        shell: failing,
        ..Tools::system()
    };
    let run = Run {
        deadline: Duration::from_secs(2),
        crash_on_report: true,
        typing: false,
    };
    let started = Instant::now();
    let outcome = supervise("hang", run, &tools)?;
    let took = started.elapsed();
    if !matches!(&outcome, Outcome::Unterminated(detail) if detail.contains("could not be killed"))
    {
        return Err(format!(
            "a stalled kill helper must be reported, got {outcome:?}"
        ));
    }
    if took > FAULT_BOUND * 2 {
        return Err(format!("a stalled kill helper took {took:?}"));
    }
    if running(&stalled, &pid_file)? {
        return Err("the stalled kill helper is still running".to_owned());
    }
    Ok(())
}

/// A stalled `xcode-select` is a bounded error, and its helper is gone.
pub(super) fn check_a_stalled_xcode_select_is_bounded() -> Result<(), String> {
    let scratch = Scratch::new();
    let (stalled, pid_file) = scratch.stalled("stalled-xcode-select");
    let tools = Tools {
        xcode_select: stalled.clone(),
        ..Tools::system()
    };
    let started = Instant::now();
    let result = developer_dir(None, &tools);
    let took = started.elapsed();
    if result.is_ok() {
        return Err("a stalled xcode-select must be an error".to_owned());
    }
    if took > HELPER_BUDGET + REAP_GRACE + PIPE_GRACE {
        return Err(format!("a stalled xcode-select took {took:?}"));
    }
    if running(&stalled, &pid_file)? {
        return Err("the stalled xcode-select is still running".to_owned());
    }
    Ok(())
}

/// A helper killed before it recorded its pid is looked for by its script's path: none is found for a
/// script nothing runs (and a missing pid file uses that), and one is found while the script runs.
pub(super) fn check_a_helper_without_a_pid_is_found_by_its_script() -> Result<(), String> {
    let scratch = Scratch::new();
    // No `exec` and no child: the shell itself keeps running the script, as a helper killed before its
    // first line would, and killing it leaves nothing behind.
    let script = scratch.script("looping", "while :; do :; done");
    let pid_file = scratch.0.join("looping.pid");
    if running(&script, &pid_file)? {
        return Err("a script nothing runs was reported running".to_owned());
    }
    let child = Command::new(&script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("the looping script could not start: {error}"))?;
    let mut helper = Helper {
        child,
        settled: false,
    };
    // pgrep sees the process once it has executed the script (bounded: the shell starts at once).
    let expiry = Instant::now() + HELPER_BUDGET;
    let mut seen = false;
    while !seen && Instant::now() < expiry {
        seen = running(&script, &pid_file)?;
        if !seen {
            thread::sleep(Duration::from_millis(20));
        }
    }
    let _ = helper.child.kill();
    if reaped_within(&mut helper.child, REAP_GRACE).map_err(|error| error.to_string())? {
        helper.settled = true;
    } else {
        return Err("the looping script could not be reaped".to_owned());
    }
    if !seen {
        return Err("a running script was not found by its path".to_owned());
    }
    if running(&script, &pid_file)? {
        return Err("a killed and reaped script was still reported running".to_owned());
    }
    // An empty pid file takes the same path.
    std::fs::write(&pid_file, "").map_err(|error| error.to_string())?;
    if running(&script, &pid_file)? {
        return Err("an empty pid file was reported running".to_owned());
    }
    // A pgrep that fails or stalls is an error, never "not running".
    let failing = scratch.script("failing-pgrep", "exit 2");
    if script_running_with(&failing, &script).is_ok() {
        return Err("a failing pgrep was taken as an answer".to_owned());
    }
    let (stalled, _) = scratch.stalled("stalled-pgrep");
    if script_running_with(&stalled, &script).is_ok() {
        return Err("a stalled pgrep was taken as an answer".to_owned());
    }
    Ok(())
}

/// A reader that yields `prefix` and then fails (at once when the prefix is empty): what a pipe that breaks
/// mid-read does, which no real helper can be made to do on demand.
pub(super) struct FailingRead {
    prefix: &'static [u8],
}

impl Read for FailingRead {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.prefix.is_empty() {
            return Err(std::io::Error::other("injected read failure"));
        }
        let taken = self.prefix.len().min(buffer.len());
        buffer[..taken].copy_from_slice(&self.prefix[..taken]);
        self.prefix = &self.prefix[taken..];
        Ok(taken)
    }
}

/// What reading a stream that fails after `prefix` gives.
pub(super) fn failing(prefix: &'static [u8]) -> Drained {
    read_all(Some(FailingRead { prefix }))
}

/// The wait status of a process that exited with `code`.
pub(super) fn exit_status(code: i32) -> ExitStatus {
    use std::os::unix::process::ExitStatusExt;
    ExitStatus::from_raw(code << 8)
}

/// The two shapes of a read failure: before any byte, and after a prefix that looks clean.
pub(super) const FAILURE_SHAPES: [&[u8]; 2] = [b"", b"1 1\n2 2\n"];

/// A read failure on either stream of a worker fails its case, even for a zero status and streams that
/// look clean, and the failure names the stream and the error.
pub(super) fn check_a_read_failure_fails_a_worker() -> Result<(), String> {
    for prefix in FAILURE_SHAPES {
        for (stream, outcome) in [
            (
                "stdout",
                exited(Some(0), failing(prefix), Ok(String::new())),
            ),
            (
                "stderr",
                exited(Some(0), Ok(String::new()), failing(prefix)),
            ),
        ] {
            let Outcome::ReadFailed(detail) = &outcome else {
                return Err(format!(
                    "a failed {stream} read after {} bytes gave {outcome:?}",
                    prefix.len()
                ));
            };
            if !detail.contains(stream) || !detail.contains("injected read failure") {
                return Err(format!(
                    "the failure does not name {stream} and the error: {detail}"
                ));
            }
            match judge("control", &outcome) {
                Err(message)
                    if message.contains(stream) && message.contains("injected read failure") => {}
                other => {
                    return Err(format!(
                        "a failed {stream} read must fail the case and say so, got {other:?}"
                    ));
                }
            }
        }
    }
    let both = exited(Some(0), failing(b""), failing(b"x\n"));
    match &both {
        Outcome::ReadFailed(detail) if detail.contains("stdout") && detail.contains("stderr") => {}
        other => {
            return Err(format!(
                "two failed reads must both be named, got {other:?}"
            ));
        }
    }
    // The real reader thread hands the failure over as a failure, with how much it had read.
    let received = drain(Some(FailingRead { prefix: b"abc" }))
        .map_err(|error| error.to_string())?
        .recv_timeout(PIPE_GRACE)
        .map_err(|error| format!("the reader sent nothing: {error}"))?;
    match received {
        Err(error)
            if error.contains("injected read failure") && error.contains("after 3 bytes") => {}
        other => {
            return Err(format!(
                "the reader thread must send the failure, got {other:?}"
            ));
        }
    }
    // Controls: clean streams still pass, and a clean checker report is still the checker's.
    judge(
        "control",
        &exited(Some(0), Ok("fine\n".to_owned()), Ok(String::new())),
    )?;
    match judge(
        "control",
        &exited(
            Some(0),
            Ok(String::new()),
            Ok(format!("{CHECKER_REPORT}: a violation")),
        ),
    ) {
        Err(message) if message.contains(CHECKER_REPORT) => Ok(()),
        other => Err(format!(
            "a checker report must still fail the case, got {other:?}"
        )),
    }
}

/// The step `supervise` takes once the worker has exited, with a zero status and one stream that fails.
pub(super) fn check_the_exit_step_fails_on_a_read_failure() -> Result<(), String> {
    // The step `supervise` takes when the worker has exited, with a zero status. The kill helpers do
    // nothing, so no real process group is touched.
    let scratch = Scratch::new();
    let marker = scratch.0.join("kill-called");
    let harmless = scratch.script("kill-nothing", &format!("touch '{}'", marker.display()));
    let tools = Tools {
        kill: harmless.clone(),
        shell: harmless,
        ..Tools::system()
    };
    let group = 4_000_000;
    for prefix in FAILURE_SHAPES {
        let bad = || drain(Some(FailingRead { prefix })).map_err(|error| error.to_string());
        let clean = || drain(Some(&b"fine\n"[..])).map_err(|error| error.to_string());
        for (stream, outcome) in [
            (
                "stdout",
                finish_worker(Some(0), &bad()?, &clean()?, &tools, group),
            ),
            (
                "stderr",
                finish_worker(Some(0), &clean()?, &bad()?, &tools, group),
            ),
        ] {
            match &outcome {
                Outcome::ReadFailed(detail)
                    if detail.contains(stream) && detail.contains("injected read failure") => {}
                other => {
                    return Err(format!(
                        "a worker that exited 0 with a failed {stream} read gave {other:?}"
                    ));
                }
            }
        }
    }
    if !marker.exists() {
        return Err("a read failure did not end the worker's group as well".to_owned());
    }
    std::fs::remove_file(&marker).map_err(|error| error.to_string())?;
    let clean = |text: &'static [u8]| drain(Some(text)).map_err(|error| error.to_string());
    let outcome = finish_worker(Some(0), &clean(b"out\n")?, &clean(b"")?, &tools, group);
    match outcome {
        Outcome::Exited {
            code: Some(0),
            stdout,
            ..
        } if stdout == "out\n" => {}
        other => return Err(format!("a worker with clean streams gave {other:?}")),
    }
    if marker.exists() {
        return Err("a worker with clean streams had its group killed".to_owned());
    }
    Ok(())
}

/// A worker that exited with one stream failing to be read and the other unable to finish (held open past
/// the pipe grace, or its reader gone): the read error is still reported, with its stream and error text.
pub(super) fn check_a_read_error_survives_a_sibling_that_cannot_finish() -> Result<(), String> {
    let scratch = Scratch::new();
    let harmless = scratch.script("kill-nothing", "exit 0");
    let tools = Tools {
        kill: harmless.clone(),
        shell: harmless,
        ..Tools::system()
    };
    let group = 4_000_000;
    for bad_is_stdout in [true, false] {
        for prefix in FAILURE_SHAPES {
            for held_open in [false, true] {
                let bad = drain(Some(FailingRead { prefix })).map_err(|error| error.to_string())?;
                let (sender, sibling) = mpsc::channel::<Drained>();
                // Held open: the sender lives through the call and sends nothing. Disconnected: it is gone.
                let kept = held_open.then_some(sender);
                let (stdout, stderr) = if bad_is_stdout {
                    (&bad, &sibling)
                } else {
                    (&sibling, &bad)
                };
                let stream = if bad_is_stdout { "stdout" } else { "stderr" };
                let outcome = finish_worker(Some(0), stdout, stderr, &tools, group);
                drop(kept);
                let after = format!("after {} bytes", prefix.len());
                match &outcome {
                    Outcome::ReadFailed(detail)
                        if detail.contains(&format!("the worker's {stream} could not be read"))
                            && detail.contains("injected read failure")
                            && detail.contains(&after)
                            && detail.contains("did not finish") => {}
                    other => {
                        return Err(format!(
                            "a failed {stream} read ({after}) with its sibling {} gave {other:?}",
                            if held_open {
                                "held open"
                            } else {
                                "disconnected"
                            }
                        ));
                    }
                }
                match judge("control", &outcome) {
                    Err(message)
                        if message.contains(stream)
                            && message.contains("injected read failure") => {}
                    other => {
                        return Err(format!(
                            "the case must fail naming the {stream} read error, got {other:?}"
                        ));
                    }
                }
            }
        }
    }
    // Control: with no read error, a sibling held open is still the pipes-held-open failure.
    let (_sender, open) = mpsc::channel::<Drained>();
    let clean = drain(Some(&b"fine\n"[..])).map_err(|error| error.to_string())?;
    match finish_worker(Some(0), &clean, &open, &tools, group) {
        Outcome::Unterminated(detail) if detail.contains("kept its output pipes open") => Ok(()),
        other => Err(format!("a held-open stream alone gave {other:?}")),
    }
}

/// A read failure never makes a helper's answer: a listing that would look empty or complete if truncated,
/// a developer directory, a symbol list, `pgrep`'s "no match" and `kill -0`'s "no process" are all errors.
pub(super) fn check_a_read_failure_is_never_a_helper_answer() -> Result<(), String> {
    for prefix in FAILURE_SHAPES {
        let shape = format!("after {} bytes", prefix.len());
        let result = helper_result("ps", exit_status(0), failing(prefix));
        match &result {
            Err(HelperError::Read { name, error })
                if name == "ps" && error.contains("injected read failure") => {}
            other => return Err(format!("a ps read failure {shape} gave {other:?}")),
        }
        let text = result
            .as_ref()
            .err()
            .map(ToString::to_string)
            .unwrap_or_default();
        if !text.contains("ps") || !text.contains("injected read failure") {
            return Err(format!(
                "the reported error does not name the helper and the error: {text}"
            ));
        }
        if let Ok(members) = members_of(result, 7) {
            return Err(format!(
                "a partial listing {shape} gave the group {members:?}"
            ));
        }
        let developer = developer_path(helper_result(
            "xcode-select",
            exit_status(0),
            failing(prefix),
        ));
        if developer.is_ok() {
            return Err(format!(
                "a partial developer directory {shape} was taken: {developer:?}"
            ));
        }
        let symbols = helper_result("nm", exit_status(0), failing(prefix));
        if symbols.is_ok() {
            return Err(format!(
                "a partial symbol list {shape} was taken: {symbols:?}"
            ));
        }
        for code in [0, 1] {
            let pgrep = pgrep_verdict(
                helper_result("pgrep", exit_status(code), failing(prefix)),
                "/x",
            );
            if pgrep.is_ok() {
                return Err(format!(
                    "pgrep exit {code} with a read failure {shape} gave {pgrep:?}"
                ));
            }
            let kill = pid_verdict(
                helper_result("kill", exit_status(code), failing(prefix)),
                "1",
            );
            if kill.is_ok() {
                return Err(format!(
                    "kill -0 exit {code} with a read failure {shape} gave {kill:?}"
                ));
            }
        }
    }
    Ok(())
}

/// The positive controls: a helper read to its end, including an empty listing and the exit statuses that
/// mean something, is still an answer, through the real helper runner as well.
pub(super) fn check_clean_helper_output_is_still_an_answer() -> Result<(), String> {
    let listing = |text: &str, group| {
        members_of(
            helper_result("ps", exit_status(0), Ok(text.to_owned())),
            group,
        )
    };
    if listing("1 7\n2 7\n3 9\n", 7) != Ok(vec![1, 2]) {
        return Err("a complete listing did not give its members".to_owned());
    }
    if listing("", 7) != Ok(Vec::new()) {
        return Err("a complete empty listing is an empty group".to_owned());
    }
    let pgrep = |code| {
        pgrep_verdict(
            helper_result("pgrep", exit_status(code), Ok(String::new())),
            "/x",
        )
    };
    if pgrep(0) != Ok(true) || pgrep(1) != Ok(false) || pgrep(2).is_ok() {
        return Err("pgrep's complete answers (0 yes, 1 no, other an error) changed".to_owned());
    }
    let kill = |code| {
        pid_verdict(
            helper_result("kill", exit_status(code), Ok(String::new())),
            "1",
        )
    };
    if kill(0) != Ok(true) || kill(1) != Ok(false) {
        return Err("kill -0's complete answers changed".to_owned());
    }
    let printed = developer_path(helper_result(
        "xcode-select",
        exit_status(0),
        Ok("/Applications/Xcode.app/Contents/Developer\n".to_owned()),
    ));
    if printed != Ok(PathBuf::from("/Applications/Xcode.app/Contents/Developer")) {
        return Err(format!(
            "a complete developer directory changed: {printed:?}"
        ));
    }
    let scratch = Scratch::new();
    let speaks = scratch.script("speaks", "printf '4 7\\n'");
    match run_helper(&speaks, &[], HELPER_BUDGET) {
        Ok(text) if text == "4 7\n" => {}
        other => return Err(format!("a helper that prints and exits 0 gave {other:?}")),
    }
    let silent = scratch.script("silent-exit-1", "exit 1");
    match run_helper(&silent, &[], HELPER_BUDGET) {
        Err(HelperError::Exit { code: Some(1), .. }) => Ok(()),
        other => Err(format!("a helper that exits 1 gave {other:?}")),
    }
}

/// The library carries none of the test support: its archive has the presenter's symbols and no `ck_t_`
/// or bindless-probe function; the test archive has both support families.
pub(super) fn check_test_support_is_not_in_the_library() -> Result<(), String> {
    let nm = Path::new("/usr/bin/nm");
    let library = run_helper(nm, &["-g", env!("CK_METAL_ARCHIVE")], HELPER_BUDGET)?;
    let testing = run_helper(nm, &["-g", env!("CK_METAL_TESTING_ARCHIVE")], HELPER_BUDGET)?;
    if !library.contains("_ck_pr_frame") || !library.contains("_ck_metal_create") {
        return Err("the library archive does not have the presenter's symbols".to_owned());
    }
    if library.contains("ck_t_") || library.contains("_ck_test_bindless_") {
        return Err("the library archive contains presenter or bindless test support".to_owned());
    }
    if !testing.contains("_ck_t_install_input_filter")
        || !testing.contains("_ck_t_start_typist")
        || !testing.contains("_ck_t_set_rig_layer")
        || !testing.contains("_ck_t_print_minimise_diagnostics")
        || !testing.contains("_ck_t_rig_is_miniaturized")
        || !testing.contains("_ck_test_bindless_probe_new")
        || !testing.contains("_ck_test_bindless_table_entry")
        || !testing.contains("_ck_test_bindless_table_length")
    {
        return Err(
            "the test support archive lacks its presenter or bindless probe helpers".to_owned(),
        );
    }
    if testing.contains("_ck_pr_") || testing.contains("_ck_metal_") {
        return Err("the test support archive repeats the library".to_owned());
    }
    Ok(())
}
