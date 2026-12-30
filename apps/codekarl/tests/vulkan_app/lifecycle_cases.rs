//! Texture lifecycle, metrics reporting, validation rule, and synthetic focus-loss cases.

use std::{ffi::OsStr, thread, time::Duration};

use super::harness::{
    Fixture, assert_in_order, assert_no_validation, count, run_windowed, start, wait_for,
};
use super::map_cases::shipped_assets;
use super::{activation_watch, mode, supervisor::Seen, validation_rule};

// ---------------------------------------------------------------------------------------------
// The texture lifecycle on a real window, scripts driving themselves (CK-159 test 5)
// ---------------------------------------------------------------------------------------------
//
// The scripts drive everything themselves from their frame callback and log what they observe; the window is closed by the
// script (`window.close()`), never by a key. A script closes only after the supervisor released it (`HOLD`), so a typing run
// proves its keys were dropped. No case asserts an order between `Opened`, the first-frame record and a first `ready`: a
// startup load may finish before the window opens and the first-frame report is consumed asynchronously.

/// Lua helpers of the lifecycle scripts: whether the supervisor released the window, and the close once a script is done.
pub(super) const LIFECYCLE_HELPERS: &str = r"
local function released()
  return exists(HOLD)
end
local updates = 0
local MAX_UPDATES = 3000
-- Counts an update and closes the window once `done` holds and the supervisor released it (or gives up).
local function close_when(done)
  updates = updates + 1
  if (done and released()) or updates > MAX_UPDATES then
    if updates > MAX_UPDATES then log.info('gave up') end
    window.close()
  end
end
";

/// Three textures, loaded in `startup()` with a quad each: every one must become `ready`.
const PENDING_THEN_READY: &str = r"
local names = {'demo-quad.png', 'demo-scene/tile-02-stripes-v.png', 'demo-scene/tile-03-diagonal.png'}
local tokens, ready, settled = {}, {}, 0
function startup()
  for index, name in ipairs(names) do
    tokens[index] = texture.load(name)
    render.create_quad{texture = tokens[index], x = 20 + (index - 1) * 80, y = 20, width = 64, height = 64}
  end
  frame.on_update(function(f)
    for index, name in ipairs(names) do
      if not ready[index] then
        local status = texture.status(tokens[index])
        if status.state == 'ready' then
          ready[index] = true
          settled = settled + 1
          log.info('ready: ' .. name .. ' shown ' .. tostring(status.shown))
        end
      end
    end
    close_when(settled == #names)
  end)
  window.open{title = 'pending then ready', width = 400, height = 160, clear = {0.1, 0.2, 0.3}}
end
";

/// A quad of a file that does not exist keeps drawing: its status becomes `failed` with the error, and the run ends normally.
const FAILED_INITIAL_LOAD: &str = r"
local good, missing
local seen = {}
function startup()
  good = texture.load('demo-quad.png')
  missing = texture.load('demo-scene/no-such-tile.png')
  render.create_quad{texture = good, x = 20, y = 20, width = 64, height = 64}
  render.create_quad{texture = missing, x = 120, y = 20, width = 64, height = 64}
  frame.on_update(function(f)
    local status = texture.status(missing)
    if status.state == 'failed' and not seen.failed then
      seen.failed = true
      log.info('failed: ' .. tostring(status.error))
    end
    if texture.status(good).state == 'ready' and not seen.ready then
      seen.ready = true
      log.info('ready: good')
    end
    close_when(seen.failed and seen.ready)
  end)
  window.open{title = 'failed load', width = 400, height = 160, clear = {0.1, 0.2, 0.3}}
end
";

/// A quad moved on every update for sixty updates: no texture beyond the one loaded is ever created.
const MOVEMENT: &str = r"
local token, quad
local x, ready, moved = 20, false, 0
function startup()
  token = texture.load('demo-quad.png')
  quad = render.create_quad{texture = token, x = x, y = 20, width = 64, height = 64}
  frame.on_update(function(f)
    moved = moved + 1
    x = 20 + (moved % 200)
    render.set_position(quad, x, 20)
    if not ready and texture.status(token).state == 'ready' then
      ready = true
      log.info('ready: gem')
    end
    close_when(ready and moved >= 60)
  end)
  window.open{title = 'movement', width = 400, height = 160, clear = {0.1, 0.2, 0.3}}
end
";

/// `texture.reload`: a new revision becomes shown and the quad is unchanged.
const RELOAD: &str = r"
local token
local reloaded, shown_again = false, false
function startup()
  token = texture.load('demo-quad.png')
  render.create_quad{texture = token, x = 20, y = 20, width = 64, height = 64}
  frame.on_update(function(f)
    local status = texture.status(token)
    if not reloaded and status.state == 'ready' and status.shown == 1 then
      reloaded = true
      log.info('reload requested: revision ' .. tostring(texture.reload(token)))
    elseif reloaded and not shown_again and status.shown == 2 then
      shown_again = true
      log.info('reloaded: shown 2')
    end
    close_when(shown_again)
  end)
  window.open{title = 'reload', width = 400, height = 160, clear = {0.1, 0.2, 0.3}}
end
";

/// `render.destroy_quad` then `texture.release`: the texture retires before the run ends.
const RELEASE: &str = r"
local token, quad
local released_texture = false
function startup()
  token = texture.load('demo-quad.png')
  quad = render.create_quad{texture = token, x = 20, y = 20, width = 64, height = 64}
  frame.on_update(function(f)
    if not released_texture and texture.status(token).state == 'ready' then
      released_texture = true
      render.destroy_quad(quad)
      texture.release(token)
      log.info('released')
    end
    close_when(released_texture and updates > 60)
  end)
  window.open{title = 'release', width = 400, height = 160, clear = {0.1, 0.2, 0.3}}
end
";

/// A windowed configuration for the lifecycle scripts: glfw-vulkan, the shipped assets, nearest filtering, a paced update
/// source and the resource and render records at `debug`.
pub(super) fn lifecycle_config() -> String {
    format!(
        "[window]\nbackend = \"glfw-vulkan\"\n\n[render]\nfilter = \"nearest\"\nassets = '{}'\n\n\
         [frame]\nupdates_per_second = 60\n\n[log.categories]\nresources = \"debug\"\nrender = \"debug\"\n",
        shipped_assets().display()
    )
}

/// Runs a lifecycle `script` on a real window and returns what the run wrote. The run must end `Closed`, exit 0, with both
/// shutdowns after the close and no error or incomplete record.
fn lifecycle(script: &str) -> Seen {
    lifecycle_in(&lifecycle_config(), script)
}

/// [`lifecycle`] over this configuration text.
fn lifecycle_in(configuration: &str, script: &str) -> Seen {
    let fixture = Fixture::new();
    let config = fixture.windowed(configuration, &format!("{LIFECYCLE_HELPERS}\n{script}"));
    let seen = run_windowed(&fixture, &config, &[]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "runtime: window: glfw-vulkan",
            "window: window opened",
            "window: window closed",
            "runtime: shutdown complete",
        ],
    );
    assert!(
        !seen.stdout.contains("ERROR")
            && !seen.stdout.contains("incomplete")
            && !seen.stdout.contains("gave up"),
        "{}",
        seen.stdout
    );
    assert!(
        fixture.has("ui_shutdown") && fixture.has("gameplay_shutdown"),
        "both shutdown() ran"
    );
    seen
}

/// The run's final resource record (one line), asserting there is exactly one and that it is written once the VMs have
/// stopped and before the resources' own stop completes (the reconciliation is the stop's last step).
pub(super) fn final_record(text: &str) -> String {
    assert_eq!(
        count(text, "resources: final resources: "),
        1,
        "exactly one final resource record:\n{text}"
    );
    assert_in_order(
        text,
        &[
            "runtime: stopped ui",
            "resources: final resources: ",
            "runtime: stopped resources",
        ],
    );
    text.lines()
        .find(|line| line.contains("resources: final resources: "))
        .expect("the final record")
        .to_owned()
}

/// The number that follows `key` in `record`.
pub(super) fn number_after(record: &str, key: &str) -> u64 {
    let at = record
        .find(key)
        .unwrap_or_else(|| panic!("{key:?} not in {record}"));
    record[at + key.len()..]
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .and_then(|digits| digits.parse().ok())
        .unwrap_or_else(|| panic!("no number after {key:?} in {record}"))
}

/// A reconciled run: nothing live, retiring or referenced after `finish_teardown`, and a complete run.
pub(super) fn assert_reconciled(record: &str) {
    assert!(
        record.contains(" 0 live,")
            && record.contains(" 0 retiring,")
            && record.contains(" 0 referenced at finish_teardown"),
        "{record}"
    );
    assert!(record.ends_with("complete"), "{record}");
    // The Vulkan record writes its own figures (`bindless_slots=N` among them) and none of the Metal-only ones.
    assert!(
        record.contains("bindless_slots=") && !record.contains("instance buffer"),
        "{record}"
    );
}

/// The texture count of the Vulkan record: the loaded textures plus the checker the presenter makes first.
fn created(record: &str) -> u64 {
    number_after(record, "textures created ")
}

pub(super) fn pending_textures_become_ready_and_the_run_reconciles_to_zero() {
    let seen = lifecycle(PENDING_THEN_READY);
    // Independent textures settle in whatever order the loaders and the upload batches give: each exact ready/shown record is
    // required once, in no particular order relative to the others.
    for record in [
        "ready: demo-quad.png shown 1",
        "ready: demo-scene/tile-02-stripes-v.png shown 1",
        "ready: demo-scene/tile-03-diagonal.png shown 1",
    ] {
        assert_eq!(count(&seen.stdout, record), 1, "{record}: {}", seen.stdout);
    }
    let record = final_record(&seen.stdout);
    assert_eq!(
        created(&record),
        3 + 1,
        "three textures and the checker: {record}"
    );
    assert_reconciled(&record);
}

pub(super) fn a_missing_file_stays_a_failed_checker_quad_and_the_run_ends_normally() {
    let seen = lifecycle(FAILED_INITIAL_LOAD);
    assert!(seen.stdout.contains("failed: "), "{}", seen.stdout);
    assert!(seen.stdout.contains("no-such-tile.png"), "{}", seen.stdout);
    let record = final_record(&seen.stdout);
    // One texture was loaded (the good one) and the checker made: the missing file's quad drew the checker.
    assert_eq!(created(&record), 1 + 1, "{record}");
    assert_reconciled(&record);
}

pub(super) fn moving_a_quad_for_many_updates_uploads_nothing_but_a_reload_does() {
    // The movement case: 60 updates move the quad; the upload store created exactly the one texture loaded and the checker.
    let moved = lifecycle(MOVEMENT);
    let record = final_record(&moved.stdout);
    assert_eq!(created(&record), 1 + 1, "{record}");
    // The record carries the upload store's measured high-water bytes: one image was charged, and its staging with it.
    let single = number_after(&record, "upload texture peak ");
    assert!(single >= 4096, "{record}");
    assert!(
        number_after(&record, "upload staging peak ") >= 4096,
        "{record}"
    );
    assert_reconciled(&record);
    // The negative control: the same counter does move when something does upload (a reload creates a second texture).
    let reloaded = lifecycle(RELOAD);
    assert!(
        reloaded.stdout.contains("reload requested: revision 2"),
        "{}",
        reloaded.stdout
    );
    assert!(
        reloaded.stdout.contains("reloaded: shown 2"),
        "{}",
        reloaded.stdout
    );
    let record = final_record(&reloaded.stdout);
    assert_eq!(created(&record), 2 + 1, "{record}");
    assert_reconciled(&record);
}

/// The setting reaches the presenter (CK-128, now on `glfw-vulkan`): a fixture with `max_textures = 8`, `max_extra_revisions = 8`
/// and `bindless_texture_slots = 17` (the rule's exact minimum) ends with `bindless_slots=17` in the final record, the observed
/// capacity of the tables the presenter allocated, and the notice says so once; the default configuration shows 4096 (the
/// negative control: a hard-coded count would show the same number twice).
pub(super) fn the_configured_bindless_slot_count_reaches_the_presenter_and_the_final_record() {
    let small = format!(
        "{}\n[resources]\nmax_textures = 8\nmax_extra_revisions = 8\n",
        lifecycle_config().replace("[render]\n", "[render]\nbindless_texture_slots = 17\n")
    );
    let seen = lifecycle_in(&small, MOVEMENT);
    let record = final_record(&seen.stdout);
    assert_eq!(number_after(&record, "bindless_slots="), 17, "{record}");
    assert_eq!(
        created(&record),
        2,
        "the loaded texture and the checker: {record}"
    );
    assert_eq!(
        count(
            &seen.stdout,
            "render: bindless table of 17 slots (vkGetDescriptorSetLayoutSupport: "
        ),
        1,
        "{}",
        seen.stdout
    );
    assert_reconciled(&record);
    let default = lifecycle(MOVEMENT);
    let record = final_record(&default.stdout);
    assert_eq!(number_after(&record, "bindless_slots="), 4_096, "{record}");
}

// Frame timing on a real window (milestone 5.5, issue 6, part B): `diagnostics.metrics_mark` and the one `metrics` record
// ---------------------------------------------------------------------------------------------

/// A moving quad, as `MOVEMENT`, whose script marks the measured window once its texture is ready (twice: the second call changes
/// nothing) and closes after many more updates.
const MARKED: &str = r"
local token, quad
local x, ready, marked = 20, false, false
function startup()
  token = texture.load('demo-quad.png')
  quad = render.create_quad{texture = token, x = x, y = 20, width = 64, height = 64}
  frame.on_update(function(f)
    x = 20 + (updates % 200)
    render.set_position(quad, x, 20)
    if not ready and texture.status(token).state == 'ready' then
      ready = true
      log.info('ready: gem')
    end
    if ready and not marked then
      marked = true
      diagnostics.metrics_mark()
      diagnostics.metrics_mark()
      log.info('marked')
    end
    close_when(marked and updates > 300)
  end)
  window.open{title = 'marked', width = 400, height = 160, clear = {0.1, 0.2, 0.3}}
end
";

/// The configuration of the lifecycle scripts with the `metrics` record shown.
fn metrics_config() -> String {
    format!("{}metrics = \"debug\"\n", lifecycle_config())
}

/// The run's one `metrics` record, asserting there is exactly one record in the category (nothing is written per frame) and that it
/// comes while the run is up, before the shutdown completes.
fn metrics_record(text: &str) -> String {
    assert_eq!(
        count(text, "metrics: "),
        1,
        "exactly one record in the category:\n{text}"
    );
    assert_in_order(
        text,
        &[
            "runtime: window: glfw-vulkan",
            "metrics: run: frames=",
            "runtime: shutdown complete",
        ],
    );
    text.lines()
        .find(|line| line.contains("metrics: "))
        .expect("the metrics record")
        .to_owned()
}

/// The number after `key` at or after `from` in `record`.
fn number_in(record: &str, from: &str, key: &str) -> u64 {
    let at = record
        .find(from)
        .unwrap_or_else(|| panic!("{from:?} not in {record}"));
    number_after(&record[at..], key)
}

/// A marked `glfw-vulkan` run writes exactly one record: the measured window beside the whole-run totals, both owners' readings of the
/// same window final, the second mark counted, and the sources the device does not offer said (never a zero in their place).
pub(super) fn a_marked_run_writes_one_metrics_record_with_the_window_beside_the_totals() {
    let seen = lifecycle_in(&metrics_config(), MARKED);
    assert_no_validation(&seen);
    let record = metrics_record(&seen.stdout);
    for field in [
        "run: frames=",
        " skipped=",
        " invalid_marks=",
        " invalid_gpu=",
        " presented=",
        " not_presented=",
        " presentation_expired=",
        " outstanding=",
        " draw_calls_max=",
        " instances_max=",
        "cpu_total[n=",
        "build[n=",
        "encode[n=",
        "ledger[n=",
        "acquire[n=",
        "gpu[n=",
        "presentation_interval[n=",
        "run updates delivered=",
        "timing_lost=",
        "uploads: files_decoded=",
        " textures_created(native)=",
        " textures_ready=",
        "; window id=1 start=",
        " end=",
        " duration=",
        " marks_after_the_first=1",
        "; presenter window adopted=",
        " late_adopted=false end_overrun=false",
        "; window: frames=",
        "; loop window adopted=",
        " window updates delivered=",
    ] {
        assert!(record.contains(field), "{field:?} missing from {record}");
    }
    assert_eq!(number_after(&record, "files_decoded="), 1, "{record}");
    assert_eq!(number_after(&record, "textures_ready="), 1, "{record}");
    let frames = number_after(&record, "run: frames=");
    let window_frames = number_in(&record, "; window: frames=", "frames=");
    assert!(
        frames > 0 && window_frames > 0 && window_frames <= frames,
        "{record}"
    );
    assert_eq!(
        number_in(&record, "; window: frames=", "cpu_total[n="),
        window_frames,
        "one CPU total per frame in the window: {record}"
    );
    assert_eq!(
        number_in(&record, "; window: frames=", "draw_calls_max="),
        1,
        "one draw per frame through the table: {record}"
    );
    assert!(
        number_in(&record, "; window id=1", "duration=") > 0,
        "{record}"
    );
    assert!(
        number_in(&record, "; loop window", "window updates delivered=") > 0,
        "{record}"
    );
    assert_eq!(
        record.matches("complete=true").count(),
        2,
        "both owners' readings are final: {record}"
    );
    // A source the device does not offer is said, with its reason; where it is offered there is no note.
    for (note, reason) in [
        ("gpu: unavailable", "timestampValidBits 0"),
        (
            "presentation: unavailable",
            "VK_GOOGLE_display_timing not advertised",
        ),
    ] {
        if record.contains(note) {
            assert!(record.contains(reason), "{record}");
        }
    }
}

/// A run that never marks reports the whole-run totals only.
pub(super) fn a_run_without_a_mark_reports_the_totals_only() {
    let seen = lifecycle_in(&metrics_config(), MOVEMENT);
    assert_no_validation(&seen);
    let record = metrics_record(&seen.stdout);
    assert!(
        record.contains("window: none (no metrics_mark)"),
        "{record}"
    );
    assert!(!record.contains("presenter window"), "{record}");
    assert!(number_after(&record, "run: frames=") > 0, "{record}");
}

/// The output rule over supplied outputs (the same function every case's output goes through): the one genuinely tolerated
/// record passes, and every substitute fails, whatever the counts.
pub(super) fn the_validation_output_rule_accepts_only_a_marked_record_naming_the_tolerated_vuid() {
    validation_rule::supplied_outputs_behave();
}

pub(super) fn destroying_the_quad_and_releasing_the_texture_retires_it_before_the_run_ends() {
    let seen = lifecycle(RELEASE);
    assert!(seen.stdout.contains("released"), "{}", seen.stdout);
    let record = final_record(&seen.stdout);
    assert_eq!(created(&record), 1 + 1, "{record}");
    assert_reconciled(&record);
}

pub(super) fn update_driven_worker_continues_after_synthetic_focus_loss() {
    let seen = lifecycle(MOVEMENT);
    assert!(
        seen.stdout
            .contains("test-support: synthetic FocusLost consumed by the shared window loop"),
        "{}",
        seen.stdout
    );
    assert!(
        seen.stdout.contains("runtime: shutdown complete"),
        "{}",
        seen.stdout
    );
}

pub(super) fn synthetic_focus_loss_without_worker_opt_in_keeps_the_pause() {
    let fixture = Fixture::new();
    let config = fixture.windowed(
        &lifecycle_config(),
        &format!("{LIFECYCLE_HELPERS}\n{MOVEMENT}"),
    );
    let args = [OsStr::new("--config"), config.as_os_str()];
    let mut worker = start(&args);
    wait_for(
        &mut worker,
        "test-support: synthetic FocusLost consumed by the shared window loop",
        Duration::from_secs(10),
    );
    // The opted-in movement fixture completes in about a second here; the longer observation
    // makes an accidental opt-in or a resumed update observable in this negative control.
    // On the expected timeout, wait_for kills and reaps its child as part of the failed wait.
    let result = worker
        .live
        .wait_for("runtime: shutdown complete", Duration::from_secs(4));
    assert!(
        result
            .as_ref()
            .is_err_and(|error| { error.contains("no \"runtime: shutdown complete\" in time") }),
        "without the update opt-in, injected FocusLost must retain the normal update pause: {result:?}"
    );
    activation_watch::assert_report(
        &worker.report.with_extension("activation"),
        "vulkan.app",
        thread::current().name().unwrap_or("vulkan-app-worker"),
        mode().word(),
    );
}
