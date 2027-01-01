use std::{
    env,
    ffi::OsString,
    fs,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    thread,
    time::{Duration, Instant},
};

use super::supervisor::{
    drain, group_emptied, group_members, kill_group, reaped_within, supervise,
};
use super::{
    BLOCK_VARIABLE, DEADLINE, DEADLINE_VARIABLE, EXIT_GPU_UNAVAILABLE, EXIT_LAYERS_MISSING,
    FULL_SPEC_VARIABLE, GROUP_FILE_VARIABLE, KILL_VARIABLE, Mode, NESTED_FLAG, Outcome, PIPE_GRACE,
    Setup, Termination, Verdict, deadline, judge,
};

/// A fixture check of the supervisor itself: `Ok` when it behaves, else what went wrong.
pub(super) type Check = fn() -> Result<(), String>;

/// A blocked worker is killed at the deadline, reaped, reported as timed out and fails in both modes.
pub(super) fn check_timeout_kills_the_group() -> Result<(), String> {
    let short = Duration::from_millis(500);
    timed_out_with(Termination::Normal, short)
}

/// Runs the blocking worker to a timeout with the given termination commands and checks the result:
/// named timeout, group empty, a failure in both modes.
fn timed_out_with(termination: Termination, short: Duration) -> Result<(), String> {
    let outcome = supervise(&Setup {
        extra: &[(BLOCK_VARIABLE, "1")],
        ..Setup::new(short, termination)
    })
    .map_err(|error| error.to_string())?;
    let Outcome::TimedOut { group } = outcome else {
        return Err(format!("expected a timeout, got {outcome:?}"));
    };
    let expiry = Instant::now() + Duration::from_secs(5);
    while !group_members(group).is_empty() {
        if Instant::now() >= expiry {
            return Err(format!(
                "processes survive in group {group}: {:?}",
                group_members(group)
            ));
        }
        thread::sleep(Duration::from_millis(20));
    }
    for mode in [Mode::Normal, Mode::Full] {
        match judge(&outcome, mode, short) {
            Verdict::Failed(message) if message.contains("timed out after") => {}
            other => {
                return Err(format!(
                    "a timeout must fail in {mode:?} mode, got {other:?}"
                ));
            }
        }
    }
    Ok(())
}

/// With the first termination command missing, the fallback still ends the group.
pub(super) fn check_fallback_termination_works() -> Result<(), String> {
    timed_out_with(Termination::PrimaryBroken, Duration::from_millis(500))
}

/// When no termination command works, the supervisor still reaps the worker, gives up within a bound
/// and reports a failure naming the survivors; the fixture then kills them itself.
pub(super) fn check_unkillable_group_is_bounded() -> Result<(), String> {
    let started = Instant::now();
    let outcome = supervise(&Setup {
        extra: &[(BLOCK_VARIABLE, "1")],
        ..Setup::new(Duration::from_millis(500), Termination::Disabled)
    })
    .map_err(|error| error.to_string())?;
    let elapsed = started.elapsed();
    let Outcome::Unterminated { group, detail } = &outcome else {
        return Err(format!("expected an unterminated group, got {outcome:?}"));
    };
    let survivors = group_members(*group);
    // Clean up with a working command whatever the checks below find.
    let cleaned = kill_group(*group, Termination::Normal);
    let emptied = group_emptied(*group);
    if elapsed > Duration::from_millis(500) + PIPE_GRACE * 2 {
        return Err(format!("the supervisor was not bounded: {elapsed:?}"));
    }
    if survivors.is_empty() || !detail.contains("not emptied") {
        return Err(format!("survivors {survivors:?}, detail {detail:?}"));
    }
    if cleaned.is_err() || emptied.is_err() {
        return Err(format!(
            "the fixture could not clean up: {cleaned:?}, {emptied:?}"
        ));
    }
    match judge(&outcome, Mode::Normal, DEADLINE) {
        Verdict::Failed(_) => Ok(()),
        other => Err(format!("an unterminated group must fail, got {other:?}")),
    }
}

/// A native interposer for the fixtures: inside the process that loads it, `kill(pid > 0, SIGKILL)`
/// fails with EPERM, as a security product that denies the signal would. Process-group and
/// SIGTERM kills are untouched.
const DENY_KILL_C: &str = r#"
#include <errno.h>
#include <signal.h>
#include <sys/types.h>
static int denied_kill(pid_t pid, int sig) {
    if (pid > 0 && sig == SIGKILL) { errno = EPERM; return -1; }
    return kill(pid, sig);
}
__attribute__((used)) static struct { const void *replacement; const void *original; } interposed
    __attribute__((section("__DATA,__interpose"))) = { (const void *)denied_kill, (const void *)kill };
"#;

/// A scratch directory removed when it goes out of scope.
struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Result<Self, String> {
        let path = env::temp_dir().join(format!("ck-gpu-probe-{}-{label}", std::process::id()));
        fs::create_dir(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0); // a leftover scratch directory is harmless
    }
}

fn compile_interposer(directory: &Path) -> Result<PathBuf, String> {
    let source = directory.join("deny_kill.c");
    let library = directory.join("deny_kill.dylib");
    fs::write(&source, DENY_KILL_C).map_err(|error| error.to_string())?;
    let output = Command::new("/usr/bin/cc")
        .args(["-dynamiclib", "-o"])
        .arg(&library)
        .arg(&source)
        .output()
        .map_err(|error| format!("cc could not run: {error}"))?;
    if output.status.success() {
        Ok(library)
    } else {
        Err(format!(
            "the interposer did not compile: {}",
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

/// The nested supervisor a fixture starts: the blocking worker under the deadline given by the
/// environment, with the kill fault the environment selects; it prints how the worker ended.
pub(super) fn nested() -> ExitCode {
    let (deadline, termination) = match (deadline(), Termination::from_env()) {
        (Ok(deadline), Ok(termination)) => (deadline, termination),
        (Err(message), _) | (_, Err(message)) => {
            eprintln!("gpu_probe: {message}");
            return ExitCode::FAILURE;
        }
    };
    let file = env::var_os(GROUP_FILE_VARIABLE).map(PathBuf::from);
    let setup = Setup {
        extra: &[(BLOCK_VARIABLE, "1")],
        group_file: file.as_deref(),
        ..Setup::new(deadline, termination)
    };
    match supervise(&setup) {
        Ok(outcome) => {
            println!("{outcome:?}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("supervisor error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// How long a nested supervisor may take in a fixture before it counts as unbounded.
const NESTED_BOUND: Duration = Duration::from_secs(6);

/// Runs the blocking worker under a nested supervisor whose direct `SIGKILL` of the worker is denied
/// (EPERM) by a native interposer, with the given group termination. The nested supervisor must end
/// within `NESTED_BOUND` and say `expected`; the fixture then removes any survivor itself.
fn denied_direct_kill(
    termination: Termination,
    expected: &[&str],
    survives: bool,
) -> Result<(), String> {
    let scratch = Scratch::new("deny")?;
    let library = compile_interposer(&scratch.0)?;
    let group_file = scratch.0.join("group");
    let mut command = Command::new(env::current_exe().map_err(|error| error.to_string())?);
    command
        .arg(NESTED_FLAG)
        .env("DYLD_INSERT_LIBRARIES", &library)
        .env(DEADLINE_VARIABLE, "500")
        .env(GROUP_FILE_VARIABLE, &group_file)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if termination == Termination::Disabled {
        command.env(KILL_VARIABLE, "none");
    } else {
        command.env_remove(KILL_VARIABLE);
    }
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let stdout = drain(child.stdout.take(), false).map_err(|error| error.to_string())?;
    let started = Instant::now();
    let bounded = reaped_within(&mut child, NESTED_BOUND).map_err(|error| error.to_string())?;
    let elapsed = started.elapsed();
    if !bounded {
        let _ = child.kill();
        let _ = child.try_wait();
    }
    let report = stdout.recv_timeout(PIPE_GRACE).unwrap_or_default();
    // Whatever happened, find the worker's group and remove every survivor ourselves.
    let group = fs::read_to_string(&group_file)
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
        .ok_or_else(|| {
            format!("the nested supervisor never started a worker; it said {report:?}")
        })?;
    let survivors = group_members(group);
    let cleaned = if survivors.is_empty() {
        Ok(()) // nothing left to remove
    } else {
        kill_group(group, Termination::Normal)
    };
    let emptied = group_emptied(group);
    if !bounded {
        return Err(format!(
            "the supervisor was still waiting after {elapsed:?} with the direct kill denied"
        ));
    }
    if cleaned.is_err() || emptied.is_err() {
        return Err(format!(
            "the fixture could not clean up: {cleaned:?}, {emptied:?}"
        ));
    }
    for fragment in expected {
        if !report.contains(fragment) {
            return Err(format!("expected {fragment:?} in {report:?}"));
        }
    }
    if survivors.contains(&group) != survives {
        return Err(format!(
            "worker {group} should {}have survived; members {survivors:?}",
            if survives { "" } else { "not " }
        ));
    }
    Ok(())
}

/// The direct kill of the worker is denied and no group kill works: the worker stays alive, and the
/// supervisor must give up within a bound with a failure naming that worker, not wait past the
/// deadline for ever.
pub(super) fn check_denied_direct_kill_is_bounded() -> Result<(), String> {
    denied_direct_kill(
        Termination::Disabled,
        &["Unterminated", "is still running after the kill attempts"],
        true,
    )
}

/// The direct kill is denied but the group kill works: the worker is ended and reaped anyway.
pub(super) fn check_group_kill_covers_a_denied_direct_kill() -> Result<(), String> {
    denied_direct_kill(Termination::Normal, &["TimedOut"], false)
}

/// Starting a drain thread fails right after the worker was spawned: the error is returned and the
/// worker is already owned, so it is ended instead of being left running.
pub(super) fn check_failure_after_spawn_leaves_no_worker() -> Result<(), String> {
    let scratch = Scratch::new("drain")?;
    let group_file = scratch.0.join("group");
    let result = supervise(&Setup {
        extra: &[(BLOCK_VARIABLE, "1")],
        drain_fails: true,
        group_file: Some(&group_file),
        ..Setup::new(Duration::from_secs(30), Termination::Normal)
    });
    let group = fs::read_to_string(&group_file)
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
        .ok_or("the worker was never started")?;
    let expiry = Instant::now() + Duration::from_secs(5);
    let mut members = group_members(group);
    while !members.is_empty() && Instant::now() < expiry {
        thread::sleep(Duration::from_millis(20));
        members = group_members(group);
    }
    if !members.is_empty() {
        let _ = kill_group(group, Termination::Normal); // do not leave it behind
        return Err(format!(
            "the worker's group survives the failure: {members:?}"
        ));
    }
    match result {
        Err(error) if error.to_string().contains("injected") => Ok(()),
        other => Err(format!("expected the injected error, got {other:?}")),
    }
}

/// A `CK_REQUIRE_FULL_SPEC` value that is not valid Unicode stops this executable at once, naming the
/// variable, instead of selecting normal mode.
pub(super) fn check_undecodable_value_is_rejected() -> Result<(), String> {
    let output = Command::new(env::current_exe().map_err(|error| error.to_string())?)
        .env(
            FULL_SPEC_VARIABLE,
            OsString::from_vec(vec![0x66, 0xff, 0x6f]),
        )
        .output()
        .map_err(|error| error.to_string())?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    if output.status.success() || !stderr.contains(FULL_SPEC_VARIABLE) || !output.stdout.is_empty()
    {
        return Err(format!(
            "expected an immediate failure naming the variable; got {:?}, stdout {:?}, stderr {stderr:?}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout)
        ));
    }
    Ok(())
}

/// Without the validation layers the worker stops before any device exists.
pub(super) fn check_layers_are_required() -> Result<(), String> {
    let outcome = supervise(&Setup {
        layers: false,
        ..Setup::new(Duration::from_secs(10), Termination::Normal)
    })
    .map_err(|error| error.to_string())?;
    let Outcome::Exited { code, stderr, .. } = &outcome else {
        return Err(format!("expected an exit, got {outcome:?}"));
    };
    if *code != Some(i32::from(EXIT_LAYERS_MISSING)) || !stderr.contains("before any device exists")
    {
        return Err(format!("worker without the layers: {outcome:?}"));
    }
    match judge(&outcome, Mode::Normal, DEADLINE) {
        Verdict::Failed(_) => Ok(()),
        other => Err(format!("a missing layer must fail, got {other:?}")),
    }
}

/// How each worker status is judged in each mode.
pub(super) fn check_verdicts() -> Result<(), String> {
    let exited = |code| Outcome::Exited {
        code: Some(code),
        stdout: String::new(),
        stderr: "no GPU".to_owned(),
    };
    let table = [
        (0, Verdict::Passed, Verdict::Passed),
        (
            i32::from(EXIT_GPU_UNAVAILABLE),
            Verdict::Skipped("GPU unavailable: no GPU".to_owned()),
            Verdict::Failed("GPU unavailable: no GPU".to_owned()),
        ),
    ];
    for (code, normal, full) in table {
        let outcome = exited(code);
        if judge(&outcome, Mode::Normal, DEADLINE) != normal
            || judge(&outcome, Mode::Full, DEADLINE) != full
        {
            return Err(format!("status {code} is judged wrongly"));
        }
    }
    for code in [1, 2, 3, 139] {
        for mode in [Mode::Normal, Mode::Full] {
            if !matches!(judge(&exited(code), mode, DEADLINE), Verdict::Failed(_)) {
                return Err(format!("status {code} must fail in {mode:?} mode"));
            }
        }
    }
    let unterminated = Outcome::Unterminated {
        group: 1,
        detail: "survivors".to_owned(),
    };
    for mode in [Mode::Normal, Mode::Full] {
        if !matches!(judge(&unterminated, mode, DEADLINE), Verdict::Failed(_)) {
            return Err(format!("an unended group must fail in {mode:?} mode"));
        }
    }
    let signalled = Outcome::Exited {
        code: None,
        stdout: String::new(),
        stderr: String::new(),
    };
    if !matches!(
        judge(&signalled, Mode::Normal, DEADLINE),
        Verdict::Failed(_)
    ) {
        return Err("a crash must fail".to_owned());
    }
    Ok(())
}
