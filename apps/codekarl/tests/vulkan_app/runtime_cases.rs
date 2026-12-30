//! Held UI, time callbacks, demo placeholder, SIGTERM, backend override, and demo scene cases.

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use super::harness::{
    Fixture, Worker, assert_in_order, count, finish, finish_allowing_keys, lua_path, run,
    run_windowed, signal, start, start_with, wait_for, wait_for_drops,
};
use super::lifecycle_cases::{assert_reconciled, final_record, number_after};
use super::map_cases::shipped_assets;
use super::{DEADLINE, held_pipe};

/// Writes the next key file (`<order>.key`, `<hex code>:<characters>`) the worker's key poll taps.
pub(super) fn press(markers: &Path, order: u32, code: u16, characters: &str) {
    fs::write(
        markers.join(format!("{order:03}.key")),
        format!("{code:x}:{characters}"),
    )
    .expect("a key file");
}

/// Presses a key and leaves it down (`D<hex>:<characters>`), as the worker's key poll reads it.
pub(super) fn hold(markers: &Path, order: u32, code: u16, characters: &str) {
    fs::write(
        markers.join(format!("{order:03}.key")),
        format!("D{code:x}:{characters}"),
    )
    .expect("a key file");
}

/// Lets a held key up (`U<hex>:`).
pub(super) fn release_key(markers: &Path, order: u32, code: u16) {
    fs::write(
        markers.join(format!("{order:03}.key")),
        format!("U{code:x}:"),
    )
    .expect("a key file");
}

/// The camera records the worker's observation file holds now.
pub(super) fn camera_records(worker: &Worker) -> usize {
    let path = worker
        .map_camera_observation
        .clone()
        .expect("the case observes the map camera");
    held_pipe::cameras(&fs::read_to_string(path).unwrap_or_default()).len()
}

/// Waits until the camera records written **after** the first `baseline` ones satisfy `ready`. The observation file is the worker's
/// own and starts empty; a camera record is appended only when a tick's input changed the camera. The baseline is taken once the log
/// shows the UI is held (a delivery has happened, and the tick that precedes every update in a pass has already run), so only the
/// keys this case injects can add records after it.
pub(super) fn wait_for_camera(
    worker: &Worker,
    within: Duration,
    baseline: usize,
    what: &str,
    ready: impl Fn(&[(i64, i64, i64)]) -> bool,
) {
    let path = worker
        .map_camera_observation
        .clone()
        .expect("the case observes the map camera");
    let give_up = Instant::now() + within;
    loop {
        let text = fs::read_to_string(&path).unwrap_or_default();
        let cameras = held_pipe::cameras(&text);
        if ready(&cameras[baseline.min(cameras.len())..]) {
            return;
        }
        assert!(Instant::now() < give_up, "{what}; observed:\n{text}");
        thread::sleep(Duration::from_millis(5));
    }
}

/// A UI VM held in its `frame_update` callback does not stop the map: the camera moves under held pan keys while the callback is
/// blocked reading a named pipe, a further key with a known transition is injected, and after the supervisor's release the UI logs
/// every transition injected during the hold, exactly once and in order. The pipe never blocks the supervisor (`tests/held_pipe`).
#[expect(
    clippy::too_many_lines,
    reason = "the script, the keys in the order the camera releases them and the checks read best in one run"
)]
pub(super) fn a_held_ui_does_not_stop_the_map_and_gets_every_transition_after_the_release() {
    let fixture = Fixture::new();
    let map = fixture.map_fixture();
    let pipe = held_pipe::HeldPipe::create(fixture.path("held.fifo")).expect("the held pipe");
    let config_text = format!(
        "[window]\nbackend = \"glfw-vulkan\"\n\n[map]\ndirectory = '{}'\n\n[frame]\nupdates_per_second = 60\n\n[input.bindings]\nui_marker = [\"KeyM\"]\n",
        map.display()
    );
    let body = format!(
        r"
local START = {}
local SETTLED = {}
local FIFO = {}
local function exists(path)
  local file = io.open(path, 'r')
  if file then file:close() return true end
  return false
end
function startup()
  local holding = false
  local after = 0
  frame.on_update(function(f)
    for _, t in ipairs(f.transitions) do log.info('transition ' .. t.action .. ' ' .. t.kind) end
    if not holding and exists(START) then
      holding = true
      log.info('holding')
      local pipe = io.open(FIFO, 'r')
      local line = pipe:read('l')
      pipe:close()
      log.info('released ' .. tostring(line))
    end
    if exists(SETTLED) then
      after = after + 1
      if after >= 30 then window.close() end
    end
  end)
  window.on_opened(function() wait_for(HOLD) end)
  window.open{{title = 'held ui', width = 400, height = 240, clear = {{0, 0, 0}}}}
end
",
        lua_path(&fixture.path("start")),
        lua_path(&fixture.path("settled")),
        lua_path(pipe.path())
    );
    let config = fixture.windowed(&config_text, &body);
    let args: Vec<&OsStr> = vec![OsStr::new("--config"), config.as_os_str()];
    let worker = start(&args);
    let markers = worker
        .report
        .parent()
        .expect("the report's directory")
        .to_path_buf();
    let mut case = held_pipe::HeldCase::new(pipe, worker);
    let within = Duration::from_secs(60);
    wait_for(
        case.worker(),
        "window: window opened",
        Duration::from_secs(30),
    );
    wait_for_drops(case.worker());
    fixture.release();
    // The start marker: the next delivery holds the UI VM on the pipe.
    fs::write(fixture.path("start"), "x").expect("the start marker");
    wait_for(case.worker(), "lua.ui: holding", within);
    // Only camera records written from here on count: the baseline is the records already in the file.
    let baseline = camera_records(case.worker());
    // While the UI is held: a pan key goes down, and the camera must move.
    hold(&markers, 1, 0x7B, ""); // ArrowLeft down
    wait_for_camera(
        case.worker(),
        within,
        baseline,
        "the camera did not move under the held pan while the UI was held",
        |cameras| !cameras.is_empty(),
    );
    release_key(&markers, 2, 0x7B);
    // A further key with a known transition, then a pan the other way: the camera moving back proves that the tick took the earlier
    // keys of the same ordered stream, with the UI still held.
    press(&markers, 3, 0x2e, "m"); // KeyM: the bound `ui_marker` press and release
    hold(&markers, 4, 0x7C, ""); // ArrowRight down
    wait_for_camera(
        case.worker(),
        within,
        baseline,
        "the camera did not move back under the second pan while the UI was held",
        |cameras| cameras.windows(2).any(|pair| pair[1].1 > pair[0].1),
    );
    release_key(&markers, 5, 0x7C);
    // The release: one line into the pipe. The callback returns, and the later deliveries log what the hold stashed.
    assert!(case.pipe().release(), "the release line was written");
    wait_for(case.worker(), "lua.ui: released go", within);
    wait_for(
        case.worker(),
        "lua.ui: transition move_right release",
        within,
    );
    fs::write(fixture.path("settled"), "x").expect("the settled marker");
    let seen = finish(case.take_worker());
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    let held_at = seen.stdout.find("lua.ui: holding").expect("holding");
    let released_at = seen.stdout.find("lua.ui: released go").expect("released");
    assert!(held_at < released_at, "{}", seen.stdout);
    let transitions: Vec<(usize, &str)> = seen
        .stdout
        .match_indices("lua.ui: transition ")
        .map(|(at, found)| {
            let rest = &seen.stdout[at + found.len()..];
            (at, rest.lines().next().unwrap_or(""))
        })
        .collect();
    assert_eq!(
        transitions
            .iter()
            .map(|(_, text)| *text)
            .collect::<Vec<_>>(),
        [
            "map_pan_left press",
            "move_left press",
            "map_pan_left release",
            "move_left release",
            "ui_marker press",
            "ui_marker release",
            "map_pan_right press",
            "move_right press",
            "map_pan_right release",
            "move_right release",
        ],
        "every transition injected during the hold, once and in order: {}",
        seen.stdout
    );
    assert!(
        transitions.iter().all(|(at, _)| *at > released_at),
        "none was delivered before the release: {}",
        seen.stdout
    );
    assert!(
        !seen.stdout.contains("ERROR") && !seen.stdout.contains("incomplete"),
        "{}",
        seen.stdout
    );
}

/// The early-failure witness (supervisor side only): a worker whose UI script fails at load exits before it ever opens the pipe.
/// The supervisor's release returns at once, the worker is reaped with its failure reported, both descriptors close, the FIFO is
/// removed, and the case ends well within its deadline.
pub(super) fn a_worker_that_fails_before_opening_the_pipe_is_released_reaped_and_removed_at_once() {
    let started = Instant::now();
    let fixture = Fixture::new();
    let pipe = held_pipe::HeldPipe::create(fixture.path("held.fifo")).expect("the held pipe");
    let path = pipe.path().to_path_buf();
    let config = fixture.windowed(
        "[window]\nbackend = \"glfw-vulkan\"\n",
        "error('the held-ui fixture fails at load')\n",
    );
    let args: Vec<&OsStr> = vec![OsStr::new("--config"), config.as_os_str()];
    let mut case = held_pipe::HeldCase::new(pipe, start(&args));
    let asked = Instant::now();
    assert!(case.pipe().release(), "the first release writes the line");
    assert!(
        asked.elapsed() < Duration::from_secs(1),
        "the release returned at once, though the worker never opened the pipe"
    );
    assert!(
        !case.pipe().release(),
        "the release is written at most once"
    );
    assert!(case.pipe().was_released());
    let seen = case
        .take_worker()
        .live
        .finish()
        .unwrap_or_else(|error| panic!("{error}"));
    assert_ne!(seen.code, Some(0), "{}", seen.stdout);
    assert!(
        seen.stdout.contains("the held-ui fixture fails at load"),
        "the failure is reported: {}",
        seen.stdout
    );
    assert!(path.exists(), "the FIFO is still there until the case ends");
    drop(case);
    assert!(!path.exists(), "the FIFO was removed");
    assert!(
        started.elapsed() < DEADLINE / 2,
        "the case ended well within its deadline: {:?}",
        started.elapsed()
    );
}

/// The time the UI VM hears of on a real window, with each key posted once the log shows the one before took effect: the first
/// `game_time` is the start state, Digit3 while paused delivers the new speed with no tick advanced, Space runs and delivers each
/// hour, Space again pauses, a quicksave delivers the cleared unsaved flag, and a quickload at the same hour delivers one more
/// time (the reason `load`). The script logs every `game_time`; after the load, once paused or idle nothing more arrives.
#[expect(
    clippy::too_many_lines,
    reason = "the script, the keys in the order the log releases them and the checks read best in one run"
)]
pub(super) fn a_fixture_scenarios_time_callback_follows_speed_pause_and_load_one_delivery_each() {
    let fixture = Fixture::new();
    let scenario = fixture.scenario_fixture();
    let config_text = format!(
        "[window]\nbackend = \"glfw-vulkan\"\n\n[game]\nscenario = '{}'\nsaves = '{}'\n\n[frame]\nupdates_per_second = 60\n",
        scenario.display(),
        fixture.path("saves").display()
    );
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
      if after >= 60 then window.close() end
    end
  end)
  local past_three = false
  game.on_time(function(t)
    log.info(string.format('time %d %02d speed %d paused %s unsaved %s', t.day, t.hour, t.speed, tostring(t.paused), tostring(t.unsaved)))
    -- Latest wins, so a slow pass may skip an hour: the test waits for this, not for one exact hour.
    if not t.paused and (t.day > 1 or t.hour >= 3) and not past_three then
      past_three = true
      log.info('running past hour three')
    end
  end)
  window.on_opened(function() wait_for(HOLD) end)
  window.open{{title = 'time', width = 400, height = 240, clear = {{0, 0, 0}}}}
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
    let within = Duration::from_secs(60);
    // The start state, paused with the reason `load`.
    wait_for(
        &mut worker,
        "lua.ui: time 1 00 speed 1 paused load unsaved false",
        within,
    );
    // Digit3 while paused: a new delivery, the same hour.
    press(&markers, 1, 0x14, "3");
    wait_for(
        &mut worker,
        "lua.ui: time 1 00 speed 3 paused load unsaved false",
        within,
    );
    // Space runs the game. Latest wins, so no particular running hour is waited for: the script says when the game has run past
    // hour three.
    press(&markers, 2, 0x31, " ");
    wait_for(&mut worker, "lua.ui: running past hour three", within);
    // Space pauses and marks the game unsaved. The paused callback is observed before the quicksave.
    press(&markers, 3, 0x31, " ");
    wait_for(&mut worker, "speed 3 paused player unsaved true", within);
    press(&markers, 4, 0x60, "");
    wait_for(&mut worker, "sim: saved", within);
    // Wait for the actual saved-state callback before quickload; the save log precedes its publication.
    wait_for(&mut worker, "speed 3 paused player unsaved false", within);
    press(&markers, 5, 0x65, "");
    wait_for(&mut worker, "sim: loaded", within);
    wait_for(&mut worker, "speed 1 paused load unsaved false\n", within);
    fs::write(fixture.path("settled"), "x").expect("the settled marker");
    let seen = finish(worker);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    let times: Vec<&str> = seen
        .stdout
        .lines()
        .filter_map(|line| line.split_once("lua.ui: time ").map(|(_, rest)| rest))
        .collect();
    assert!(times.len() >= 6, "{times:?}");
    assert_eq!(
        times[..2],
        [
            "1 00 speed 1 paused load unsaved false",
            "1 00 speed 3 paused load unsaved false"
        ]
    );
    // Latest wins: a slow pass may skip hours, and at speed 3 a game day is one real second, so a delayed pass may even cross
    // midnight. The running lines are checked to be running at speed 3 and to go forward by the whole date, `day * 24 + hour`.
    let running = &times[2..times.len() - 3];
    assert!(!running.is_empty(), "{times:?}");
    let stamp = |line: &str| -> u32 {
        let mut fields = line.split(' ');
        let mut number = || -> u32 { fields.next().expect("a field").parse().expect("a number") };
        let day = number();
        let hour = number();
        day * 24 + hour
    };
    let stamps: Vec<u32> = running
        .iter()
        .map(|line| {
            assert!(
                line.ends_with("speed 3 paused false unsaved true")
                    || line.ends_with("speed 3 paused false unsaved false"),
                "{line}"
            );
            stamp(line)
        })
        .collect();
    assert!(
        stamps.windows(2).all(|pair| pair[0] < pair[1]),
        "{stamps:?}"
    );
    assert!(
        stamps.last().is_some_and(|last| *last >= 24 + 3),
        "{stamps:?}"
    );
    // Then exactly three deliveries more and no continuous delivery after them: pause, save and load. They share the actual
    // paused timestamp, not a day or hour fixed in advance; only the save clears unsaved, and load resets speed and reason.
    let load = times[times.len() - 1];
    let saved = times[times.len() - 2];
    let paused = times[times.len() - 3];
    let (date, _) = paused.split_once(" speed ").expect("a speed");
    assert_eq!(paused, format!("{date} speed 3 paused player unsaved true"));
    assert_eq!(saved, format!("{date} speed 3 paused player unsaved false"));
    assert_eq!(load, format!("{date} speed 1 paused load unsaved false"));
    assert!(
        stamps.last().is_some_and(|last| *last <= stamp(paused)),
        "{stamps:?} then {paused}"
    );
    assert!(
        !seen.stdout.contains("ERROR") && !seen.stdout.contains("incomplete"),
        "{}",
        seen.stdout
    );
}

/// Milestone 4.5 on a real window, now through the compatibility lane: the quad set before `window.open` is drawn by the
/// Vulkan scene presenter once its image is adopted (CK-119's gate), and the first-frame record names the generation. The
/// fixture registers the declining close callback and closes the window itself once the test has seen the record and says go.
pub(super) fn the_demo_placeholder_is_drawn_with_the_quads_generation_in_the_first_frame_and_the_run_closes_cleanly()
 {
    let fixture = Fixture::new();
    let go = fixture.path("go");
    // The quad is placed before the window opens, then the window stays open until the test has seen the first frame's
    // record and says go.
    let ui = format!(
        "render.quad{{image='demo-quad.png', x=10, y=10, width=128, height=128}}\n\
         window.open{{title='quad', width=200, height=150, clear={{0.1, 0.2, 0.3}}}}\n\
         window.on_opened(function()\n  wait_for({})\n  window.close()\nend)",
        lua_path(&go)
    );
    let config = fixture.windowed(
        &format!(
            "[window]\nbackend = \"glfw-vulkan\"\n\n[render]\nfilter = \"nearest\"\nassets = '{}'\n\n\
             [log.categories]\nrender = \"debug\"\n",
            shipped_assets().display()
        ),
        &ui,
    );
    let mut worker = start(&[OsStr::new("--config"), config.as_os_str()]);
    wait_for(
        &mut worker,
        "render: first frame drawn, generation 2",
        Duration::from_secs(30),
    );
    wait_for_drops(&worker);
    fs::write(&go, "x").expect("the go file");
    let seen = finish(worker);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "runtime: start-up complete",
            "render: first frame drawn, generation 2",
            "window: window closed",
            "runtime: shutdown complete",
            "render: 1 scene write(s) accepted, 0 discarded after the run ended",
        ],
    );
    assert_eq!(
        count(&seen.stdout, "window: window opened"),
        1,
        "{}",
        seen.stdout
    );
    assert_eq!(
        count(&seen.stdout, "render: first frame drawn"),
        1,
        "{}",
        seen.stdout
    );
    assert_eq!(
        count(&seen.stdout, "arrive in milestone 4.5"),
        0,
        "the Vulkan path draws the quad now: {}",
        seen.stdout
    );
    assert!(!seen.stdout.contains("ERROR"), "{}", seen.stdout);
}

pub(super) fn sigterm_after_window_opened_shuts_down_cleanly_and_exits_143() {
    let fixture = Fixture::new();
    let config =
        fixture.vulkan("window.open{title='wait', width=200, height=150, clear={0, 0, 0}}");
    let mut worker = start(&[OsStr::new("--config"), config.as_os_str()]);
    wait_for(
        &mut worker,
        "window: window opened",
        Duration::from_secs(30),
    );
    wait_for_drops(&worker);
    signal(&mut worker, libc::SIGTERM);
    let seen = finish(worker);
    assert_eq!(seen.code, Some(143), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "window: window opened",
            "received SIGTERM, quitting",
            "window: window closed",
            "runtime: shutdown complete",
        ],
    );
    assert!(fixture.has("ui_shutdown") && fixture.has("gameplay_shutdown"));
}

pub(super) fn backend_glfw_vulkan_over_a_configuration_naming_native_metal_opens_the_glfw_window() {
    let fixture = Fixture::new();
    // The configured backend is not the one used, so it need not be available in this build.
    let config = fixture.windowed(
        "[window]\nbackend = \"native-metal\"\n",
        "window.open{title='override', width=200, height=150, clear={0.3, 0.2, 0.1}}\nwindow.on_opened(function() wait_for(HOLD) window.close() end)",
    );
    let seen = run_windowed(&fixture, &config, &["--backend", "glfw-vulkan"]);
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
    assert!(!seen.stdout.contains("native-metal"), "{}", seen.stdout);
    assert!(!seen.stdout.contains("ERROR"), "{}", seen.stdout);
}

pub(super) fn the_shipped_demonstration_configurations_run_headless() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
    for name in [
        "demo-glfw-vulkan.toml",
        "demo-glfw-vulkan-decline.toml",
        "demo-glfw-vulkan-callback-error.toml",
        "demo-quad-vulkan.toml",
    ] {
        let config = root.join(name);
        let text = fs::read_to_string(&config).expect("a shipped configuration");
        assert!(text.contains("backend = \"glfw-vulkan\""), "{name}");
        // `--headless` loads the configuration, runs the scripts without a window and ends (the callback-error
        // demonstration fails only when its window opens).
        let seen = run(&config, &["--headless"]);
        assert_eq!(seen.code, Some(0), "{name}: {}", seen.stdout);
        assert!(
            seen.stdout.contains("runtime: window: none (headless)")
                && seen.stdout.contains("window.open ignored: headless run"),
            "{name}: {}",
            seen.stdout
        );
    }
}

// ---------------------------------------------------------------------------------------------
// The common demonstration, unchanged, on glfw-vulkan (CK-159 test 4)
// ---------------------------------------------------------------------------------------------

/// The shipped `config/demo-scene.toml` with its paths made absolute (it is read from the scratch directory) and the
/// `render` and `resources` records shown at `debug`: nothing else differs, and each replacement is asserted to have
/// happened. The script and the assets are the shipped ones.
pub(super) fn demo_config(fixture: &Fixture) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut text =
        fs::read_to_string(root.join("config/demo-scene.toml")).expect("the demo configuration");
    for (relative, name) in [
        ("../assets", "assets"),
        ("../scripts/ui/demo_scene.lua", "scripts/ui/demo_scene.lua"),
        ("../scripts/gameplay/main.lua", "scripts/gameplay/main.lua"),
    ] {
        let from = format!("\"{relative}\"");
        assert!(
            text.contains(&from),
            "{relative} is in the demo configuration"
        );
        let absolute = root.join(name).canonicalize().expect("a shipped path");
        text = text.replace(&from, &format!("'{}'", absolute.display()));
    }
    text.push_str("\n[log.categories]\nrender = \"debug\"\nresources = \"debug\"\n");
    fixture.scratch.file("demo-scene.toml", &text)
}

/// The demo runs on `glfw-vulkan`: the player and eleven tiles become `ready`, the missing tile `failed`; the supervisor then
/// says go, the worker's driver posts a **marked** Escape (the typist's unmarked ones are dropped), the close is accepted,
/// and the run ends `Closed` with exit 0, a proven presenter end, the first-frame record and a complete final resource
/// record with nothing live, retiring or referenced. Negative control: without the go file, the run keeps its window until
/// the case's own SIGTERM (exit 143), so the close comes from the marked key, not the typist.
#[expect(
    clippy::too_many_lines,
    reason = "the run, its notice, its final record and the negative control read best as one case"
)]
pub(super) fn the_demo_scene_runs_unchanged_on_glfw_vulkan_and_closes_by_a_marked_escape() {
    let fixture = Fixture::new();
    let config = demo_config(&fixture);
    let mut worker = start_with(
        &[
            OsStr::new("--config"),
            config.as_os_str(),
            OsStr::new("--backend"),
            OsStr::new("glfw-vulkan"),
        ],
        Some(("go", &fixture.scratch.0)),
    );
    wait_for(
        &mut worker,
        "window: window opened",
        Duration::from_secs(30),
    );
    for tile in [
        "demo-quad.png",
        "demo-scene/tile-01-stripes-h.png",
        "demo-scene/tile-02-stripes-v.png",
        "demo-scene/tile-03-diagonal.png",
        "demo-scene/tile-04-checker.png",
        "demo-scene/tile-05-dots.png",
        "demo-scene/tile-06-cross.png",
        "demo-scene/tile-07-ring.png",
        "demo-scene/tile-08-frame.png",
        "demo-scene/tile-09-diamond.png",
        "demo-scene/tile-10-quarters.png",
        "demo-scene/tile-11-bars.png",
    ] {
        wait_for(
            &mut worker,
            &format!("texture ready: {tile}"),
            Duration::from_secs(30),
        );
    }
    wait_for(
        &mut worker,
        "texture failed: demo-scene/missing-tile.png",
        Duration::from_secs(30),
    );
    wait_for_drops(&worker);
    // The go file: the worker's driver sees it and posts the marked Escape.
    fs::write(fixture.path("go"), "x").expect("the go file");
    let seen = finish_allowing_keys(worker);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "runtime: window: glfw-vulkan",
            "render: first frame drawn, generation ",
            "close requested by key",
            "window: window closed",
            "runtime: shutdown complete",
        ],
    );
    assert_eq!(
        count(&seen.stdout, "texture ready: "),
        12,
        "{}",
        seen.stdout
    );
    assert_eq!(
        count(&seen.stdout, "texture failed: "),
        1,
        "{}",
        seen.stdout
    );
    assert!(!seen.stdout.contains("ERROR"), "{}", seen.stdout);
    assert!(!seen.stdout.contains("incomplete"), "{}", seen.stdout);
    let record = final_record(&seen.stdout);
    assert_reconciled(&record);
    // The binding notice, once, through the table at the application's default 4,096 slots (the support query's answer is the
    // device's: the text says which), and the final record counts the same tables.
    assert_eq!(
        count(
            &seen.stdout,
            "render: bindless table of 4096 slots (vkGetDescriptorSetLayoutSupport: "
        ),
        1,
        "{}",
        seen.stdout
    );
    assert_eq!(number_after(&record, "bindless_slots="), 4_096, "{record}");
    assert!(
        !seen.stdout.contains("bindless unavailable"),
        "this device passes the gate:\n{}",
        seen.stdout
    );

    // The negative control.
    let fixture = Fixture::new();
    let config = demo_config(&fixture);
    let mut worker = start_with(
        &[
            OsStr::new("--config"),
            config.as_os_str(),
            OsStr::new("--backend"),
            OsStr::new("glfw-vulkan"),
        ],
        Some(("go", &fixture.scratch.0)),
    );
    wait_for(
        &mut worker,
        "texture failed: demo-scene/missing-tile.png",
        Duration::from_secs(30),
    );
    wait_for_drops(&worker);
    // Long enough for a close that came from the typist to have happened.
    thread::sleep(Duration::from_secs(1));
    signal(&mut worker, libc::SIGTERM);
    let seen = finish(worker);
    assert_eq!(seen.code, Some(143), "{}", seen.stdout);
    assert!(
        !seen.stdout.contains("close requested by key"),
        "{}",
        seen.stdout
    );
}
