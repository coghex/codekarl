use super::{Dir, assert_nothing_released, run};

#[test]
fn the_control_case_closes_cleanly_and_exits_0() {
    let (seen, dir) = run("proven_close");
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert!(dir.has("rec-destroy_window") && dir.has("rec-terminate"));
    assert!(dir.has("ui_shutdown") && dir.has("gameplay_shutdown"));
}

/// The record of a run whose UI `shutdown()` wrote one quad after the end of the run phase.
const SHUTDOWN_QUAD_COUNTS: &str =
    "render: 1 scene write(s) accepted, 1 discarded after the run ended";

/// Every path that ends the run phase ends the bridge, so `shutdown()`'s `render.quad` is discarded.
#[test]
fn a_render_quad_in_shutdown_is_discarded_and_counted_on_every_path_that_runs_the_stop_phase() {
    for name in [
        "shutdown_quad_normal_close",
        "shutdown_quad_headless",
        "shutdown_quad_no_window",
        "shutdown_quad_open_and_close_in_the_first_batch",
        "shutdown_quad_quit_before_the_presenter_starts",
        "shutdown_quad_failed_native_creation",
    ] {
        let (seen, dir) = run(name);
        assert!(
            dir.has("ui_shutdown"),
            "{name}: the stop phase ran shutdown()"
        );
        assert!(
            seen.stdout.contains(SHUTDOWN_QUAD_COUNTS),
            "{name}: {}",
            seen.stdout
        );
        assert_eq!(
            seen.code,
            Some(i32::from(name == "shutdown_quad_failed_native_creation")),
            "{name}: {}",
            seen.stdout
        );
    }
}

#[test]
fn the_same_quad_over_a_metal_shaped_backend_logs_no_warning_and_gets_the_configured_filter() {
    let (seen, dir) = run("render_shaped");
    assert!(
        dir.has("rec-snapshot_filter_linear") && !dir.has("rec-snapshot_filter_nearest"),
        "the `[render]` filter reaches the bridge"
    );
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_eq!(
        count(&seen.stdout, "textured quads on"),
        0,
        "{}",
        seen.stdout
    );
    assert!(
        seen.stdout
            .contains("render: 1 scene write(s) accepted, 0 discarded after the run ended"),
        "{}",
        seen.stdout
    );
}

#[test]
fn a_main_thread_panic_during_the_run_with_the_latch_set_exits_3_and_releases_nothing() {
    let (seen, dir) = run("main_panic");
    assert_eq!(seen.code, Some(3), "{}", seen.stdout);
    assert!(
        dir.has("rec-create_window"),
        "the window existed (the latch was set before it)"
    );
    assert_nothing_released(&dir, "main_panic");
    assert!(seen.stdout.contains("panic:"), "{}", seen.stdout);
    assert!(
        !dir.has("ui_shutdown") && !dir.has("gameplay_shutdown"),
        "no stop phase after the panic"
    );
}

#[test]
fn a_partial_setup_failure_exits_1_only_when_the_cleanup_is_proven() {
    let (seen, dir) = run("setup_proven");
    assert_eq!(seen.code, Some(1), "{}", seen.stdout);
    assert!(seen.stdout.contains("run failed:"), "{}", seen.stdout);
    assert!(seen.stdout.contains("no Metal device"), "{}", seen.stdout);
    assert!(
        dir.has("rec-destroy_window") && dir.has("rec-terminate"),
        "proven: the window was torn down"
    );
    assert!(dir.has("ui_shutdown") && dir.has("gameplay_shutdown"));

    let (seen, dir) = run("setup_unproven");
    assert_eq!(seen.code, Some(3), "{}", seen.stdout);
    assert_nothing_released(&dir, "setup_unproven");
    assert!(
        dir.has("ui_shutdown") && dir.has("gameplay_shutdown"),
        "the normal stop phase still ran"
    );
}

#[test]
fn a_render_thread_that_ends_with_no_result_or_a_failed_one_exits_3_after_the_stop_phase() {
    for name in ["thread_no_result", "thread_failed_result"] {
        let (seen, dir) = run(name);
        assert_eq!(seen.code, Some(3), "{name}: {}", seen.stdout);
        assert!(seen.stdout.contains("unproven"), "{name}: {}", seen.stdout);
        assert_nothing_released(&dir, name);
        assert!(
            dir.has("ui_shutdown") && dir.has("gameplay_shutdown"),
            "{name}: both shutdown() ran"
        );
    }
}

#[test]
fn an_unproven_loop_end_runs_both_shutdowns_and_then_exits_3() {
    let (seen, dir) = run("unproven_loop_end");
    assert_eq!(seen.code, Some(3), "{}", seen.stdout);
    assert!(dir.has("ui_shutdown"), "the ui VM's shutdown() ran");
    assert!(
        dir.has("gameplay_shutdown"),
        "the gameplay VM's shutdown() ran"
    );
    let order = |needle: &str| {
        seen.stdout
            .find(needle)
            .unwrap_or_else(|| panic!("{needle}: {}", seen.stdout))
    };
    assert!(
        order("run failed:") < order("shutdown complete"),
        "the stop phase follows the failed run: {}",
        seen.stdout
    );
    assert_nothing_released(&dir, "unproven_loop_end");
}

#[test]
fn a_vm_owner_panic_with_the_latch_set_keeps_its_accepted_handling() {
    let (seen, dir) = run("owner_panic");
    // Reported as that owner's failure, then the normal, proven shutdown: status 1, not 3.
    assert_eq!(seen.code, Some(1), "{}", seen.stdout);
    assert!(
        seen.stdout.contains("a forced panic in the VM owner"),
        "{}",
        seen.stdout
    );
    assert!(
        dir.has("rec-destroy_window") && dir.has("rec-terminate"),
        "the proven teardown ran"
    );
    assert!(
        dir.has("gameplay_shutdown"),
        "the other VM shut down normally"
    );
}

#[test]
fn a_panic_on_another_thread_that_is_not_a_vm_owner_with_the_latch_set_exits_3() {
    let (seen, dir) = run("other_thread_panic");
    assert_eq!(seen.code, Some(3), "{}", seen.stdout);
    assert!(
        seen.stdout
            .contains("a forced panic on a thread that is not a VM owner"),
        "{}",
        seen.stdout
    );
    assert_nothing_released(&dir, "other_thread_panic");
}

// ---------------------------------------------------------------------------------------------
// Late callback failures (spec §3.5, review 1 B1 and B3)
// ---------------------------------------------------------------------------------------------

/// How many times `needle` occurs.
pub(super) fn count(text: &str, needle: &str) -> usize {
    text.matches(needle).count()
}

/// A late callback failure was logged exactly once, with its traceback, as a record of its own.
fn assert_late_failure_logged_once(stdout: &str) {
    assert_eq!(count(stdout, "ui callback opened failed: "), 1, "{stdout}");
    assert_eq!(count(stdout, "late callback failure"), 1, "{stdout}");
    assert!(stdout.contains("stack traceback"), "{stdout}");
}

#[test]
fn a_late_callback_failure_after_a_presenter_failure_is_logged_once_when_it_arrives_within_the_drain()
 {
    let (seen, _dir) = run("late_after_primary_in_drain");
    assert_eq!(seen.code, Some(1), "{}", seen.stdout);
    assert_eq!(
        count(
            &seen.stdout,
            "run failed: the presenter failed: primary presenter failure"
        ),
        1,
        "the primary failure stays the run's failure: {}",
        seen.stdout
    );
    assert_late_failure_logged_once(&seen.stdout);
    assert!(
        !seen.stdout.contains("still running at shutdown"),
        "the callback ended within the drain: {}",
        seen.stdout
    );
    // The late failure is its own record, not a second `run failed`.
    assert_eq!(count(&seen.stdout, "run failed:"), 1, "{}", seen.stdout);
}

#[test]
fn a_late_callback_failure_after_a_presenter_failure_is_logged_once_when_it_arrives_in_the_stop_phase()
 {
    let (seen, _dir) = run("late_after_primary_in_stop");
    assert_eq!(seen.code, Some(1), "{}", seen.stdout);
    assert_eq!(
        count(
            &seen.stdout,
            "run failed: the presenter failed: primary presenter failure"
        ),
        1,
        "{}",
        seen.stdout
    );
    assert_eq!(
        count(&seen.stdout, "ui callback opened still running at shutdown"),
        1,
        "{}",
        seen.stdout
    );
    assert_late_failure_logged_once(&seen.stdout);
    let at = |needle: &str| {
        seen.stdout
            .find(needle)
            .unwrap_or_else(|| panic!("{needle}: {}", seen.stdout))
    };
    assert!(
        at("still running at shutdown") < at("run failed:")
            && at("run failed:") < at("ui callback opened failed: "),
        "the warning, then the primary failure, then the late callback failure (after the stop phase): {}",
        seen.stdout
    );
    assert_eq!(count(&seen.stdout, "run failed:"), 1, "{}", seen.stdout);
}

#[test]
fn an_escape_queued_behind_a_held_callback_adds_its_own_warning_and_changes_nothing_else() {
    let (seen, _dir) = run("escape_behind_held_callback");
    assert_eq!(seen.code, Some(1), "{}", seen.stdout);
    // The held `opened` and the close request queued behind it are both still running at the drain bound.
    assert_eq!(
        count(&seen.stdout, "ui callback opened still running at shutdown"),
        1,
        "{}",
        seen.stdout
    );
    assert_eq!(
        count(
            &seen.stdout,
            "ui callback close_request still running at shutdown"
        ),
        1,
        "{}",
        seen.stdout
    );
    // The close callback declines as the fixture intends, after the held callback failed.
    assert_eq!(
        count(&seen.stdout, "declined close request from key"),
        1,
        "{}",
        seen.stdout
    );
    assert_late_failure_logged_once(&seen.stdout);
    assert_eq!(count(&seen.stdout, "run failed:"), 1, "{}", seen.stdout);
    assert!(
        seen.stdout.contains("window closed") || seen.stdout.contains("runtime: shutdown complete"),
        "{}",
        seen.stdout
    );
}

// ---------------------------------------------------------------------------------------------
// Late presenter failures (CK-73): reported once, status 1, unless an incomplete cleanup makes it 3
// ---------------------------------------------------------------------------------------------

/// The run's failure record names this presenter failure, once.
fn assert_run_failed_with(stdout: &str, message: &str) {
    assert_eq!(
        count(
            stdout,
            &format!("run failed: the presenter failed: {message}")
        ),
        1,
        "{stdout}"
    );
    assert_eq!(count(stdout, message), 1, "reported once: {stdout}");
}

/// The proven teardown ran, in full, around the failure.
fn assert_torn_down_and_stopped(dir: &Dir) {
    assert!(
        dir.has("rec-destroy_window") && dir.has("rec-terminate"),
        "the proven teardown ran"
    );
    assert!(dir.has("ui_shutdown") && dir.has("gameplay_shutdown"));
}

#[test]
fn a_presenter_failure_published_while_stopping_fails_a_proven_close_with_status_1() {
    let (seen, dir) = run("late_failure_after_close");
    assert_eq!(seen.code, Some(1), "{}", seen.stdout);
    assert_run_failed_with(&seen.stdout, "late GPU error");
    assert_eq!(count(&seen.stdout, "ERROR window:"), 0, "{}", seen.stdout);
    assert_torn_down_and_stopped(&dir);
}

#[test]
fn a_presenter_failure_published_while_stopping_fails_a_quit_with_status_1_not_a_signal_status() {
    let (seen, dir) = run("late_failure_after_quit");
    assert_eq!(seen.code, Some(1), "{}", seen.stdout);
    assert_run_failed_with(&seen.stdout, "late GPU error");
    assert_torn_down_and_stopped(&dir);
}

#[test]
fn two_late_presenter_failures_are_one_run_failure_and_one_record() {
    let (seen, dir) = run("two_late_failures_in_presenter");
    assert_eq!(seen.code, Some(1), "{}", seen.stdout);
    assert_run_failed_with(&seen.stdout, "first late GPU error");
    assert_eq!(
        count(
            &seen.stdout,
            "ERROR window: the presenter failed: second late GPU error"
        ),
        1,
        "{}",
        seen.stdout
    );
    assert_eq!(count(&seen.stdout, "second late GPU error"), 1);
    assert_torn_down_and_stopped(&dir);
}

#[test]
fn a_late_presenter_failure_next_to_an_earlier_one_keeps_the_earlier_as_the_runs_failure() {
    let (seen, dir) = run("late_failure_after_primary_presenter_failure");
    assert_eq!(seen.code, Some(1), "{}", seen.stdout);
    assert_run_failed_with(&seen.stdout, "primary presenter failure");
    assert_eq!(
        count(
            &seen.stdout,
            "ERROR window: the presenter failed: late GPU error"
        ),
        1,
        "{}",
        seen.stdout
    );
    assert_eq!(count(&seen.stdout, "run failed:"), 1, "{}", seen.stdout);
    assert_torn_down_and_stopped(&dir);
}

#[test]
fn a_late_presenter_failure_next_to_a_ui_vm_failure_is_its_own_record() {
    let (seen, dir) = run("late_failure_after_ui_failure");
    assert_eq!(seen.code, Some(1), "{}", seen.stdout);
    assert_eq!(
        count(&seen.stdout, "run failed: the ui VM failed: "),
        1,
        "{}",
        seen.stdout
    );
    assert!(
        seen.stdout.contains("a forced panic in the VM owner"),
        "{}",
        seen.stdout
    );
    assert_eq!(
        count(
            &seen.stdout,
            "ERROR window: the presenter failed: late GPU error"
        ),
        1,
        "{}",
        seen.stdout
    );
    // The dead UI VM runs no shutdown(); the proven teardown and the other VM's shutdown are as usual.
    assert!(dir.has("rec-destroy_window") && dir.has("rec-terminate"));
    assert!(dir.has("gameplay_shutdown"));
}

#[test]
fn a_late_presenter_failure_with_an_unproven_cleanup_exits_3_keeps_everything_and_still_reports_it()
{
    let (seen, dir) = run("late_failure_with_unproven_cleanup");
    assert_eq!(seen.code, Some(3), "{}", seen.stdout);
    assert_nothing_released(&dir, "late_failure_with_unproven_cleanup");
    assert!(seen.stdout.contains("unproven"), "{}", seen.stdout);
    assert_eq!(
        count(
            &seen.stdout,
            "ERROR window: the presenter failed: late GPU error"
        ),
        1,
        "{}",
        seen.stdout
    );
    assert!(
        dir.has("ui_shutdown") && dir.has("gameplay_shutdown"),
        "the normal stop phase still ran"
    );
}
