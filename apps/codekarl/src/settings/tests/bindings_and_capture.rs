use super::*;

#[test]
fn binding_change_is_validated_as_a_whole_and_defaults_preserve_other_settings() {
    let dir = crate::testing::Dir::new();
    let config_path = dir.0.join("config.toml");
    fs::write(&config_path, "[game]\nscenario = '.'\n").expect("write config");
    fs::write(
        dir.0.join("settings.toml"),
        "[map]\npan_pixels_per_frame = 9\n",
    )
    .expect("write existing settings");
    let config = crate::config::load(&config_path).expect("load config");
    let requests = ck_window::Requests::new();
    let reader = requests.reader();
    let runtime = Runtime::new_with_requests(
        &config,
        None,
        Some(requests.writer(ck_window::Notifier::new())),
    )
    .expect("runtime settings");
    let rejected = r"
local before = settings.bindings()
assert(#before == 20)
local ok, message = pcall(function()
  settings.set_bindings({time_pause={'Control+KeyQ'}, close={'KeyQ'}})
end)
assert(not ok and string.find(tostring(message), 'close', 1, true))
assert(settings.bindings()[1].name == before[1].name)
";
    let rejected_harness = crate::testing::Harness::new(
        rejected,
        crate::testing::Extras {
            extensions: vec![runtime.extension()],
            ..Default::default()
        },
    );
    let unchanged = fs::read(config.settings_file.as_ref().unwrap())
        .expect("refused binding change leaves the settings file untouched");
    assert_eq!(unchanged, b"[map]\npan_pixels_per_frame = 9\n");
    assert!(
        reader.take().bindings.is_none(),
        "refusal queues no mapper change"
    );
    drop(rejected_harness);
    let script = r"
local before = settings.bindings()
settings.set_bindings({time_pause={'Control+KeyQ'}, map_pan_left={}})
local current = settings.bindings()
local pause, left, close
for _, action in ipairs(current) do
  if action.name == 'time_pause' then pause = action end
  if action.name == 'map_pan_left' then left = action end
  if action.name == 'close' then close = action end
end
assert(pause.bindings[1] == 'Control+KeyQ' and pause.default[1] == 'Space')
assert(#left.bindings == 0 and close.fixed)
settings.reset('defaults')
assert(settings.bindings()[1].name == before[1].name)
";
    let _harness = crate::testing::Harness::new(
        script,
        crate::testing::Extras {
            extensions: vec![runtime.extension()],
            ..Default::default()
        },
    );
    let changed = reader
        .take()
        .bindings
        .expect("binding replacement was queued");
    assert_eq!(
        changed, config.bindings,
        "defaults restored configuration bindings"
    );
    let written =
        fs::read_to_string(config.settings_file.as_ref().unwrap()).expect("settings persist");
    assert!(!written.contains("[input.bindings]"));
    assert!(written.contains("pan_pixels_per_frame = 9"));
}

#[test]
fn every_rebindable_action_the_find_key_included_can_be_rebound_and_cleared() {
    let dir = crate::testing::Dir::new();
    let config_path = dir.0.join("config.toml");
    fs::write(&config_path, "[game]\nscenario = '.'\n").expect("write config");
    let config = crate::config::load(&config_path).expect("load config");
    let requests = ck_window::Requests::new();
    let reader = requests.reader();
    let runtime = Runtime::new_with_requests(
        &config,
        None,
        Some(requests.writer(ck_window::Notifier::new())),
    )
    .expect("runtime settings");
    let run = |script: &str| {
        let _harness = crate::testing::Harness::new(
            &format!(
                r"
local function keys(name)
  for _, action in ipairs(settings.bindings()) do
if action.name == name then return table.concat(action.bindings, ' ') end
  end
  error('the run has no action ' .. name)
end
{script}"
            ),
            crate::testing::Extras {
                extensions: vec![runtime.extension()],
                ..Default::default()
            },
        );
    };
    run(r"
assert(keys('game_find') == 'KeyF')
settings.set_bindings({game_find={'KeyG'}})
assert(keys('game_find') == 'KeyG')
settings.set_bindings({game_find={'Control+KeyG'}, time_pause={'KeyF'}})
assert(keys('game_find') == 'Control+KeyG' and keys('time_pause') == 'KeyF')
");
    let published = reader.take().bindings.expect("binding change was queued");
    let saved = crate::config::load(&config_path).expect("second start reads settings");
    assert!(saved.settings_warnings.is_empty());
    for bindings in [&published, &saved.bindings] {
        let find = bindings.action("game_find").unwrap().bindings();
        assert_eq!(find.len(), 1);
        assert_eq!(find[0].key().name(), "KeyG");
        assert!(find[0].requires_control());
        let pause = bindings.action("time_pause").unwrap().bindings();
        assert_eq!(pause.len(), 1);
        assert_eq!(pause[0].key().name(), "KeyF");
    }
    // The setter once kept its own list, which missed an action the settings window offered.
    for action in crate::config::REBINDABLE_ACTIONS {
        run(&format!(
            r"
settings.set_bindings({{{action}={{'Control+KeyJ'}}}})
assert(keys('{action}') == 'Control+KeyJ')
settings.set_bindings({{{action}={{}}}})
assert(keys('{action}') == '')"
        ));
    }
}

#[test]
fn binding_lists_follow_the_actions_available_in_each_run() {
    let dir = crate::testing::Dir::new();
    for (name, config_text, expected) in [
        ("game", "[game]\nscenario = '.'\n", "game_quicksave"),
        ("map", "[map]\ndirectory = '.'\n", "map_pan_left"),
        ("neither", "", "close"),
    ] {
        let config_path = dir.0.join(format!("{name}.toml"));
        fs::write(&config_path, config_text).expect("write run config");
        let config = crate::config::load(&config_path).expect("load run config");
        let runtime = Runtime::new(&config, None).expect("settings runtime");
        let script = format!(
            r#"
local actions = settings.bindings()
local names = {{}}
for _, item in ipairs(actions) do names[item.name] = true end
assert(names.close and names["{expected}"])
if "{name}" == "game" then assert(names.debug_layer) end
assert(not names.move_left and not names.custom_action)
local ok = pcall(function() settings.set_bindings({{move_left={{"KeyZ"}}}}) end)
assert(not ok)
settings.reset("bindings")
for _, item in ipairs(settings.bindings()) do
  assert(item.name == "close" or item.name:match("^time_") or item.name:match("^game_") or item.name:match("^window_") or item.name:match("^map_") or item.name == "debug_layer")
end
"#
        );
        let _harness = crate::testing::Harness::new(
            &script,
            crate::testing::Extras {
                extensions: vec![runtime.extension()],
                ..Default::default()
            },
        );
    }
}

#[test]
fn configured_close_and_non_player_bindings_survive_player_changes_and_reset() {
    let dir = crate::testing::Dir::new();
    let config_path = dir.0.join("config.toml");
    fs::write(
        &config_path,
        "[game]\nscenario = '.'\n\n[input.bindings]\nclose = ['KeyQ']\nmove_left = ['KeyZ']\n",
    )
    .expect("write config");
    let settings_path = dir.0.join("settings.toml");
    fs::write(
        &settings_path,
        "[input.bindings]\nclose = ['KeyQ']\nmove_left = ['KeyZ']\n",
    )
    .expect("write configured bindings");
    let config = crate::config::load(&config_path).expect("load config and settings");
    let runtime = Runtime::new(&config, None).expect("settings runtime");
    let script = r#"
local actions = settings.bindings()
local close, move_left
for _, item in ipairs(actions) do
  if item.name == "close" then close = item end
  if item.name == "move_left" then move_left = item end
end
assert(close and close.bindings[1] == "KeyQ" and close.fixed)
assert(move_left == nil)
settings.set_bindings({time_pause={"KeyP"}})
settings.reset("bindings")
local after = settings.bindings()
assert(after[1].name == "close" and after[1].bindings[1] == "KeyQ")
local ok = pcall(function() settings.set_bindings({move_left={"KeyX"}}) end)
assert(not ok)
"#;
    let _harness = crate::testing::Harness::new(
        script,
        crate::testing::Extras {
            extensions: vec![runtime.extension()],
            ..Default::default()
        },
    );
    let written = fs::read_to_string(&settings_path).expect("settings persist");
    assert!(!written.contains("[input.bindings]"));
    let current = runtime
        .bindings
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    assert_eq!(
        current.action("close").unwrap().bindings()[0].key().name(),
        "KeyQ"
    );
    assert_eq!(
        current.action("move_left").unwrap().bindings()[0]
            .key()
            .name(),
        "KeyZ",
        "reset restores the non-player config action"
    );
}

#[test]
fn failed_settings_write_does_not_raise_or_roll_back_the_live_mapper_change() {
    let dir = crate::testing::Dir::new();
    let config_path = dir.0.join("config.toml");
    fs::write(&config_path, "[game]\nscenario = '.'\n").expect("write config");
    let config = crate::config::load(&config_path).expect("load config");
    let settings_path = config.settings_file.clone().expect("settings path");
    fs::create_dir(&settings_path).expect("make settings path unwritable as a file");
    let requests = ck_window::Requests::new();
    let reader = requests.reader();
    let runtime = Runtime::new_with_requests(
        &config,
        None,
        Some(requests.writer(ck_window::Notifier::new())),
    )
    .expect("settings runtime");
    let _harness = crate::testing::Harness::new(
        "settings.set_bindings({time_pause={'KeyP'}})",
        crate::testing::Extras {
            extensions: vec![runtime.extension()],
            ..Default::default()
        },
    );
    assert_eq!(
        runtime
            .bindings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .action("time_pause")
            .unwrap()
            .bindings()[0]
            .key()
            .name(),
        "KeyP"
    );
    let queued = reader.take().bindings.expect("live mapper change queued");
    assert_eq!(
        queued.action("time_pause").unwrap().bindings()[0]
            .key()
            .name(),
        "KeyP"
    );
    assert!(
        settings_path.is_dir(),
        "the failed write leaves the blocking path alone"
    );
}

#[test]
fn capture_call_disables_typed_input_and_writes_a_request_id() {
    let dir = crate::testing::Dir::new();
    let config_path = dir.0.join("config.toml");
    fs::write(&config_path, "[map]\ndirectory = '.'\n").expect("write config");
    let config = crate::config::load(&config_path).expect("load config");
    let requests = ck_window::Requests::new();
    let reader = requests.reader();
    let runtime = Runtime::new_with_requests(
        &config,
        None,
        Some(requests.writer(ck_window::Notifier::new())),
    )
    .expect("runtime settings");
    let harness = crate::testing::Harness::new(
        "settings.capture_key('map-left')",
        crate::testing::Extras {
            extensions: vec![runtime.extension()],
            ..Default::default()
        },
    );
    let change = reader.take();
    assert!(
        change.text_input.is_none(),
        "the loop, not the settings extension, disables native text input when it arms capture"
    );
    assert_eq!(
        change.capture,
        Some(ck_window::CaptureRequest::Arm("map-left".to_owned()))
    );
    drop(harness);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one integration case covers settings resize persistence, reload, reset and reopen"
)]
fn graphics_resize_persists_the_kept_pair_and_reset_removes_only_graphics_keys() {
    let rig = LiveRig::new(
        "[window]\nwidth = 1600\nheight = 900\n",
        Some(ck_window::ScreenSnapshot {
            backing: 1.0,
            screen_points: (1024, 768),
            visible_points: (1024, 768),
        }),
        false,
    );
    {
        let _first = rig.run(
            "window.open{title='settings test', width=1280, height=800, clear={0,0,0}, resizable=true}\nlocal width, height = settings.resize(1920, 1200)\nassert(width == 1024 and height == 768)\nlocal g = settings.graphics()\nassert(g.width == 1280 and g.height == 800 and g.list_look == 'cards')",
        );
    }
    let first = rig.requests.reader().take();
    let opened = first
        .open
        .expect("first start opens at the small screen size");
    assert_eq!(
        (opened.width, opened.height),
        (1280, 800),
        "window.open keeps its requested point size; settings.resize then asks for the screen-limited pair"
    );
    assert_eq!(first.resize, Some((1024, 768)));
    let written: toml::Value =
        toml::from_str(&fs::read_to_string(&rig.settings_path).expect("resize writes settings"))
            .expect("settings TOML parses");
    assert_eq!(written["window"]["width"].as_integer(), Some(1280));
    assert_eq!(written["window"]["height"].as_integer(), Some(800));

    let before_bad_call = fs::read_to_string(&rig.settings_path).expect("settings file exists");
    {
        let _bad = rig.run(
            "local ok, message = pcall(function() settings.resize(1280.5, 800) end)\nassert(not ok and string.find(tostring(message), 'width', 1, true))",
        );
    }
    assert_eq!(
        fs::read_to_string(&rig.settings_path).unwrap(),
        before_bad_call
    );
    assert_eq!(rig.requests.reader().take().resize, None);

    let second = crate::config::load(&rig.config_path).expect("second start reads settings");
    assert!(second.settings_warnings.is_empty());
    assert_eq!((second.graphics.width, second.graphics.height), (1280, 800));
    let second_requests = ck_window::Requests::new();
    let second_notifier = ck_window::Notifier::new();
    let second_script = format!(
        "local width, height = window.open{{title='second start', unit='pixels', width={}, height={}, clear={{0,0,0}}, resizable=true}}\nassert(width == 1024 and height == 768)",
        second.graphics.width, second.graphics.height
    );
    {
        let _second_start = crate::testing::Harness::new(
            &second_script,
            crate::testing::Extras {
                requests: Some(second_requests.clone()),
                notifier: Some(Arc::clone(&second_notifier)),
                screen: Some(Arc::clone(&rig.screen)),
                ui_scale_limit_k: second.ui_scale_limit_k,
                ..Default::default()
            },
        );
    }
    let second_open = second_requests
        .reader()
        .take()
        .open
        .expect("second start opens");
    assert_eq!((second_open.width, second_open.height), (1024, 768));

    {
        let _below_minimum = rig.run(
            "local width, height = settings.resize(900, 600)\nassert(width == 1024 and height == 768)",
        );
    }
    assert_eq!(rig.requests.reader().take().resize, Some((1024, 768)));
    let written: toml::Value = toml::from_str(
        &fs::read_to_string(&rig.settings_path).expect("low resize writes settings"),
    )
    .expect("settings TOML parses");
    assert_eq!(written["window"]["width"].as_integer(), Some(1280));
    assert_eq!(written["window"]["height"].as_integer(), Some(800));

    {
        let _reset = rig.run(
            "settings.reset('graphics')\nlocal g = settings.graphics()\nassert(g.width == 1600 and g.height == 900)",
        );
    }
    assert_eq!(rig.requests.reader().take().resize, Some((1024, 768)));
    let text = fs::read_to_string(&rig.settings_path).expect("reset writes preserved overrides");
    let written: toml::Value = toml::from_str(&text).expect("reset TOML parses");
    assert!(
        written.get("window").is_none(),
        "graphics reset removes resolution keys: {text}"
    );
    let third = crate::config::load(&rig.config_path).expect("third start reads reset file");
    assert!(third.settings_warnings.is_empty());
    assert_eq!((third.graphics.width, third.graphics.height), (1600, 900));
    let third_requests = ck_window::Requests::new();
    let third_notifier = ck_window::Notifier::new();
    let third_script = format!(
        "local width, height = window.open{{title='third start', unit='pixels', width={}, height={}, clear={{0,0,0}}, resizable=true}}\nassert(width == 1024 and height == 768)",
        third.graphics.width, third.graphics.height
    );
    {
        let _third_start = crate::testing::Harness::new(
            &third_script,
            crate::testing::Extras {
                requests: Some(third_requests.clone()),
                notifier: Some(Arc::clone(&third_notifier)),
                screen: Some(Arc::clone(&rig.screen)),
                ui_scale_limit_k: third.ui_scale_limit_k,
                ..Default::default()
            },
        );
    }
    let third_open = third_requests
        .reader()
        .take()
        .open
        .expect("third start opens");
    assert_eq!((third_open.width, third_open.height), (1024, 768));
}
