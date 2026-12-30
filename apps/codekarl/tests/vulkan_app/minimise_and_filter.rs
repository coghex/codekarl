//! Window minimise/restore, SIGTERM while minimised, and input-filter symbol isolation checks.

use std::{
    env,
    ffi::OsStr,
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use super::common::BINARY;
use super::harness::{Fixture, assert_in_order, finish, signal, start_with};
use super::lifecycle_cases::{
    LIFECYCLE_HELPERS, assert_reconciled, final_record, lifecycle_config,
};

// ---------------------------------------------------------------------------------------------
// Minimise (CK-159 test 6): every transition is acknowledged by the window's actual state
// ---------------------------------------------------------------------------------------------

/// After ten updates the script asks for the minimise; the worker's driver miniaturizes the window, waits until it reads
/// miniaturized (then writes "minimised"), deminiaturizes it and waits until it reads not miniaturized and visible (then
/// writes "restored"). The first update that finds the "restored" marker logs `update after restore` and the script closes.
const MINIMISE_RESTORE: &str = r"
local count, requested, closed = 0, false, false
function startup()
  frame.on_update(function(f)
    count = count + 1
    if count == 10 and not requested then
      requested = true
      touch(DIR .. 'min_request')
      log.info('minimise requested')
    end
    if not closed and exists(DIR .. 'restored') then
      closed = true
      log.info('update after restore')
      window.close()
    end
    if count > 100000 and not closed then
      closed = true
      log.info('gave up')
      window.close()
    end
  end)
  window.open{title = 'minimise', width = 400, height = 160, clear = {0.1, 0.2, 0.3}}
end
";

/// The script asks for the minimise as soon as the window is open and then waits for the end.
const MINIMISE_HOLD: &str = r"
window.on_opened(function()
  touch(DIR .. 'min_request')
  log.info('minimise requested')
end)
function startup()
  window.open{title = 'minimised', width = 400, height = 160, clear = {0.1, 0.2, 0.3}}
end
";

pub(super) fn a_minimised_window_is_restored_and_the_next_update_closes_the_run() {
    let fixture = Fixture::new();
    let config = fixture.windowed(
        &lifecycle_config(),
        &format!("{LIFECYCLE_HELPERS}\n{MINIMISE_RESTORE}"),
    );
    let worker = start_with(
        &[OsStr::new("--config"), config.as_os_str()],
        Some(("restore", &fixture.scratch.0)),
    );
    let seen = finish(worker);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "window: window opened",
            "minimise requested",
            "update after restore",
            "window: window closed",
            "runtime: shutdown complete",
        ],
    );
    assert!(
        fixture.has("minimised") && fixture.has("restored"),
        "both transitions were acknowledged by the window's state"
    );
    assert!(
        !seen.stdout.contains("ERROR")
            && !seen.stdout.contains("incomplete")
            && !seen.stdout.contains("gave up"),
        "{}",
        seen.stdout
    );
    assert_reconciled(&final_record(&seen.stdout));
}

pub(super) fn sigterm_while_the_window_is_minimised_exits_143_with_a_proven_presenter_end() {
    let fixture = Fixture::new();
    let config = fixture.windowed(
        &lifecycle_config(),
        &format!("{LIFECYCLE_HELPERS}\n{MINIMISE_HOLD}"),
    );
    let mut worker = start_with(
        &[OsStr::new("--config"), config.as_os_str()],
        Some(("hold", &fixture.scratch.0)),
    );
    // The driver acknowledges the minimise by the window's state and then writes the marker; a missing acknowledgement ends
    // the run with the driver's reason instead of falling back to an ordinary visible-window end.
    let marker = fixture.path("minimised");
    let give_up = Instant::now() + Duration::from_secs(40);
    while !marker.exists() && !fixture.has("driver_failed") {
        assert!(
            Instant::now() < give_up,
            "the minimised marker never appeared"
        );
        thread::sleep(Duration::from_millis(10));
    }
    if marker.exists() {
        signal(&mut worker, libc::SIGTERM);
    }
    let seen = finish(worker);
    assert!(
        marker.exists(),
        "the window was never acknowledged minimised"
    );
    assert_eq!(seen.code, Some(143), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "window: window opened",
            "minimise requested",
            "received SIGTERM, quitting",
            "window: window closed",
            "runtime: shutdown complete",
        ],
    );
    assert!(
        !seen.stdout.contains("ERROR")
            && !seen.stdout.contains("incomplete")
            && !seen.stdout.contains("unproven"),
        "{}",
        seen.stdout
    );
    assert_reconciled(&final_record(&seen.stdout));
}

// ---------------------------------------------------------------------------------------------
// The guard: the filter's symbols are in the test-only archive and in no production artifact
// ---------------------------------------------------------------------------------------------

/// The names the test support exports.
const FILTER_SYMBOLS: [&str; 15] = [
    "ck_app_t_install_input_filter",
    "ck_app_t_dropped_keys",
    "ck_app_t_start_typist",
    "ck_app_t_typist_mask",
    "ck_app_t_post_key",
    "ck_app_t_schedule_map_keys",
    "ck_app_t_schedule_map_pointer",
    "ck_app_t_schedule_map_select",
    "ck_app_t_schedule_places_list",
    "ck_app_t_schedule_ui_pointer",
    "ck_app_t_schedule_sim_keys",
    "ck_app_t_schedule_key_files",
    "ck_app_t_miniaturize",
    "ck_app_t_deminiaturize",
    "ck_app_t_window_state",
];

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

/// The filter lives in this test's archive and in neither the `codekarl` binary nor any `libcodekarl` artifact built beside
/// this executable.
pub(super) fn input_filter_isolation() -> Result<(), String> {
    let archive = fs::read(env!("CK_CODEKARL_TESTING_ARCHIVE"))
        .map_err(|error| format!("isolation: the test support archive cannot be read: {error}"))?;
    for name in FILTER_SYMBOLS {
        if !contains(&archive, name) {
            return Err(format!("isolation: the test support archive lacks {name}"));
        }
    }
    let binary = fs::read(BINARY).map_err(|error| format!("isolation: {BINARY}: {error}"))?;
    if contains(&binary, "ck_app_t_") {
        return Err("isolation: the codekarl binary contains test support (ck_app_t_)".to_owned());
    }
    let exe = env::current_exe().map_err(|error| format!("isolation: {error}"))?;
    let directory = exe
        .parent()
        .ok_or("isolation: the test executable has no directory")?;
    let mut libraries = 0;
    for entry in fs::read_dir(directory).map_err(|error| format!("isolation: {error}"))? {
        let path = entry.map_err(|error| format!("isolation: {error}"))?.path();
        let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
        if name.starts_with("libcodekarl-")
            && Path::new(name).extension().is_some_and(|e| e == "rlib")
        {
            libraries += 1;
            let bytes = fs::read(&path).map_err(|error| format!("isolation: {name}: {error}"))?;
            if contains(&bytes, "ck_app_t_") {
                return Err(format!(
                    "isolation: {name} contains test support (ck_app_t_)"
                ));
            }
        }
    }
    if libraries == 0 {
        return Err("isolation: no libcodekarl artifact was found to check".to_owned());
    }
    Ok(())
}
