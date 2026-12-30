use super::super::codec::settings_text;
use super::*;

#[test]
fn colour_overrides_are_validated_persisted_and_reset_independently() {
    let rig = LiveRig::with_saved_settings(
        "",
        Some("[ui]\nplace_names = 'local'\n[ui.colours]\ngeneral = '#AbCdEf'\nlocation = 'bad'\n"),
        None,
        false,
    );
    assert_eq!(
        rig.config
            .settings_overrides
            .ui_colours
            .get("general")
            .map(String::as_str),
        Some("#abcdef")
    );
    assert!(
        !rig.config
            .settings_overrides
            .ui_colours
            .contains_key("location")
    );
    assert!(
        rig.config
            .settings_warnings
            .iter()
            .any(|w| w.contains("location"))
    );
    let call = |name: &str, value: &str| {
        rig.runtime.set(&[
            Some(ConfigValue::String(name.into())),
            Some(ConfigValue::String(value.into())),
        ])
    };
    assert!(
        call("ui.colours.social", "invalid")
            .unwrap_err()
            .contains("ui.colours.social")
    );
    call("ui.colours.social", "#123ABC").unwrap();
    let saved: toml::Value =
        toml::from_str(&fs::read_to_string(&rig.settings_path).unwrap()).unwrap();
    assert_eq!(saved["ui"]["colours"]["social"].as_str(), Some("#123abc"));
    rig.runtime
        .reset(&[Some(ConfigValue::String("colours".into()))])
        .unwrap();
    let saved: toml::Value =
        toml::from_str(&fs::read_to_string(&rig.settings_path).unwrap()).unwrap();
    assert!(saved["ui"].get("colours").is_none());
    assert_eq!(saved["ui"]["place_names"].as_str(), Some("local"));
    let restarted = crate::config::load(&rig.config_path).expect("reload settings");
    assert!(restarted.settings_overrides.ui_colours.is_empty());
    assert_eq!(restarted.graphics.place_names, "local");
}

#[test]
fn restart_combines_theme_defaults_with_independent_saved_overrides() {
    let rig = LiveRig::with_saved_settings(
        "",
        Some(
            "[ui]\nplace_names = 'local'\n[ui.colours]\ngeneral = '#123456'\nlocation = 'invalid'\n",
        ),
        None,
        false,
    );
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let source = fs::read_to_string(root.join("assets/ui/theme.toml"))
        .unwrap()
        .replace("location = \"#4fb3c8\"", "location = \"#2468ac\"");
    let theme = Arc::new(crate::theme::parse(&source).unwrap());
    let script = "local c = require('lib.theme').bases(); assert(c.general == '#123456' and c.location == '#2468ac' and c.social == '#6e130f'); settings.reset('colours')";
    let _first = crate::testing::Harness::new(
        script,
        crate::testing::Extras {
            modules: Some(root.join("scripts/ui")),
            extensions: vec![
                rig.runtime.extension(),
                crate::theme::extension(Arc::clone(&theme)),
            ],
            ..Default::default()
        },
    );
    let config = crate::config::load(&rig.config_path).unwrap();
    assert_eq!(config.graphics.place_names, "local");
    let runtime = Runtime::new(&config, None).unwrap();
    let _second = crate::testing::Harness::new(
        "local c = require('lib.theme').bases(); assert(c.general == '#6e130f' and c.location == '#2468ac' and c.social == '#6e130f' and c.expedition == '#c9932e')",
        crate::testing::Extras {
            modules: Some(root.join("scripts/ui")),
            extensions: vec![runtime.extension(), crate::theme::extension(theme)],
            ..Default::default()
        },
    );
}

#[test]
fn debug_settings_are_live_validated_persisted_and_reset_to_config_values() {
    let rig = LiveRig::new("[debug]\nlevel = 1\nrate = 'updates'\n", None, false);
    let _harness = rig.run(
        r"
local d = settings.debug()
assert(d.level == 1 and d.rate == 'updates')
settings.set('debug.level', 0)
settings.set('debug.rate', 'frames')
d = settings.debug()
assert(d.level == 0 and d.rate == 'frames')
for _, pair in ipairs({{'debug.level', 2}, {'debug.level', -1}, {'debug.level', 0.5}, {'debug.rate', 'seconds'}, {'debug.rate', 'other'}}) do
  local before = settings.debug()
  local ok, message = pcall(function() settings.set(pair[1], pair[2]) end)
  assert(not ok and string.find(tostring(message), pair[1], 1, true))
  local after = settings.debug()
  assert(before.level == after.level and before.rate == after.rate)
end
settings.reset('debug')
d = settings.debug()
assert(d.level == 1 and d.rate == 'updates')
",
    );
    let written = fs::read_to_string(&rig.settings_path).expect("settings persisted");
    assert!(
        !written.contains("[debug]"),
        "reset removes both debug overrides"
    );
    let serialized = settings_text(&SettingsOverrides {
        debug_level: Some(1),
        debug_rate: Some("updates"),
        ..Default::default()
    });
    assert!(
        String::from_utf8(serialized)
            .unwrap()
            .contains("[debug]\nlevel = 1\nrate = \"updates\"")
    );
}

#[test]
fn debug_settings_defaults_reset_cleanly_and_control_continuous_draw_requests() {
    let rig = LiveRig::new("", None, false);
    let requests = rig.requests.reader();
    assert_eq!(requests.take().draw_every_refresh, Some(false));
    {
        let _harness =
            rig.run("settings.set('debug.level', 1); settings.set('debug.rate', 'frames')");
    }
    assert_eq!(requests.take().draw_every_refresh, Some(true));
    let written = fs::read_to_string(&rig.settings_path).expect("debug settings are written");
    assert!(written.contains("[debug]\nlevel = 1\nrate = \"frames\""));

    {
        let _harness = rig.run("settings.set('debug.rate', 'updates')");
    }
    assert_eq!(requests.take().draw_every_refresh, Some(false));
    {
        let _harness = rig.run("settings.set('debug.level', 0)");
    }
    assert_eq!(requests.take().draw_every_refresh, Some(false));
    {
        let _harness = rig.run("settings.set('debug.rate', 'frames')");
    }
    assert_eq!(requests.take().draw_every_refresh, Some(false));

    {
        let _harness = rig.run("settings.reset('debug')");
    }
    assert_eq!(requests.take().draw_every_refresh, Some(false));
    let written = fs::read_to_string(&rig.settings_path).expect("settings file remains");
    assert!(!written.contains("[debug]"));
    {
        let _harness =
            rig.run("local d = settings.debug(); assert(d.level == 0 and d.rate == 'frames')");
    }
}

#[test]
fn the_place_name_choice_defaults_to_english_persists_reloads_and_resets_without_touching_graphics()
{
    let dir = crate::testing::Dir::new();
    let config_path = dir.0.join("config.toml");
    fs::write(&config_path, "[game]\nscenario = 'scenario'\n").expect("write config");
    let config = crate::config::load(&config_path).expect("load config and settings");
    let path = config.settings_file.clone().expect("settings path");
    assert_eq!(config.graphics.place_names, "english");
    let runtime = Runtime::new(&config, None).expect("runtime settings");
    assert_eq!(runtime.names.choice(), "english");
    let script = r#"
assert(settings.graphics().place_names == "english")
settings.set("ui.place_names", "local")
assert(settings.graphics().place_names == "local")
local ok, message = pcall(function() settings.set("ui.place_names", "french") end)
assert(not ok and string.find(tostring(message), "english or local", 1, true))
assert(settings.graphics().place_names == "local")
"#;
    let harness = crate::testing::Harness::new(
        script,
        crate::testing::Extras {
            extensions: vec![runtime.extension()],
            ..Default::default()
        },
    );
    drop(harness);
    assert_eq!(
        runtime.names.choice(),
        "local",
        "the shared handle the views read follows the setting at once"
    );
    let written: toml::Value =
        toml::from_str(&fs::read_to_string(&path).expect("settings were written"))
            .expect("written TOML parses");
    assert_eq!(written["ui"]["place_names"].as_str(), Some("local"));
    // A later start reads it back, and the choice is not in the game's own configuration.
    let reloaded = crate::config::load(&config_path).expect("reload");
    assert_eq!(reloaded.graphics.place_names, "local");
    assert_eq!(reloaded.settings_base_graphics.place_names, "english");
    let runtime = Runtime::new(&reloaded, None).expect("runtime settings");
    assert_eq!(runtime.names.choice(), "local");
    let harness = crate::testing::Harness::new(
        "settings.reset('places'); assert(settings.graphics().place_names == 'english')",
        crate::testing::Extras {
            extensions: vec![runtime.extension()],
            ..Default::default()
        },
    );
    drop(harness);
    assert_eq!(runtime.names.choice(), "english");
    assert!(
        !fs::read_to_string(&path)
            .expect("settings file")
            .contains("place_names"),
        "a reset removes the kept choice"
    );
}

#[test]
fn the_graphics_defaults_leave_the_place_name_choice_alone() {
    let rig = LiveRig::with_saved_settings(
        "[frame]\nvsync = true\n",
        Some("[ui]\nplace_names = 'local'\nlist_look = 'rows'\n"),
        Some(ck_window::ScreenSnapshot {
            backing: 1.0,
            screen_points: (2560, 1600),
            visible_points: (2560, 1600),
        }),
        false,
    );
    assert_eq!(rig.runtime.names.choice(), "local");
    {
        let _harness = rig.run(
            "window.open{title='places', width=1280, height=800, clear={0,0,0}, resizable=true}\nsettings.reset('graphics')\nlocal g = settings.graphics()\nassert(g.list_look == 'cards' and g.place_names == 'local')",
        );
    }
    assert_eq!(rig.runtime.names.choice(), "local");
    let written = fs::read_to_string(&rig.settings_path).expect("settings file");
    assert!(written.contains("place_names = \"local\""), "{written}");
    assert!(!written.contains("list_look"), "{written}");
}

#[test]
fn ui_calls_set_read_reset_and_persist_without_changing_other_tab_values() {
    let dir = crate::testing::Dir::new();
    let config_path = dir.0.join("config.toml");
    fs::write(
        &config_path,
        "[game]\nscenario = 'scenario'\n\n[ui.tooltips]\ndelay = 0.3\n\n[input.bindings]\ntime_pause = ['Control+KeyP']\ngame_quickload = []\n",
    )
    .expect("write config");
    let config = crate::config::load(&config_path).expect("load config and settings");
    let path = config.settings_file.clone().expect("settings path");
    let runtime = Runtime::new(&config, None).expect("runtime settings");
    let script = r#"
assert(settings.tooltips().delay == 0.3)
assert(settings.map().pan_pixels_per_frame == 4)
settings.set("ui.tooltips.delay", 3 * 0.1)
assert(math.abs(settings.tooltips().delay - 0.3) < 1e-9)
settings.set("ui.tooltips.delay", 0.8)
settings.set("map.pan_pixels_per_frame", 9)
assert(settings.tooltips().delay == 0.8)
assert(settings.map().pan_pixels_per_frame == 9)
local ok, message = pcall(function() settings.set("ui.tooltips.delay", 0.25) end)
assert(not ok and string.find(tostring(message), "ui.tooltips.delay", 1, true))
assert(settings.tooltips().delay == 0.8)
local actions = settings.bindings()
assert(#actions == 20)
assert(actions[1].name == "close" and actions[1].bindings[1] == "Escape")
local pause, quickload
for _, action in ipairs(actions) do
  if action.name == "time_pause" then pause = action end
  if action.name == "game_quickload" then quickload = action end
end
assert(pause.bindings[1] == "Control+KeyP")
assert(#quickload.bindings == 0)
settings.reset("tooltips")
assert(settings.tooltips().delay == 0.3)
assert(settings.map().pan_pixels_per_frame == 9)
"#;
    let harness = crate::testing::Harness::new(
        script,
        crate::testing::Extras {
            extensions: vec![runtime.extension()],
            ..Default::default()
        },
    );

    let written = fs::read_to_string(&path).expect("settings were written synchronously");
    let written: toml::Value = toml::from_str(&written).expect("written TOML parses");
    assert_eq!(written["map"]["pan_pixels_per_frame"].as_integer(), Some(9));
    assert!(
        written.get("ui").is_none(),
        "tooltips reset removes only its table"
    );
    assert!(!path.with_extension("toml.tmp").exists());
    drop(harness);

    let second_start = crate::config::load(&config_path).expect("second start reads settings");
    assert!(second_start.settings_warnings.is_empty());
    assert!((second_start.tooltips.delay - 0.3).abs() < 1.0e-9);
    assert_eq!(second_start.map_settings.pan_pixels_per_frame, 9);
}

#[test]
fn rejected_sets_name_the_setting_and_write_nothing() {
    let dir = crate::testing::Dir::new();
    let config_path = dir.0.join("config.toml");
    fs::write(&config_path, "[ui.tooltips]\ndelay = 0.3\n").expect("write config");
    let config = crate::config::load(&config_path).expect("load config and settings");
    let path = config.settings_file.clone().expect("settings path");
    let runtime = Runtime::new(&config, None).expect("runtime settings");
    let script = r#"
for _, item in ipairs({
  {"ui.tooltips.delay", 0.25},
  {"ui.tooltips.lock", "never"},
  {"map.pan_pixels_per_frame", 0},
  {"map.directory", "other"},
  {"not.a.setting", 1},
}) do
  local ok, message = pcall(function() settings.set(item[1], item[2]) end)
  assert(not ok and string.find(tostring(message), item[1], 1, true))
end
assert(settings.tooltips().delay == 0.3)
assert(settings.map().pan_pixels_per_frame == 4)
"#;
    let _harness = crate::testing::Harness::new(
        script,
        crate::testing::Extras {
            extensions: vec![runtime.extension()],
            ..Default::default()
        },
    );
    assert!(!path.exists(), "a refused setting does not create the file");
    assert!(!path.with_extension("toml.tmp").exists());
}
