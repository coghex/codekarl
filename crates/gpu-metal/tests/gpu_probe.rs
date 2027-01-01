//! The native GPU probe under Metal validation, run as a supervisor and a worker from this one
//! executable (`harness = false`, so its results appear in plain `cargo test` output).
//!
//! The supervisor starts this executable again as the worker, in its own process group and with
//! `MTL_DEBUG_LAYER=1` and `MTL_SHADER_VALIDATION=1` in the worker's environment from the first
//! instant, so no Metal object exists before they apply. The worker asserts both variables, only then
//! creates a `Device`, runs the probe and checks all 64 values. The supervisor gives the worker 30 s:
//! on expiry it kills the worker's process group, reaps it and fails the case, in every mode.
//!
//! The worker exits 0 on success, 77 when no GPU is available, 2 when a validation variable is
//! missing and 1 for anything else. `CK_REQUIRE_FULL_SPEC=1` turns "GPU unavailable" from a visible
//! skip into a failure; a timeout, a missing variable and a wrong value fail in every mode. Two
//! always-run fixtures check the supervisor itself (a blocked worker is killed and leaves no process
//! behind; a worker without the variables stops before any device exists).
//!
//! Every wait on the worker is bounded: if the worker cannot be killed (a kill that is denied, a
//! missing kill command) the supervisor gives up after `REAP_GRACE` per attempt and fails the case,
//! naming the surviving worker, instead of waiting for the outer step watchdog. The worker is owned
//! (and so cleaned up on every path, including a panic) from the instant it is spawned.
//!
//! `CK_GPU_TEST_DEADLINE_MS` shortens the deadline and `CK_GPU_TEST_BLOCK=1` makes the worker block
//! before creating a device. Both are test-only and ignored unless explicitly set, as are the flags
//! the supervisor's own fixtures use to start this executable as a nested supervisor.

#[path = "gpu_probe/checks.rs"]
mod checks;
#[path = "gpu_probe/supervisor.rs"]
mod supervisor;

use std::{
    env,
    ffi::OsString,
    process::{Command, ExitCode},
    thread,
    time::Duration,
};

use ck_gpu_metal::Device;

use checks::{
    Check, check_denied_direct_kill_is_bounded, check_failure_after_spawn_leaves_no_worker,
    check_fallback_termination_works, check_group_kill_covers_a_denied_direct_kill,
    check_layers_are_required, check_timeout_kills_the_group, check_undecodable_value_is_rejected,
    check_unkillable_group_is_bounded, check_verdicts, nested,
};
use supervisor::{Outcome, Setup, Termination, supervise};

const WORKER_FLAG: &str = "--worker";
/// Fixture-only: run the blocking worker under a supervisor and print how it ended.
const NESTED_FLAG: &str = "--nested-blocked";
/// Fixture-only: where a supervisor writes the worker's process group as soon as it is known.
const GROUP_FILE_VARIABLE: &str = "CK_GPU_TEST_GROUP_FILE";
const FULL_SPEC_VARIABLE: &str = "CK_REQUIRE_FULL_SPEC";
const DEADLINE_VARIABLE: &str = "CK_GPU_TEST_DEADLINE_MS";
const BLOCK_VARIABLE: &str = "CK_GPU_TEST_BLOCK";
const KILL_VARIABLE: &str = "CK_GPU_TEST_KILL";
/// How long the supervisor waits for output pipes and for an emptied group after a kill.
const PIPE_GRACE: Duration = Duration::from_secs(2);
/// How long the supervisor waits for the worker to be reaped after each attempt to kill it.
const REAP_GRACE: Duration = Duration::from_secs(1);
const LAYERS: [&str; 2] = ["MTL_DEBUG_LAYER", "MTL_SHADER_VALIDATION"];
const DEADLINE: Duration = Duration::from_secs(30);
const EXIT_FAILED: u8 = 1;
const EXIT_LAYERS_MISSING: u8 = 2;
const EXIT_GPU_UNAVAILABLE: u8 = 77;
/// What the native layer reports when no Metal device exists (`native/bridge.m`).
const NO_DEVICE: &str = "No Metal device is available";
const CASE: &str = "native GPU probe under Metal validation";

/// Why the worker did not succeed.
enum Failure {
    Unavailable(String),
    Other(String),
}

fn run_probe() -> Result<(), Failure> {
    let mut device = Device::new().map_err(|error| {
        let message = error.to_string();
        if message == NO_DEVICE {
            Failure::Unavailable(message)
        } else {
            Failure::Other(message)
        }
    })?;
    let values = device
        .probe()
        .map_err(|error| Failure::Other(error.to_string()))?;
    for (index, actual) in values.iter().enumerate() {
        let expected =
            u32::try_from(index).map_err(|error| Failure::Other(error.to_string()))? * 3 + 7;
        if *actual != expected {
            return Err(Failure::Other(format!(
                "GPU result {index}: expected {expected}, got {actual}"
            )));
        }
    }
    println!("worker: {} GPU results verified", values.len());
    Ok(())
}

/// Blocks for ever, leaving a child in this process group so a group kill has something to reap.
fn block() -> ! {
    let _child = Command::new("sleep").arg("300").spawn();
    loop {
        thread::sleep(Duration::from_secs(1));
    }
}

fn worker() -> ExitCode {
    for variable in LAYERS {
        if env::var(variable).as_deref() != Ok("1") {
            eprintln!("worker: {variable} is not 1; stopping before any device exists");
            return ExitCode::from(EXIT_LAYERS_MISSING);
        }
    }
    if env::var(BLOCK_VARIABLE).as_deref() == Ok("1") {
        block();
    }
    match run_probe() {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Unavailable(message)) => {
            eprintln!("worker: {message}");
            ExitCode::from(EXIT_GPU_UNAVAILABLE)
        }
        Err(Failure::Other(message)) => {
            eprintln!("worker: {message}");
            ExitCode::from(EXIT_FAILED)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Normal,
    Full,
}

/// Reads `CK_REQUIRE_FULL_SPEC` as the OS holds it: absent is normal mode, a value that is not valid
/// Unicode or is anything but `0` or `1` is an error naming the variable.
fn mode(value: Option<&OsString>) -> Result<Mode, String> {
    match value.map(|value| value.to_str()) {
        None | Some(Some("0")) => Ok(Mode::Normal),
        Some(Some("1")) => Ok(Mode::Full),
        Some(Some(other)) => Err(format!(
            "{FULL_SPEC_VARIABLE} must be unset, 0 or 1, not {other:?}"
        )),
        Some(None) => Err(format!(
            "{FULL_SPEC_VARIABLE} is not valid Unicode: {value:?}"
        )),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Passed,
    Skipped(String),
    Failed(String),
}

fn judge(outcome: &Outcome, mode: Mode, deadline: Duration) -> Verdict {
    match outcome {
        Outcome::TimedOut { .. } => Verdict::Failed(format!(
            "{CASE} timed out after {} s and the worker's process group was killed",
            deadline.as_secs_f64()
        )),
        Outcome::Unterminated { detail, .. } => Verdict::Failed(format!(
            "{CASE} did not finish and its process group could not be ended: {detail}"
        )),
        Outcome::Exited {
            code,
            stdout,
            stderr,
        } => match code {
            Some(0) => Verdict::Passed,
            Some(code) if *code == i32::from(EXIT_GPU_UNAVAILABLE) => {
                let why = format!("GPU unavailable: {}", stderr.trim());
                if mode == Mode::Full {
                    Verdict::Failed(why)
                } else {
                    Verdict::Skipped(why)
                }
            }
            other => Verdict::Failed(format!(
                "worker ended with {other:?}; stdout {stdout:?}, stderr {stderr:?}"
            )),
        },
    }
}

fn deadline() -> Result<Duration, String> {
    match env::var(DEADLINE_VARIABLE) {
        Err(env::VarError::NotPresent) => Ok(DEADLINE),
        Ok(value) => value
            .parse::<u64>()
            .map(Duration::from_millis)
            .map_err(|_| {
                format!("{DEADLINE_VARIABLE} must be a number of milliseconds, not {value:?}")
            }),
        Err(error) => Err(format!("{DEADLINE_VARIABLE}: {error}")),
    }
}

fn supervisor() -> ExitCode {
    let (mode, deadline, termination) = match (
        mode(env::var_os(FULL_SPEC_VARIABLE).as_ref()),
        deadline(),
        Termination::from_env(),
    ) {
        (Ok(mode), Ok(deadline), Ok(termination)) => (mode, deadline, termination),
        (Err(message), _, _) | (_, Err(message), _) | (_, _, Err(message)) => {
            eprintln!("gpu_probe: {message}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "gpu_probe: {CASE} ({mode:?} mode, deadline {} s)",
        deadline.as_secs_f64()
    );
    let mut failures = 0_u32;
    let fixtures: [(&str, Check); 9] = [
        (
            "supervisor kills and reaps a blocked worker (fixture)",
            check_timeout_kills_the_group,
        ),
        (
            "supervisor ends the group with the fallback when the first kill command is missing (fixture)",
            check_fallback_termination_works,
        ),
        (
            "supervisor gives up within a bound when no kill command works (fixture)",
            check_unkillable_group_is_bounded,
        ),
        (
            "supervisor gives up within a bound when the worker cannot be killed (native fixture)",
            check_denied_direct_kill_is_bounded,
        ),
        (
            "supervisor ends the group when only the direct kill of the worker is denied (native fixture)",
            check_group_kill_covers_a_denied_direct_kill,
        ),
        (
            "supervisor ends the worker when a drain thread cannot start (fixture)",
            check_failure_after_spawn_leaves_no_worker,
        ),
        (
            "full-spec variable that is not valid Unicode is rejected (this executable)",
            check_undecodable_value_is_rejected,
        ),
        (
            "worker refuses to run without the validation layers (fixture)",
            check_layers_are_required,
        ),
        (
            "worker statuses are judged correctly (fixture)",
            check_verdicts,
        ),
    ];
    for (name, check) in fixtures {
        match check() {
            Ok(()) => println!("test {name} ... ok"),
            Err(message) => {
                failures += 1;
                println!("test {name} ... FAILED ({message})");
            }
        }
    }
    match supervise(&Setup::new(deadline, termination)) {
        Ok(outcome) => match judge(&outcome, mode, deadline) {
            Verdict::Passed => println!("test {CASE} ... ok"),
            Verdict::Skipped(why) => println!("test {CASE} ... skipped ({why})"),
            Verdict::Failed(why) => {
                failures += 1;
                println!("test {CASE} ... FAILED ({why})");
            }
        },
        Err(error) => {
            failures += 1;
            println!("test {CASE} ... FAILED (could not run the worker: {error})");
        }
    }
    if failures == 0 {
        ExitCode::SUCCESS
    } else {
        println!("gpu_probe: {failures} problem(s)");
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    match env::args().nth(1).as_deref() {
        Some(WORKER_FLAG) => worker(),
        Some(NESTED_FLAG) => nested(),
        _ => supervisor(),
    }
}
