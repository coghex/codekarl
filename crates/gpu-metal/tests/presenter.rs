//! The Metal presenter, tested on real windows under Metal validation and the Main Thread Checker, as a
//! supervisor and a worker from this one executable (`harness = false`, like `gpu_probe`).
//!
//! Every case runs in a **worker**: this executable started again with `--worker <case>`, in its own
//! process group, with `MTL_DEBUG_LAYER=1`, `MTL_SHADER_VALIDATION=1` and Apple's Main Thread Checker
//! (`libMainThreadChecker.dylib` from the selected Xcode) inserted from the first instant, and
//! `MTC_CRASH_ON_REPORT=1`. The worker first checks that the checker is really loaded. The **supervisor**
//! owns each worker from the instant it is spawned, gives it 30 s, and on expiry kills its process group,
//! reaps it and fails the case; every helper it runs (`kill`, `ps`, `xcode-select`, `nm`) is owned and
//! bounded the same way. A worker fails (nothing is skipped) without a GPU, a desktop session, the
//! checker library, with any checker or validation report on stderr, and with any failed assertion.
//!
//! Windows come from `ck-window-cocoa` and are driven by a small loop in the test that ignores close
//! events. **The owner may be typing while this runs, Escape included:** the worker installs, before its
//! first window, a test-only filter that drops every keyboard event (these tests post none), and every
//! case runs twice, once on a quiet keyboard and once with a thread typing without stopping. The filter
//! and the typist live in this test's own native archive (`tests/native`), which only the test
//! executable links; a supervisor check proves the library's archive has none of it.

use std::collections::BTreeMap;
use std::env;
use std::ffi::{CStr, OsString, c_char, c_void};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use ck_gpu_metal::{
    CleanupResult, ErrorPoll, Gate, MetalPresenter, NeverComplete, Observer, PauseSite,
    PresenterReport, TestHooks, readback_clear,
};
use ck_window::{Backend, WindowDesc};
use ck_window_cocoa::CocoaBackend;
#[path = "../../window/tests/support/activation_watch.rs"]
mod activation_watch;

/// When a case may stop a presenter it is not testing the stop of (CK-173): a pure rule, checked in `hook_isolation.rs` too.
#[path = "presenter_metrics/presented.rs"]
mod presented;

/// The textured quad's cases (CK-91): off-screen readbacks and presenters with a quad slot.
#[path = "presenter_quad/cases.rs"]
mod quad;

/// The GPU-written map image (CK-177, milestone 6 slice 1): `readback_map_*` draw through the presenter's own map pass and
/// composition off screen; the `map_*` cases watch a presenter's frames on a real layer.
#[path = "presenter_map/cases.rs"]
mod map;

/// The instanced scene's off-screen cases (CK-116): `readback_scene_*` draw through the presenter's own encoding.
#[path = "presenter_instanced/cases.rs"]
mod instanced;

/// Drawing through the bindless table (CK-128), off screen: one draw for a homogeneous scene, painter order, the checker, bounds
/// and chunks, each compared with the ordinary path.
#[path = "presenter_bindless/cases.rs"]
mod bindless;

/// The presenter's frame-timing windows (CK-129): the marks, the window's frames, the timestamp rules and the delayed adoption and
/// results, on a real window.
#[path = "presenter_metrics/cases.rs"]
mod metrics;

/// The scene presenter's cases (CK-114): the shared device context, the texture driver and its wakes, frame
/// tickets, the combined proof and the setup rollback.
#[path = "presenter_scene/cases.rs"]
mod scene;

const WORKER_FLAG: &str = "--worker";
const FORWARDING_FIXTURE_PREFIX: &str = "external_forwarding_fixture_";
/// `1` makes a worker run with the owner typing without stopping.
const TYPING_VARIABLE: &str = "CK_METAL_PRESENTER_TYPING";
/// The longest a worker may run.
const DEADLINE: Duration = Duration::from_secs(30);
static WORKER_STARTED: OnceLock<Instant> = OnceLock::new();
/// How long the supervisor waits for output pipes, for an emptied group and for each reap attempt.
const PIPE_GRACE: Duration = Duration::from_secs(2);
const REAP_GRACE: Duration = Duration::from_secs(1);
/// What the Main Thread Checker prints for a violation.
const CHECKER_REPORT: &str = "Main Thread Checker";
/// What Metal's validation layers print when something is wrong (they also abort the process).
const VALIDATION_MARKERS: [&str; 4] = [
    "failed assertion",
    "MTLDebug",
    "Validation failed",
    "validation error",
];

// ---------------------------------------------------------------------------------------------
// The test natives (tests/native/testing.m) and the checker check
// ---------------------------------------------------------------------------------------------

unsafe extern "C" {
    fn _dyld_image_count() -> u32;
    fn _dyld_get_image_name(index: u32) -> *const c_char;
    fn ck_t_install_input_filter();
    fn ck_t_dropped_keys() -> u64;
    fn ck_t_start_typist();
    fn ck_t_set_rig_layer(layer: *mut c_void);
    fn ck_t_miniaturize(match_count: *mut u64) -> i32;
    fn ck_t_is_miniaturized(match_count: *mut u64) -> i32;
    fn ck_t_test_window_lookup(mode: u32, match_count: *mut u64) -> i32;
    fn ck_t_open_minimise_decoy(
        decoy_window_number: *mut u64,
        first_object_window_number: *mut u64,
        first_object_matches_rig: *mut u64,
    ) -> i32;
    fn ck_t_minimise_decoy_explicitly(
        target_window_number: *mut u64,
        target_matches_rig_layer: *mut u64,
    );
    fn ck_t_decoy_is_miniaturized() -> i32;
    fn ck_t_close_minimise_decoy();
    fn ck_t_rig_is_miniaturized() -> i32;
    fn ck_t_print_minimise_diagnostics(
        phase: *const c_char,
        observed_ms: u64,
        observed: i32,
        truncated: i32,
    );
    fn ck_t_violate_main_thread();
    fn ck_t_watch_rig_occlusion() -> i32;
    fn ck_t_rig_ever_occluded() -> i32;
    fn ck_t_rig_occlusion_state() -> i64;
}

/// Whether `libMainThreadChecker.dylib` is among the images loaded into this process.
fn checker_loaded() -> bool {
    // SAFETY: both functions are dyld's documented image enumeration; they are called on the main
    // thread before any other thread exists.
    let count = unsafe { _dyld_image_count() };
    (0..count).any(|index| {
        // SAFETY: `index` is below the image count; the returned string is NUL-terminated and valid
        // for the process's life (or null, which is handled).
        let name = unsafe { _dyld_get_image_name(index) };
        // SAFETY: a non-null pointer from dyld is a valid C string.
        !name.is_null()
            && unsafe { CStr::from_ptr(name) }
                .to_string_lossy()
                .ends_with("libMainThreadChecker.dylib")
    })
}

/// Whether the window is miniaturized.
fn miniaturized() -> bool {
    let mut match_count = 0;
    // SAFETY: main thread; resolves the rig's live window by its content layer and reads one property.
    let state = unsafe { ck_t_is_miniaturized(&raw mut match_count) };
    assert_ne!(
        state, -1,
        "the rig window lookup found {match_count} matching windows; expected exactly one"
    );
    state != 0
}

fn typing() -> bool {
    env::var_os(TYPING_VARIABLE).is_some_and(|value| value == "1")
}

// ---------------------------------------------------------------------------------------------
// The rig: a real window, a loop that ignores close events, and a presenter on its layer
// ---------------------------------------------------------------------------------------------

#[path = "presenter/cases_core.rs"]
mod cases_core;
#[path = "presenter/cases_lifecycle.rs"]
mod cases_lifecycle;
#[path = "presenter/process_control.rs"]
mod process_control;
#[path = "presenter/rig.rs"]
mod rig;
#[path = "presenter/set_checks.rs"]
mod set_checks;
#[path = "presenter/supervisor_checks.rs"]
mod supervisor_checks;

use cases_lifecycle::{Case, Injection, all_cases, tagged_cases, worker};
use process_control::{Tools, checker_library, run_case, run_case_with_target};
use rig::{BOUND, Probes, Rig, await_presented, end, near, reports_until};
use set_checks::{
    check_the_case_set_arguments_are_validated, check_the_case_sets_partition_the_target,
};
use supervisor_checks::{
    check_a_faulty_process_list_is_bounded_and_fails_closed,
    check_a_helper_without_a_pid_is_found_by_its_script, check_a_hung_worker_is_killed,
    check_a_read_error_survives_a_sibling_that_cannot_finish, check_a_read_failure_fails_a_worker,
    check_a_read_failure_is_never_a_helper_answer, check_a_stalled_kill_helper_is_bounded,
    check_a_stalled_xcode_select_is_bounded, check_clean_helper_output_is_still_an_answer,
    check_test_support_is_not_in_the_library, check_the_checker_reports_a_violation,
    check_the_exit_step_fails_on_a_read_failure,
};

/// Which part of this target a run executes. The target mixes two kinds of work that the project's check groups keep apart:
/// `gpu` needs the GPU and the Metal toolchain but opens **no window** (the off-screen readback and the supervisor's own
/// machinery); the window cases open real windows without taking desktop focus, and are split by the module they are listed in
/// into `window-core` (`presenter.rs` and `presenter_quad/`), `window-scene` (`presenter_scene/cases.rs`), `window-compat`
/// (`presenter_scene/compat.rs`) and `window-instanced` (`presenter_scene/instanced.rs`), so that no check group nears the batch
/// timing gate. With no `--set` all five run, as plain `cargo test --test presenter` always has. An unknown, empty, repeated or valueless `--set` is an error
/// (the old name `window` included: a stale caller fails loudly instead of quietly running a third of the cases), and so is a set
/// that selects nothing: never "run nothing". A single `--case` is allowed only after one explicit set and only for a case in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CaseSet {
    Gpu,
    WindowCore,
    WindowScene,
    WindowCompat,
    WindowInstanced,
}

/// The argument that restricts a run to one set.
const SET_FLAG: &str = "--set";
/// The argument that restricts a window-set run to one named case.
const CASE_FLAG: &str = "--case";
/// The sets by name.
const SETS: [(&str, CaseSet); 5] = [
    ("gpu", CaseSet::Gpu),
    ("window-core", CaseSet::WindowCore),
    ("window-scene", CaseSet::WindowScene),
    ("window-compat", CaseSet::WindowCompat),
    ("window-instanced", CaseSet::WindowInstanced),
];
/// The names, for the messages.
const SET_NAMES: &str = "gpu, window-core, window-scene, window-compat and window-instanced";

/// The set of the worker case `case` (see [`tagged_cases`]).
fn case_set(case: &str) -> CaseSet {
    tagged_cases()
        .find(|((name, _), _)| *name == case)
        .map_or(CaseSet::WindowCore, |(_, set)| set)
}

/// The sets a run was asked for: all five without `--set`, else exactly the named one.
fn requested_sets(arguments: &[String]) -> Result<Vec<CaseSet>, String> {
    let mut named: Option<CaseSet> = None;
    let mut position = 0;
    while position < arguments.len() {
        let argument = &arguments[position];
        position += 1;
        if argument != SET_FLAG {
            if argument.starts_with(SET_FLAG) {
                return Err(format!(
                    "{argument:?} is not understood; use `{SET_FLAG} <set>` with one of {SET_NAMES}"
                ));
            }
            continue;
        }
        let Some(value) = arguments.get(position) else {
            return Err(format!("{SET_FLAG} needs a value ({SET_NAMES})"));
        };
        position += 1;
        let Some((_, set)) = SETS.iter().find(|(name, _)| name == value) else {
            return Err(format!(
                "unknown case set {value:?}; the sets are {SET_NAMES}"
            ));
        };
        if named.replace(*set).is_some() {
            return Err(format!("{SET_FLAG} was given more than once"));
        }
    }
    Ok(named.map_or_else(
        || SETS.iter().map(|(_, set)| *set).collect(),
        |set| vec![set],
    ))
}

/// An optional single case selection. It is valid only after one explicit set and only when that
/// set owns the named case; `requested_sets` remains the source of truth for set validation.
fn requested_case(arguments: &[String], sets: &[CaseSet]) -> Result<Option<String>, String> {
    let mut explicit_set_seen = false;
    let mut selected = None;
    let mut position = 0;
    while position < arguments.len() {
        let argument = &arguments[position];
        position += 1;
        if argument == SET_FLAG {
            explicit_set_seen = true;
            position += 1; // `requested_sets` has already validated the set and its value.
            continue;
        }
        if argument != CASE_FLAG {
            if argument.starts_with(CASE_FLAG) {
                return Err(format!(
                    "{argument:?} is not understood; use `{CASE_FLAG} <case>`"
                ));
            }
            continue;
        }
        if !explicit_set_seen {
            return Err(format!(
                "{CASE_FLAG} must follow an explicit `{SET_FLAG} <set>`"
            ));
        }
        let Some(name) = arguments.get(position) else {
            return Err(format!("{CASE_FLAG} needs a case name"));
        };
        position += 1;
        if name.is_empty() {
            return Err(format!("{CASE_FLAG} needs a non-empty case name"));
        }
        if selected.is_some() {
            return Err(format!("{CASE_FLAG} was given more than once"));
        }
        if !all_cases().any(|(case, _)| *case == name.as_str()) {
            return Err(format!("unknown presenter case {name:?}"));
        }
        if !sets.contains(&case_set(name)) {
            return Err(format!(
                "case {name:?} is not in the requested case set {sets:?}"
            ));
        }
        selected = Some(name.clone());
    }
    Ok(selected)
}

/// A check of the supervisor's own machinery.
type SupervisorCheck = fn() -> Result<(), String>;

/// A check that belongs to the `gpu` set only.
const GPU_ONLY: &[CaseSet] = &[CaseSet::Gpu];
/// A check that runs in **every window set's** run (once in a run of several): the checker control proves the Main Thread
/// Checker is live for that run.
const WINDOW_SETS: &[CaseSet] = &[
    CaseSet::WindowCore,
    CaseSet::WindowScene,
    CaseSet::WindowCompat,
    CaseSet::WindowInstanced,
];

/// The supervisor's own checks, each in the set it belongs to: only the checker control opens a window
/// (its worker is `checker_control`, which opens one); the rest use the windowless `hang` fixture or no
/// worker at all.
static CHECKS: [(&str, &[CaseSet], SupervisorCheck); 14] = [
    (
        "a hung worker is killed and reaped",
        GPU_ONLY,
        check_a_hung_worker_is_killed,
    ),
    (
        "the checker reports a violation off the main thread",
        WINDOW_SETS,
        check_the_checker_reports_a_violation,
    ),
    (
        "a faulty process list is bounded and fails closed",
        GPU_ONLY,
        check_a_faulty_process_list_is_bounded_and_fails_closed,
    ),
    (
        "a stalled kill helper is bounded",
        GPU_ONLY,
        check_a_stalled_kill_helper_is_bounded,
    ),
    (
        "a stalled xcode-select is bounded",
        GPU_ONLY,
        check_a_stalled_xcode_select_is_bounded,
    ),
    (
        "a helper without a pid is found by its script",
        GPU_ONLY,
        check_a_helper_without_a_pid_is_found_by_its_script,
    ),
    (
        "a read failure fails a worker whatever its status and bytes",
        GPU_ONLY,
        check_a_read_failure_fails_a_worker,
    ),
    (
        "the exit step fails on a read failure whatever the status",
        GPU_ONLY,
        check_the_exit_step_fails_on_a_read_failure,
    ),
    (
        "a read error survives a sibling stream that cannot finish",
        GPU_ONLY,
        check_a_read_error_survives_a_sibling_that_cannot_finish,
    ),
    (
        "a read failure is never a complete helper answer",
        GPU_ONLY,
        check_a_read_failure_is_never_a_helper_answer,
    ),
    (
        "a helper that reads cleanly is still an answer",
        GPU_ONLY,
        check_clean_helper_output_is_still_an_answer,
    ),
    (
        "the test support is not in the library",
        GPU_ONLY,
        check_test_support_is_not_in_the_library,
    ),
    (
        "the case sets partition the target",
        GPU_ONLY,
        check_the_case_sets_partition_the_target,
    ),
    (
        "the case set arguments are validated",
        GPU_ONLY,
        check_the_case_set_arguments_are_validated,
    ),
];

#[expect(
    clippy::too_many_lines,
    reason = "the supervisor keeps its validations, forwarding fixture and cases in their declared order"
)]
fn supervisor(arguments: &[String]) -> ExitCode {
    let sets = match requested_sets(arguments) {
        Ok(sets) => sets,
        Err(message) => {
            eprintln!("presenter: {message}");
            return ExitCode::FAILURE;
        }
    };
    let selected_case = match requested_case(arguments, &sets) {
        Ok(case) => case,
        Err(message) => {
            eprintln!("presenter: {message}");
            return ExitCode::FAILURE;
        }
    };
    let checks: Vec<_> = CHECKS
        .iter()
        .filter(|(_, own, _)| own.iter().any(|set| sets.contains(set)))
        .collect();
    let cases: Vec<_> = all_cases()
        .filter(|(name, _)| {
            sets.contains(&case_set(name))
                && selected_case
                    .as_ref()
                    .is_none_or(|selected| selected.as_str() == *name)
        })
        .collect();
    if checks.is_empty() || cases.is_empty() {
        eprintln!("presenter: the selected case set {sets:?} selects no check or no case");
        return ExitCode::FAILURE;
    }
    if let Err(message) = checker_library(&Tools::system()) {
        eprintln!("presenter: {message}");
        return ExitCode::FAILURE;
    }
    let mut failures = BTreeMap::new();
    for (name, _, check) in &checks {
        let result = check();
        println!(
            "test supervisor: {name} ... {}",
            if result.is_ok() { "ok" } else { "FAILED" }
        );
        if let Err(message) = result {
            failures.insert((*name).to_owned(), message);
        }
    }
    let mut forwarding_checks = 0;
    for (set, fixture, target) in [
        (
            CaseSet::WindowCore,
            "external_forwarding_fixture_window_core",
            "metal.window-core",
        ),
        (
            CaseSet::WindowScene,
            "external_forwarding_fixture_window_scene",
            "metal.window-scene",
        ),
        (
            CaseSet::WindowCompat,
            "external_forwarding_fixture_window_compat",
            "metal.window-compat",
        ),
        (
            CaseSet::WindowInstanced,
            "external_forwarding_fixture_window_instanced",
            "metal.window-instanced",
        ),
    ] {
        if sets.contains(&set) {
            forwarding_checks += 1;
            let result = run_case_with_target(fixture, false, target);
            println!(
                "test supervisor: a passing fixture's external summary reaches {target} output ... {}",
                if result.is_ok() { "ok" } else { "FAILED" }
            );
            if let Err(message) = result {
                failures.insert(format!("external forwarding {target}"), message);
            }
        }
    }
    // Every case runs on a quiet keyboard, and again while the owner types without stopping.
    for typing in [false, true] {
        for (name, _) in &cases {
            let label = if typing {
                format!("{name} (owner typing)")
            } else {
                (*name).to_owned()
            };
            let started = Instant::now();
            let result = run_case(name, typing);
            println!(
                "test {label} ... {} ({:.1} s)",
                if result.is_ok() { "ok" } else { "FAILED" },
                started.elapsed().as_secs_f64()
            );
            if let Err(message) = result {
                failures.insert(label, message);
            }
        }
    }
    for (name, message) in &failures {
        println!("---- {name} ----\n{message}");
    }
    let total = checks.len() + forwarding_checks + 2 * cases.len();
    println!(
        "test result: {}. {} passed; {} failed",
        if failures.is_empty() { "ok" } else { "FAILED" },
        total - failures.len(),
        failures.len()
    );
    if failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.as_slice() {
        [flag, case] if flag == WORKER_FLAG => worker(case),
        // Cargo may pass its own arguments (a filter, `--nocapture`); the supervisor validates any
        // optional --case selection after the single explicit --set.
        _ => supervisor(&args),
    }
}
