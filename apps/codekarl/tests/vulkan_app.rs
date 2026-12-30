//! `codekarl` with a real GLFW window and Vulkan, end to end, run **in process** behind a test-only keyboard filter
//! (builds with the `vulkan` feature on macOS).
//!
//! The cases need a desktop session, the Vulkan loader and a GPU (`MoltenVK` on macOS): they **fail rather than skip**
//! without them (owner).
//!
//! **The program under test is the library's `main_entry`, not the shipped binary.** GLFW needs the process's main
//! thread on macOS, so this executable is a **supervisor and a worker** (`harness = false`), like `windowed.rs` is for
//! `native-metal` (CK-131's pattern). The supervisor starts this executable again as the worker for each case, with a
//! whole-process deadline, kills and reaps it on every path (also when a case panics), and checks its output and exit
//! status. The worker recognises its own flag (`--ck-vulkan-test-worker`) in **its** `main`, takes the arguments after
//! its own, and calls `codekarl::main_entry` with them: the application never sees the worker flag, and the worker
//! process **is** the application plus the filter. (`windowed.rs` proves a worker and the binary give byte-identical
//! output for the same arguments; both go through the same `main_entry`.)
//!
//! **The worker's order matters** (CK-131's): the application installs its signal mask on the main thread before any
//! other thread exists, so every later thread inherits blocked SIGINT and SIGTERM. The worker therefore
//! 1. blocks SIGINT and SIGTERM on the main thread, before any framework call, filter, typist or other thread;
//! 2. installs the keyboard filter;
//! 3. in a typing run, starts the typist;
//! 4. starts the reporter thread (what the filter dropped) and, when the case asks for one, the window driver, then
//!    calls `main_entry`.
//!
//! **The owner may be typing while this runs, Escape included.** The filter (`tests/native/testing.m`, linked only into
//! the integration tests) drops every unmarked keyboard event before it reaches a window, so the cases need no quiet
//! keyboard. Every case runs twice: on a quiet keyboard and with a thread typing without stopping. A close request from
//! a key reaching the application fails a case (except the demo's, which closes by a **marked** Escape on purpose),
//! and in a typing run a case that opened a window waits until the filter has dropped keys. The fixture `ui` scripts
//! register an `on_close_request` that **declines** and logs the source.
//!
//! **The window driver** is a worker thread for the cases that need the window itself touched, through three test-only
//! helpers that act on the process's one GLFW window on the main queue (zero or several windows is an error they return,
//! never a guess): `go` posts a marked Escape once the supervisor wrote the go file; `restore` miniaturizes the window,
//! waits until it **reads** miniaturized, writes the "minimised" marker, deminiaturizes it, waits until it reads not
//! miniaturized and visible, writes the "restored" marker; `hold` does the first half only. Requesting a transition, or a
//! fixed delay, is never an acknowledgement; each wait is bounded at 5 s and a miss ends the run with the state it last
//! read.
//!
//! **No dynamic-loader variable is needed**: the program loads the Vulkan loader itself and hands its
//! `vkGetInstanceProcAddr` to GLFW, so every `DYLD_*` and `LD_LIBRARY_PATH` variable is removed from every worker's
//! environment here, and the Vulkan validation layer is enabled (the loader's own `VK_INSTANCE_LAYERS`), so a validation
//! message anywhere in the output fails a case. The path's failure-boundary cases (fakes, drop observers, refused
//! destroys) are in `src/vulkan/tests.rs`.
//!
//! The supervisor also proves the filter's symbols are in the test-only archive and in neither the `codekarl` binary nor
//! the library's artifact. The production binary has no test hook: the scripts leave files with Lua's standard `io.open`.

#![cfg(all(feature = "vulkan", target_os = "macos"))]

use std::{
    env,
    ffi::OsStr,
    panic::{self, AssertUnwindSafe},
    process::ExitCode,
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
    time::{Duration, Instant},
};

#[expect(
    dead_code,
    reason = "this file uses the scratch directory and the binary path, not the runner or the full pipe"
)]
mod common;

/// The output rule for validation messages, shared with the library's tests over the fake stack.
mod validation_rule;

#[path = "../../../crates/window/tests/support/activation_watch.rs"]
mod activation_watch;
#[path = "held_pipe/mod.rs"]
mod held_pipe;
#[path = "support/map_modes.rs"]
mod map_modes_witness;
#[path = "support/map_selection_body.rs"]
mod map_selection_fixture;
#[path = "support/places_list.rs"]
mod places_list_witness;
#[path = "supervisor/signal.rs"]
mod signal;
#[expect(
    dead_code,
    reason = "this file reads its worker's output as one text; the raw split capture is the windowed test's"
)]
#[path = "supervisor/mod.rs"]
mod supervisor;
#[path = "support/time_bar.rs"]
mod time_bar_witness;
#[path = "support/ui_pointer_streams.rs"]
mod ui_pointer_streams;

/// The longest a window worker may run.
const DEADLINE: Duration = Duration::from_secs(60);

/// The worker's own flag: the first argument of a worker, followed by the mode, the report file and then the
/// application's arguments.
const WORKER_FLAG: &str = "--ck-vulkan-test-worker";
const EXTERNAL_FORWARDING_FIXTURE_FLAG: &str = "--ck-activation-forwarding-fixture";
/// Internal worker argument, consumed here rather than passed to the application.
const ALLOW_UNFOCUSED_UPDATES_FLAG: &str = "--ck-vulkan-test-allow-unfocused-updates";
const QUEUE_FOCUS_LOST_FOR_CK163_FLAG: &str = "--ck-vulkan-test-queue-focus-lost-for-ck163";
const MAP_INPUT_ENV: &str = "CK_VULKAN_TEST_MAP_INPUT";
const MAP_HOVER_ENV: &str = "CK_VULKAN_TEST_MAP_HOVER";
const MAP_SELECT_ENV: &str = "CK_VULKAN_TEST_MAP_SELECT";
const SIM_INPUT_ENV: &str = "CK_VULKAN_TEST_SIM_INPUT";
const KEY_FILES_ENV: &str = "CK_VULKAN_TEST_KEY_FILES";
const UI_POINTER_ENV: &str = "CK_VULKAN_TEST_UI_POINTER";
const TIME_BAR_ENV: &str = "CK_VULKAN_TEST_TIME_BAR";
const MAP_CAMERA_ENV: &str = "CK_MAP_TEST_CAMERA_OBSERVATION";
const REAL_FOCUS_GATE_CASES: [&str; 1] =
    ["synthetic_focus_loss_without_worker_opt_in_keeps_the_pause"];

/// Which window driver a worker runs (`go`, `restore` or `hold`), and the directory it reads its markers from and writes
/// its own to. Set by the supervisor in the worker's environment.
const DRIVER_ENV: &str = "CK_VULKAN_TEST_DRIVER";
const DRIVER_DIR_ENV: &str = "CK_VULKAN_TEST_DIR";

unsafe extern "C" {
    fn ck_app_t_install_input_filter();
    fn ck_app_t_dropped_keys() -> u64;
    fn ck_app_t_start_typist();
    fn ck_app_t_post_key(
        key_code: u16,
        modifier_flags: u64,
        repeat: i32,
        characters: *const std::ffi::c_char,
        marked: i32,
    ) -> i32;
    fn ck_app_t_miniaturize() -> i32;
    fn ck_app_t_deminiaturize() -> i32;
    fn ck_app_t_window_state() -> i32;
}

/// What a worker runs with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// The filter, no typing.
    Quiet,
    /// The filter, and a thread typing without stopping.
    Typing,
}

impl Mode {
    const fn word(self) -> &'static str {
        match self {
            Self::Quiet => "quiet",
            Self::Typing => "typing",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        [Self::Quiet, Self::Typing]
            .into_iter()
            .find(|mode| mode.word() == word)
    }

    const fn typing(self) -> bool {
        matches!(self, Self::Typing)
    }

    const fn code(self) -> u8 {
        self as u8
    }

    fn from_code(code: u8) -> Self {
        [Self::Quiet, Self::Typing][usize::from(code)]
    }
}

/// The mode the supervisor is running its cases in.
static MODE: AtomicU8 = AtomicU8::new(0);
static ALLOW_UNFOCUSED_UPDATES: AtomicBool = AtomicBool::new(false);
static QUEUE_FOCUS_LOST_FOR_CK163: AtomicBool = AtomicBool::new(false);
static MAP_INPUT_CASE: AtomicBool = AtomicBool::new(false);
static MAP_HOVER_CASE: AtomicBool = AtomicBool::new(false);
static MAP_SELECT_CASE: AtomicBool = AtomicBool::new(false);
/// The places-list cases (they also set `MAP_SELECT_CASE`, whose markers directory and observation files they share).
static PLACES_CASE: AtomicBool = AtomicBool::new(false);
/// Tells the native driver to run the places-list scenario instead of the map-selection one.
const PLACES_LIST_ENV: &str = "CK_TEST_PLACES_LIST";
static UI_POINTER_CASE: AtomicBool = AtomicBool::new(false);
static TIME_BAR_CASE: AtomicBool = AtomicBool::new(false);
static SIM_INPUT_CASE: AtomicBool = AtomicBool::new(false);
static KEYS_CASE: AtomicBool = AtomicBool::new(false);
static HELD_UI_CASE: AtomicBool = AtomicBool::new(false);

fn mode() -> Mode {
    Mode::from_code(MODE.load(Ordering::SeqCst))
}

#[path = "vulkan_app/harness.rs"]
mod harness;
#[path = "vulkan_app/lifecycle_cases.rs"]
mod lifecycle_cases;
#[path = "vulkan_app/map_cases.rs"]
mod map_cases;
#[path = "vulkan_app/minimise_and_filter.rs"]
mod minimise_and_filter;
#[path = "vulkan_app/runtime_cases.rs"]
mod runtime_cases;
#[path = "vulkan_app/worker.rs"]
mod worker;

use harness::external_forwarding_fixture;
use lifecycle_cases::{
    a_marked_run_writes_one_metrics_record_with_the_window_beside_the_totals,
    a_missing_file_stays_a_failed_checker_quad_and_the_run_ends_normally,
    a_run_without_a_mark_reports_the_totals_only,
    destroying_the_quad_and_releasing_the_texture_retires_it_before_the_run_ends,
    moving_a_quad_for_many_updates_uploads_nothing_but_a_reload_does,
    pending_textures_become_ready_and_the_run_reconciles_to_zero,
    synthetic_focus_loss_without_worker_opt_in_keeps_the_pause,
    the_configured_bindless_slot_count_reaches_the_presenter_and_the_final_record,
    the_validation_output_rule_accepts_only_a_marked_record_naming_the_tolerated_vuid,
    update_driven_worker_continues_after_synthetic_focus_loss,
};
use map_cases::{
    a_fixture_map_opens_pans_and_zooms_from_marked_pointer_events_and_closes_normally,
    a_fixture_marker_click_opens_a_place_window,
    a_fixture_scenario_hover_delivers_a_place_name_and_nil_after_moving_away,
    a_fixture_scenario_resumes_picks_a_speed_pans_pauses_and_saves_from_marked_keys_and_closes_normally,
    a_fixture_scenario_time_bar_changes_speed_pause_and_captures_a_gap_drag,
    a_places_click_opens_the_list_a_wheel_scrolls_it_and_a_row_click_opens_the_place_window,
    a_ui_hit_captures_a_click_while_an_outside_drag_pans_the_map,
    a_window_opened_and_closed_by_the_script_exits_0_and_both_shutdowns_follow_the_close,
    map_modes_fixture_starts_windowlessly_with_its_rooted_ui_library,
    map_modes_output_assertion_accepts_a_captured_run_offline,
    map_selection_fixture_starts_windowlessly_with_its_rooted_ui_library,
    map_selection_output_assertion_accepts_the_captured_order_offline,
    places_list_fixture_starts_windowlessly_with_its_rooted_ui_library,
    places_list_output_assertion_accepts_a_captured_run_offline,
    switching_the_map_modes_draws_each_and_the_run_closes_normally,
    time_bar_output_assertion_rejects_the_capture_and_accepts_a_doctored_drag_offline,
};
use minimise_and_filter::{
    a_minimised_window_is_restored_and_the_next_update_closes_the_run, input_filter_isolation,
    sigterm_while_the_window_is_minimised_exits_143_with_a_proven_presenter_end,
};
use runtime_cases::{
    a_fixture_scenarios_time_callback_follows_speed_pause_and_load_one_delivery_each,
    a_held_ui_does_not_stop_the_map_and_gets_every_transition_after_the_release,
    a_worker_that_fails_before_opening_the_pipe_is_released_reaped_and_removed_at_once,
    backend_glfw_vulkan_over_a_configuration_naming_native_metal_opens_the_glfw_window,
    sigterm_after_window_opened_shuts_down_cleanly_and_exits_143,
    the_demo_placeholder_is_drawn_with_the_quads_generation_in_the_first_frame_and_the_run_closes_cleanly,
    the_demo_scene_runs_unchanged_on_glfw_vulkan_and_closes_by_a_marked_escape,
    the_shipped_demonstration_configurations_run_headless,
};
use worker::worker;

// ---------------------------------------------------------------------------------------------
// The supervisor
// ---------------------------------------------------------------------------------------------

macro_rules! case {
    ($name:ident) => {
        (stringify!($name), $name as fn())
    };
}

/// The cases, in the order they run.
fn cases() -> Vec<(&'static str, fn())> {
    vec![
        case!(a_fixture_scenario_resumes_picks_a_speed_pans_pauses_and_saves_from_marked_keys_and_closes_normally),
        case!(a_fixture_scenarios_time_callback_follows_speed_pause_and_load_one_delivery_each),
        case!(a_fixture_scenario_time_bar_changes_speed_pause_and_captures_a_gap_drag),
        case!(time_bar_output_assertion_rejects_the_capture_and_accepts_a_doctored_drag_offline),
        case!(a_held_ui_does_not_stop_the_map_and_gets_every_transition_after_the_release),
        case!(a_worker_that_fails_before_opening_the_pipe_is_released_reaped_and_removed_at_once),
        case!(a_fixture_map_opens_pans_and_zooms_from_marked_pointer_events_and_closes_normally),
        case!(a_ui_hit_captures_a_click_while_an_outside_drag_pans_the_map),
        case!(a_fixture_scenario_hover_delivers_a_place_name_and_nil_after_moving_away),
        case!(a_fixture_marker_click_opens_a_place_window),
        case!(map_selection_fixture_starts_windowlessly_with_its_rooted_ui_library),
        case!(a_places_click_opens_the_list_a_wheel_scrolls_it_and_a_row_click_opens_the_place_window),
        case!(places_list_fixture_starts_windowlessly_with_its_rooted_ui_library),
        case!(switching_the_map_modes_draws_each_and_the_run_closes_normally),
        case!(map_modes_output_assertion_accepts_a_captured_run_offline),
        case!(map_modes_fixture_starts_windowlessly_with_its_rooted_ui_library),
        case!(places_list_output_assertion_accepts_a_captured_run_offline),
        case!(map_selection_output_assertion_accepts_the_captured_order_offline),
        case!(a_window_opened_and_closed_by_the_script_exits_0_and_both_shutdowns_follow_the_close),
        case!(the_demo_placeholder_is_drawn_with_the_quads_generation_in_the_first_frame_and_the_run_closes_cleanly),
        case!(sigterm_after_window_opened_shuts_down_cleanly_and_exits_143),
        case!(backend_glfw_vulkan_over_a_configuration_naming_native_metal_opens_the_glfw_window),
        case!(the_shipped_demonstration_configurations_run_headless),
        case!(the_demo_scene_runs_unchanged_on_glfw_vulkan_and_closes_by_a_marked_escape),
        case!(pending_textures_become_ready_and_the_run_reconciles_to_zero),
        case!(a_missing_file_stays_a_failed_checker_quad_and_the_run_ends_normally),
        case!(moving_a_quad_for_many_updates_uploads_nothing_but_a_reload_does),
        case!(destroying_the_quad_and_releasing_the_texture_retires_it_before_the_run_ends),
        case!(update_driven_worker_continues_after_synthetic_focus_loss),
        case!(synthetic_focus_loss_without_worker_opt_in_keeps_the_pause),
        case!(the_configured_bindless_slot_count_reaches_the_presenter_and_the_final_record),
        case!(a_marked_run_writes_one_metrics_record_with_the_window_beside_the_totals),
        case!(a_run_without_a_mark_reports_the_totals_only),
        case!(the_validation_output_rule_accepts_only_a_marked_record_naming_the_tolerated_vuid),
        case!(a_minimised_window_is_restored_and_the_next_update_closes_the_run),
        case!(sigterm_while_the_window_is_minimised_exits_143_with_a_proven_presenter_end),
    ]
}

/// Runs one case, catching its panic; returns whether it passed.
fn run_case(name: &str, case: fn()) -> bool {
    assert!(
        REAL_FOCUS_GATE_CASES
            .iter()
            .all(|name| cases().iter().any(|(case, _)| *case == *name)),
        "every named real-focus case must exist"
    );
    ALLOW_UNFOCUSED_UPDATES.store(!REAL_FOCUS_GATE_CASES.contains(&name), Ordering::SeqCst);
    QUEUE_FOCUS_LOST_FOR_CK163.store(
        matches!(
            name,
            "update_driven_worker_continues_after_synthetic_focus_loss"
                | "synthetic_focus_loss_without_worker_opt_in_keeps_the_pause"
        ),
        Ordering::SeqCst,
    );
    MAP_INPUT_CASE.store(
        name == "a_fixture_map_opens_pans_and_zooms_from_marked_pointer_events_and_closes_normally",
        Ordering::SeqCst,
    );
    MAP_HOVER_CASE.store(
        name == "a_fixture_scenario_hover_delivers_a_place_name_and_nil_after_moving_away",
        Ordering::SeqCst,
    );
    MAP_SELECT_CASE.store(
        name == "a_fixture_marker_click_opens_a_place_window"
            || name == "a_places_click_opens_the_list_a_wheel_scrolls_it_and_a_row_click_opens_the_place_window"
            || name == "places_list_fixture_starts_windowlessly_with_its_rooted_ui_library"
            || name == "map_selection_fixture_starts_windowlessly_with_its_rooted_ui_library",
        Ordering::SeqCst,
    );
    PLACES_CASE.store(
        name == "a_places_click_opens_the_list_a_wheel_scrolls_it_and_a_row_click_opens_the_place_window",
        Ordering::SeqCst,
    );
    UI_POINTER_CASE.store(
        name == "a_ui_hit_captures_a_click_while_an_outside_drag_pans_the_map",
        Ordering::SeqCst,
    );
    TIME_BAR_CASE.store(
        name == "a_fixture_scenario_time_bar_changes_speed_pause_and_captures_a_gap_drag",
        Ordering::SeqCst,
    );
    SIM_INPUT_CASE.store(name == "a_fixture_scenario_resumes_picks_a_speed_pans_pauses_and_saves_from_marked_keys_and_closes_normally", Ordering::SeqCst);
    KEYS_CASE.store(
        name == "a_fixture_scenarios_time_callback_follows_speed_pause_and_load_one_delivery_each",
        Ordering::SeqCst,
    );
    HELD_UI_CASE.store(
        name == "a_held_ui_does_not_stop_the_map_and_gets_every_transition_after_the_release",
        Ordering::SeqCst,
    );
    let started = Instant::now();
    let passed = panic::catch_unwind(AssertUnwindSafe(case)).is_ok();
    ALLOW_UNFOCUSED_UPDATES.store(false, Ordering::SeqCst);
    QUEUE_FOCUS_LOST_FOR_CK163.store(false, Ordering::SeqCst);
    MAP_INPUT_CASE.store(false, Ordering::SeqCst);
    MAP_HOVER_CASE.store(false, Ordering::SeqCst);
    MAP_SELECT_CASE.store(false, Ordering::SeqCst);
    PLACES_CASE.store(false, Ordering::SeqCst);
    UI_POINTER_CASE.store(false, Ordering::SeqCst);
    TIME_BAR_CASE.store(false, Ordering::SeqCst);
    SIM_INPUT_CASE.store(false, Ordering::SeqCst);
    KEYS_CASE.store(false, Ordering::SeqCst);
    HELD_UI_CASE.store(false, Ordering::SeqCst);
    println!(
        "test {name} [{}] ... {} ({:.1}s)",
        mode().word(),
        if passed { "ok" } else { "FAILED" },
        started.elapsed().as_secs_f64()
    );
    passed
}

fn supervisor(arguments: &[String]) -> ExitCode {
    let all = cases();
    if arguments.iter().any(|argument| argument == "--list") {
        for (name, _) in &all {
            println!("{name}: test");
        }
        return ExitCode::SUCCESS;
    }
    // Plain words select cases by substring, as the default harness does; other flags are ignored.
    let filters: Vec<&str> = arguments
        .iter()
        .map(String::as_str)
        .filter(|argument| !argument.starts_with("--"))
        .collect();
    let selected: Vec<_> = all
        .into_iter()
        .filter(|(name, _)| {
            filters.is_empty() || filters.iter().any(|filter| name.contains(filter))
        })
        .collect();
    let mut failures = Vec::new();
    let forwarding = external_forwarding_fixture();
    println!(
        "test passing report fixture's external summary reaches supervisor output ... {}",
        if forwarding.is_ok() { "ok" } else { "FAILED" }
    );
    if let Err(error) = forwarding {
        failures.push(format!("external forwarding fixture: {error}"));
    }
    if let Err(error) = input_filter_isolation() {
        println!("test input_filter_isolation ... FAILED\n{error}");
        failures.push("input_filter_isolation".to_owned());
    } else {
        println!("test input_filter_isolation ... ok");
    }
    let mut passed = 0;
    println!(
        "running {} cases, each on a quiet keyboard and with typing",
        selected.len()
    );
    for typing in [Mode::Quiet, Mode::Typing] {
        MODE.store(typing.code(), Ordering::SeqCst);
        for (name, case) in &selected {
            if run_case(name, *case) {
                passed += 1;
            } else {
                failures.push(format!("{name} [{}]", typing.word()));
            }
        }
    }
    println!(
        "\ntest result: {}. {passed} passed; {} failed",
        if failures.is_empty() { "ok" } else { "FAILED" },
        failures.len()
    );
    for failure in &failures {
        println!("  failed: {failure}");
    }
    if failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    let mut arguments = env::args_os().skip(1);
    let first = arguments.next();
    if first.as_deref() == Some(OsStr::new(WORKER_FLAG)) {
        return worker(arguments.collect());
    }
    let arguments: Vec<String> = first
        .into_iter()
        .chain(arguments)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    supervisor(&arguments)
}
