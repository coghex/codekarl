//! Window lifecycle, map pointer/hover/selection, places list, map modes, and sim-key cases.

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::Duration,
};

use super::harness::{
    Fixture, assert_between, assert_in_order, count, finish, lua_path, run, run_windowed, start,
    wait_for, wait_for_drops,
};
use super::worker::wait_for_file;
use super::{
    TIME_BAR_CASE, UI_POINTER_CASE, map_modes_witness, map_selection_fixture, places_list_witness,
    supervisor::Seen, time_bar_witness, ui_pointer_streams,
};

// ---------------------------------------------------------------------------------------------
// The cases
// ---------------------------------------------------------------------------------------------

/// The repository's committed `assets` directory (it holds the demonstration's placeholder image).
pub(super) fn shipped_assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets")
        .canonicalize()
        .expect("the shipped assets directory")
}

pub(super) fn a_window_opened_and_closed_by_the_script_exits_0_and_both_shutdowns_follow_the_close()
{
    let fixture = Fixture::new();
    let config = fixture.vulkan(
        "window.open{title='close me', width=200, height=150, clear={0.2, 0.3, 0.4}}\nwindow.on_opened(function() wait_for(HOLD) window.close() end)",
    );
    let seen = run_windowed(&fixture, &config, &[]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "runtime: window: glfw-vulkan",
            "runtime: start-up complete",
            "window: window opened",
            "window: window closed",
            "runtime: shutdown complete",
        ],
    );
    assert_between(
        &seen.stdout,
        "window: window closed",
        "runtime: shutdown complete",
        &["ui shutdown", "gameplay shutdown"],
    );
    assert!(
        fixture.has("ui_shutdown") && fixture.has("gameplay_shutdown"),
        "both shutdown() ran"
    );
    assert_eq!(count(&seen.stdout, "window: window opened"), 1);
    assert!(!seen.stdout.contains("ERROR"), "{}", seen.stdout);
}

pub(super) fn a_fixture_map_opens_pans_and_zooms_from_marked_pointer_events_and_closes_normally() {
    let fixture = Fixture::new();
    let map = fixture.map_fixture();
    let config_text = format!(
        "[window]\nbackend = \"glfw-vulkan\"\n\n[map]\ndirectory = '{}'\n\n[frame]\nupdates_per_second = 60\n",
        map.display()
    );
    let body = r"
function startup()
  local updates = 0
  frame.on_update(function()
    updates = updates + 1
    if updates >= 30 then window.close() end
  end)
  window.on_opened(function() wait_for(HOLD) end)
  window.open{title = 'map controls', width = 400, height = 240, clear = {0, 0, 0}}
end
";
    let config = fixture.windowed(&config_text, body);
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
        !seen.stdout.contains("ERROR") && !seen.stdout.contains("incomplete"),
        "{}",
        seen.stdout
    );
    for event in [
        "pointer down",
        "pointer move",
        "pointer up",
        "pointer scroll-lines",
        "unmarked dropped 1",
    ] {
        assert!(
            seen.stdout.lines().any(|line| line == event),
            "{event}: {}",
            seen.stdout
        );
    }
    assert!(seen.stdout.lines().any(|line| line.starts_with("camera ")));
}

pub(super) fn a_ui_hit_captures_a_click_while_an_outside_drag_pans_the_map() {
    let fixture = Fixture::new();
    let map = fixture.map_fixture();
    let config_text = format!(
        "[window]\nbackend = \"glfw-vulkan\"\n\n[map]\ndirectory = '{}'\n\n[frame]\nupdates_per_second = 60\n",
        map.display()
    );
    let body = r#"
local directory = assert(os.getenv('CK_VULKAN_TEST_UI_POINTER'))
function startup()
render.set_hit("fixture_panel", {{x=0, y=0, width=40, height=40}})
local down, up, published = false, false, false
frame.on_update(function(update)
  if not published then
    published = true
    log.info("ui-hit-published")
  end
  for _, event in ipairs((update.pointer and update.pointer.events) or {}) do
    log.info("ui-pointer " .. event.kind .. " " .. (event.key or "false"))
    if event.kind == "down" and event.key == "fixture_panel" then down = true end
    if event.kind == "up" and event.key == "fixture_panel" then up = true end
  end
  if down and up then
    local marker = io.open(directory .. "/ui-click-received", "w")
    if marker then marker:write("x"); marker:close() end
  end
  local sidecar = io.open(assert(os.getenv('CK_MAP_TEST_CAMERA_OBSERVATION')), "r")
  if sidecar then
    local records = sidecar:read("*a")
    sidecar:close()
    local before = records:match("(camera [^\n]+)\n")
    local after = records:match("map%-drag%-dispatched\n.-(camera [^\n]+)\n")
    if before and after and before ~= after then window.close() end
  end
end)
window.on_opened(function() wait_for(HOLD) end)
window.open{title='UI pointer routing', width=400, height=240, clear={0,0,0}}
end
"#;
    let config = fixture.windowed(&config_text, body);
    UI_POINTER_CASE.store(true, Ordering::SeqCst);
    let args: Vec<&OsStr> = vec![OsStr::new("--config"), config.as_os_str()];
    let mut worker = start(&args);
    wait_for(
        &mut worker,
        "window: window opened",
        Duration::from_secs(30),
    );
    wait_for_drops(&worker);
    fixture.release();
    wait_for(
        &mut worker,
        "lua.ui: ui-hit-published",
        Duration::from_secs(30),
    );
    let markers = worker.report.parent().expect("worker scratch directory");
    fs::write(markers.join("ui-hit-go"), "x").expect("release the observed UI click");
    let seen = finish(worker);
    UI_POINTER_CASE.store(false, Ordering::SeqCst);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_ui_pointer_streams(&seen, "Vulkan");
}

pub(super) fn a_fixture_scenario_time_bar_changes_speed_pause_and_captures_a_gap_drag() {
    let fixture = Fixture::new();
    let scenario = fixture.scenario_fixture();
    time_bar_witness::install_fixture_assets(&fixture.path(""), &fixture.path("assets"));
    let config_text = format!(
        "[game]\nscenario = '{}'\nsaves = '{}'\n\n[frame]\nupdates_per_second = 60\n",
        scenario.display(),
        fixture.path("saves").display()
    );
    let config = fixture.windowed(
        &format!("[window]\nbackend = \"glfw-vulkan\"\n\n{config_text}"),
        &format!(
            "{}\nwindow.on_opened(function() wait_for(HOLD) end)\n",
            time_bar_witness::script()
        ),
    );
    TIME_BAR_CASE.store(true, Ordering::SeqCst);
    let args: Vec<&OsStr> = vec![OsStr::new("--config"), config.as_os_str()];
    let mut worker = start(&args);
    let markers = worker
        .report
        .parent()
        .expect("the worker marker directory")
        .to_path_buf();
    wait_for(
        &mut worker,
        "window: window opened",
        Duration::from_secs(30),
    );
    wait_for_drops(&worker);
    fixture.release();
    let within = Duration::from_secs(30);
    wait_for(&mut worker, "lua.ui: time-bar speed 3 load boxes 3", within);
    wait_for_file(&markers.join("time-bar-speed3-paused"), within)
        .unwrap_or_else(|error| panic!("{error}"));
    fs::write(markers.join("time-bar-go"), "x").expect("release the fast-forward click");
    wait_for(&mut worker, "lua.ui: time-bar speed 4 load boxes 4", within);
    wait_for(
        &mut worker,
        "lua.ui: time-bar speed 4 running boxes 4",
        within,
    );
    wait_for(&mut worker, "lua.ui: time-bar box up", within);
    wait_for(&mut worker, "window: window closed", within);
    let seen = finish(worker);
    TIME_BAR_CASE.store(false, Ordering::SeqCst);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    time_bar_witness::validate(&seen.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", seen.stdout));
}

pub(super) fn time_bar_output_assertion_rejects_the_capture_and_accepts_a_doctored_drag_offline() {
    time_bar_witness::captured_failure_and_doctored_output_are_checked_offline();
}

pub(super) fn assert_ui_pointer_streams(seen: &Seen, backend: &str) {
    // The helper's sidecar is appended after process stdout. Its marker handshake guarantees the cross-stream order:
    // it injects the drag only after Lua observed down+up and wrote ui-click-received.
    ui_pointer_streams::validate_combined_output(&seen.stdout, backend)
        .unwrap_or_else(|error| panic!("{error}: {}", seen.stdout));
}

pub(super) fn lat_lon_for_fixture_cell(x: i32, y: i32) -> (f64, f64) {
    let radius = 6_378_137.0_f64;
    let half = std::f64::consts::PI * radius;
    let x_metres = (f64::from(x) + 0.5) * 839.0;
    let y_metres = (f64::from(y) + 0.5) * 839.0;
    let longitude = ((x_metres - half) / radius).to_degrees();
    let latitude = 2.0 * ((half - y_metres) / radius).exp().atan() - std::f64::consts::FRAC_PI_2;
    (latitude.to_degrees(), longitude)
}

pub(super) fn a_fixture_scenario_hover_delivers_a_place_name_and_nil_after_moving_away() {
    let fixture = Fixture::new();
    let scenario = fixture.location_scenario_fixture();
    let config_text = format!(
        "[window]\nbackend = \"glfw-vulkan\"\n\n[game]\nscenario = '{}'\nsaves = '{}'\n\n[map]\nscroll_points_per_step = 1\n\n[frame]\nupdates_per_second = 60\n",
        scenario.display(),
        fixture.path("saves").display()
    );
    let body = r"
local hovered, left = false, false
local hover_dir = os.getenv('CK_VULKAN_TEST_MAP_HOVER')
game.on_hover(function(value)
  if value == nil then
    if hovered then left = true; log.info('hover nil') end
  else
    hovered = true
    log.info('hover-name ' .. value.id)
    local marker = io.open(hover_dir .. '/hover-received', 'w')
    if marker then marker:write('x'); marker:close() end
  end
end)
frame.on_update(function()
  if hovered and left then window.close() end
end)
window.on_opened(function() wait_for(HOLD) end)
window.open{title = 'map hover', width = 400, height = 240, clear = {0, 0, 0}}
";
    let config = fixture.windowed(&config_text, body);
    let seen = run_windowed(&fixture, &config, &[]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "hover-name fixture_town",
            "hover nil",
            "window: window closed",
        ],
    );
}

pub(super) fn a_fixture_marker_click_opens_a_place_window() {
    let fixture = Fixture::new();
    let config = map_selection_fixture(&fixture);
    let seen = run_windowed(&fixture, &config, &[]);
    assert_map_selection_output(&seen);
}

pub(super) fn map_selection_fixture(fixture: &Fixture) -> PathBuf {
    time_bar_witness::install_fixture_assets(&fixture.path(""), &fixture.path("assets"));
    let scenario = fixture.location_scenario_fixture();
    let config_text = format!(
        "[window]\nbackend = \"glfw-vulkan\"\n\n[game]\nscenario = '{}'\nsaves = '{}'\n\n[map]\nscroll_points_per_step = 1\n\n[frame]\nupdates_per_second = 60\n",
        scenario.display(),
        fixture.path("saves").display()
    );
    fixture.windowed(&config_text, map_selection_fixture::body())
}

/// The Places window on a real window over the shipped map and places, without the economy: an injected click on `places` opens the
/// list of 125 places, an injected wheel over it scrolls it (the UI logs the scroll) and leaves the map camera alone, and an injected
/// click on a row opens the place window of the place under it.
pub(super) fn a_places_click_opens_the_list_a_wheel_scrolls_it_and_a_row_click_opens_the_place_window()
 {
    let fixture = Fixture::new();
    let config = places_list_fixture(&fixture);
    let seen = run_windowed(&fixture, &config, &[]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    places_list_witness::validate(&seen.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", seen.stdout));
}

pub(super) fn places_list_fixture(fixture: &Fixture) -> PathBuf {
    time_bar_witness::install_fixture_assets(&fixture.path(""), &fixture.path("assets"));
    let scenario = places_list_witness::scenario(&fixture.path("assets"));
    let config_text =
        places_list_witness::config_text("glfw-vulkan", &scenario, &fixture.path("saves"));
    fixture.windowed(&config_text, &places_list_witness::script())
}

/// The judgment accepts the output a good run leaves (what the log and the driver's sidecar print, in that order).
pub(super) fn places_list_output_assertion_accepts_a_captured_run_offline() {
    let output = "INFO  lua.ui: places window opened\nINFO  lua.ui: places list opened 95 items 13 rows\nINFO  lua.ui: places list geometry y=0 row_height=26 click_y=45\nINFO  lua.ui: places list s=16\nINFO  lua.ui: places list click row 3 visible 2\nINFO  lua.ui: place window expected Cluain Mhic Nóis\nINFO  lua.ui: place window opened Cluain Mhic Nóis\nINFO  lua.ui: location tab people: 1280\nINFO  lua.ui: place window closed\nINFO  lua.ui: places title clicked\nINFO  lua.ui: places window closed\nINFO  lua.ui: close requested by key\nINFO  window: window closed\ncamera 0 782598144 782598144\nbefore-list-scroll\nafter-list-scroll\n";
    places_list_witness::validate(output).unwrap_or_else(|error| panic!("{error}"));
    assert!(places_list_witness::validate("").is_err());
}

/// The map modes on a real window over the shipped map and places, without the economy: the shipped UI's two mode buttons' handlers are
/// pressed in turn (stockpile, yield, off, stockpile) a number of frames apart, each one reaching the host and the map lane and drawn
/// by the real presenter over the real map (no place is coloured), and the run closes normally.
pub(super) fn switching_the_map_modes_draws_each_and_the_run_closes_normally() {
    let fixture = Fixture::new();
    let config = map_modes_fixture(&fixture);
    let seen = run_windowed(&fixture, &config, &[]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    map_modes_witness::validate(&seen.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", seen.stdout));
}

pub(super) fn map_modes_fixture(fixture: &Fixture) -> PathBuf {
    time_bar_witness::install_fixture_assets(&fixture.path(""), &fixture.path("assets"));
    let scenario = places_list_witness::scenario(&fixture.path("assets"));
    let config_text =
        places_list_witness::config_text("glfw-vulkan", &scenario, &fixture.path("saves"));
    fixture.windowed(&config_text, &map_modes_witness::script())
}

/// The judgment accepts the output a good run leaves, and refuses a run with a press missing or a refusal in it.
pub(super) fn map_modes_output_assertion_accepts_a_captured_run_offline() {
    map_modes_witness::validate(map_modes_witness::CAPTURED)
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(map_modes_witness::validate("").is_err());
    let refused = map_modes_witness::CAPTURED
        .replace("set_map_mode yield ok", "set_map_mode yield refused boom");
    assert!(map_modes_witness::validate(&refused).is_err());
    let unfinished = map_modes_witness::CAPTURED.replace("map modes done\n", "");
    assert!(map_modes_witness::validate(&unfinished).is_err());
}

/// The two witnesses' scenario has no economy: working out its opening takes most of the window tests' time limit in the test build.
pub(super) fn assert_no_economy_opening(output: &str) {
    for line in ["economy start:", "opening readiness"] {
        assert!(
            !output.contains(line),
            "the start worked out an economy opening ({line:?})"
        );
    }
}

pub(super) fn map_modes_fixture_starts_windowlessly_with_its_rooted_ui_library() {
    let fixture = Fixture::new();
    let config = map_modes_fixture(&fixture);
    let seen = run(&config, &["--headless"]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_no_economy_opening(&seen.stdout);
}

pub(super) fn places_list_fixture_starts_windowlessly_with_its_rooted_ui_library() {
    let fixture = Fixture::new();
    let config = places_list_fixture(&fixture);
    let seen = run(&config, &["--headless"]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_no_economy_opening(&seen.stdout);
}

pub(super) fn map_selection_fixture_starts_windowlessly_with_its_rooted_ui_library() {
    let fixture = Fixture::new();
    let config = map_selection_fixture(&fixture);
    let seen = run(&config, &["--headless"]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
}

pub(super) fn assert_map_selection_output(seen: &Seen) {
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "game_select fixture_town",
            // The panel's Location tab was given the clicked place's view: nobody lives in a fixture place.
            "location tab people: 0",
            "place window opened",
            "map marker drag opened nothing",
            "help window opened",
            "place window raised",
            "place window moved",
            "place window closed",
            "help window closed",
            "window: close requested",
            "window: window closed",
        ],
    );
    let observations: Vec<_> = seen.stdout.lines().collect();
    let before = observations
        .iter()
        .position(|line| *line == "before-title-drag")
        .expect("the driver recorded the start of the title drag");
    let after = observations
        .iter()
        .position(|line| *line == "after-title-drag")
        .expect("the driver recorded the end of the title drag");
    assert!(
        before < after,
        "title drag markers bracket the observation: {observations:?}"
    );
    assert!(
        !observations[before + 1..after]
            .iter()
            .any(|line| line.starts_with("camera ")),
        "a UI title drag does not change the map camera: {observations:?}"
    );
}

pub(super) fn map_selection_output_assertion_accepts_the_captured_order_offline() {
    assert_map_selection_output(&Seen {
        code: Some(0),
        stdout: "game_select fixture_town\nlocation tab people: 0\nplace window opened\nmap marker drag opened nothing\nhelp window opened\nplace window raised\nplace window moved\nbefore-title-drag\nafter-title-drag\nplace window closed\nhelp window closed\nwindow: close requested\nwindow: window closed\n".into(),
    });
}

/// The simulation on a real window: the injected keys resume the game, pick speed 5, pan the map and then pause and quicksave
/// it, in that order (each batch is posted when the log shows the game has progressed, not after a delay). The daily records show the game ran, then stopped:
/// none follows the quicksave record, however long the window stays open afterwards.
pub(super) fn a_fixture_scenario_resumes_picks_a_speed_pans_pauses_and_saves_from_marked_keys_and_closes_normally()
 {
    let fixture = Fixture::new();
    let scenario = fixture.scenario_fixture();
    let config_text = format!(
        "[window]\nbackend = \"glfw-vulkan\"\n\n[game]\nscenario = '{}'\nsaves = '{}'\n\n[frame]\nupdates_per_second = 60\n\n[log.categories]\nmetrics = \"debug\"\nsim = \"debug\"\n",
        scenario.display(),
        fixture.path("saves").display()
    );
    // After the test has seen the quicksave it writes `settled`; the window then runs 120 more updates (about two seconds,
    // a day and more at speed 5 each 140 ms) and closes. A game that had not paused would log more days in that time.
    let body = format!(
        r"
local SETTLED = {}
local function exists(path)
  local file = io.open(path, 'r')
  if file then file:close() return true end
  return false
end
function startup()
  local after = 0
  frame.on_update(function()
    if exists(SETTLED) then
      after = after + 1
      if after >= 120 then window.close() end
    end
  end)
  window.on_opened(function() wait_for(HOLD) end)
  window.open{{title = 'time controls', width = 400, height = 240, clear = {{0, 0, 0}}}}
end
",
        lua_path(&fixture.path("settled"))
    );
    let config = fixture.windowed(&config_text, &body);
    let mut args: Vec<&OsStr> = vec![OsStr::new("--config"), config.as_os_str()];
    args.extend(["--seed", "42"].map(OsStr::new));
    let mut worker = start(&args);
    let markers = worker
        .report
        .parent()
        .expect("the report's directory")
        .to_path_buf();
    wait_for(
        &mut worker,
        "window: window opened",
        Duration::from_secs(30),
    );
    wait_for_drops(&worker);
    fixture.release();
    // The keys are posted in batches as the log shows the game progress: Space and Digit5 first, then (after two whole days)
    // a pan, then (after another day) Space and F5.
    wait_for(&mut worker, "sim: 0768-01-03", Duration::from_secs(60));
    fs::write(markers.join("pan"), "x").expect("the pan marker");
    wait_for(&mut worker, "sim: 0768-01-04", Duration::from_secs(60));
    fs::write(markers.join("pause"), "x").expect("the pause marker");
    wait_for(&mut worker, "sim: saved", Duration::from_secs(60));
    fs::write(fixture.path("settled"), "x").expect("the settled marker");
    let seen = finish(worker);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "runtime: window: glfw-vulkan",
            "sim: new game, seed 000000000000002a, start seed 0000000000000300",
            "sim: snapshot 0768-01-01 00:00 speed 1 paused (load)",
            "window: window opened",
            "sim: snapshot 0768-01-01 00:00 speed 1 running",
            "sim: snapshot 0768-01-01 00:00 speed 5 running",
            "sim: 0768-01-01",
            "sim: snapshot 0768-01-04",
            "speed 5 paused (player)",
            "sim: saved",
            "window: window closed",
            "runtime: shutdown complete",
        ],
    );
    // The game ran for at least a day and a half, and no day record follows the quicksave.
    let (before_save, after_save) = seen
        .stdout
        .split_once("sim: saved")
        .expect("the quicksave record");
    assert!(count(before_save, "sim: 0768-01-") >= 2, "{}", seen.stdout);
    assert_eq!(count(after_save, "sim: 0768-01-"), 0, "{}", seen.stdout);
    assert!(fixture.has("saves/quicksave.cksave"), "{}", seen.stdout);
    // The held pan changed the camera, as the map controller observed it.
    assert!(
        seen.stdout.lines().any(|line| line.starts_with("camera ")),
        "{}",
        seen.stdout
    );
    // The run's frame timing, from the existing per-frame records: recorded in the test output, not gated.
    let timing = seen
        .stdout
        .lines()
        .find(|line| line.contains("metrics: run: frames="))
        .unwrap_or_else(|| panic!("no run timing record:\n{}", seen.stdout));
    println!("glfw-vulkan 60 fps record: {timing}");
    assert!(
        !seen.stdout.contains("ERROR") && !seen.stdout.contains("incomplete"),
        "{}",
        seen.stdout
    );
}
