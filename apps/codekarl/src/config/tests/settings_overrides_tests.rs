//! Tests for debug, graphics, FPS/vsync, tooltip and binding overrides in `settings.toml`.

use super::*;

#[test]
fn debug_configuration_has_strict_defaults_and_rejects_unknown_or_invalid_values() {
    assert_eq!(parse_config("").unwrap().debug, DebugSettings::default());
    assert_eq!(
        parse_config("[debug]\nlevel = 0\nrate = 'frames'\n")
            .unwrap()
            .debug,
        DebugSettings::default()
    );
    assert_eq!(
        parse_config("[debug]\nlevel = 1\nrate = 'updates'\n")
            .unwrap()
            .debug,
        DebugSettings {
            level: 1,
            rate: "updates",
            ..DebugSettings::default()
        }
    );
    assert!(
        parse_config("[debug]\nshow_proposed_glossary_entries = true\n")
            .unwrap()
            .debug
            .show_proposed_glossary_entries
    );
    for (invalid, key) in [
        ("[debug]\nlevel = 2\n", "level"),
        ("[debug]\nlevel = -1\n", "level"),
        ("[debug]\nlevel = 0.5\n", "level"),
        ("[debug]\nrate = 'seconds'\n", "rate"),
        ("[debug]\nextra = true\n", "extra"),
        (
            "[debug]\nshow_proposed_glossary_entries = 'true'\n",
            "show_proposed_glossary_entries",
        ),
    ] {
        let error = parse_config(invalid).expect_err("invalid debug settings are refused");
        assert!(error.contains(key), "{error}");
    }
}

#[test]
fn debug_settings_file_keeps_valid_siblings_and_names_ignored_entries() {
    let dir = crate::testing::Dir::new();
    let config_path = dir.0.join("config.toml");
    fs::write(&config_path, "[debug]\nlevel = 1\nrate = 'frames'\n").unwrap();
    fs::write(
        dir.0.join("settings.toml"),
        "[debug]\nlevel = 2\nrate = 'updates'\nextra = true\n",
    )
    .unwrap();
    let config = load(&config_path).expect("config with tolerant debug settings");
    assert_eq!(
        config.settings_base_debug,
        DebugSettings {
            level: 1,
            rate: "frames",
            ..DebugSettings::default()
        }
    );
    assert_eq!(
        config.debug,
        DebugSettings {
            level: 1,
            rate: "updates",
            ..DebugSettings::default()
        }
    );
    assert_eq!(config.settings_overrides.debug_level, None);
    assert_eq!(config.settings_overrides.debug_rate, Some("updates"));
    assert!(
        config
            .settings_warnings
            .iter()
            .any(|warning| warning.contains("[debug] level"))
    );
    assert!(
        config
            .settings_warnings
            .iter()
            .any(|warning| warning.contains("unknown key `extra`"))
    );

    for (entry, key) in [
        ("level = -1", "level"),
        ("level = 0.5", "level"),
        ("rate = 1", "rate"),
        ("rate = 'seconds'", "rate"),
        (
            "show_proposed_glossary_entries = 1",
            "show_proposed_glossary_entries",
        ),
    ] {
        let invalid = crate::testing::Dir::new();
        let config_path = invalid.0.join("config.toml");
        fs::write(&config_path, "").unwrap();
        fs::write(
            invalid.0.join("settings.toml"),
            format!("[debug]\n{entry}\n"),
        )
        .unwrap();
        let config = load(&config_path).expect("settings-file values are ignored");
        assert_eq!(config.debug, DebugSettings::default(), "{entry}");
        assert!(
            config
                .settings_warnings
                .iter()
                .any(|warning| warning.contains(&format!("[debug] {key}"))),
            "{entry}: {:?}",
            config.settings_warnings
        );
    }
}

#[test]
fn debug_layer_can_be_bound_without_a_game_and_rebound_by_settings() {
    let dir = crate::testing::Dir::new();
    let path = dir.0.join("config.toml");
    fs::write(&path, "[input.bindings]\ndebug_layer = ['F4']\n").unwrap();
    fs::write(
        dir.0.join("settings.toml"),
        "[input.bindings]\ndebug_layer = ['F6']\n",
    )
    .unwrap();
    let config = load(&path).expect("custom debug action in non-game run");
    assert_eq!(
        config.bindings.action("debug_layer").unwrap().bindings()[0].key(),
        ck_input::Key::F6
    );
    assert_eq!(
        config.settings_overrides.bindings.get("debug_layer"),
        Some(&vec!["F6".to_owned()])
    );
}

#[test]
fn graphics_configuration_accepts_the_scale_list_look_and_bounded_resolution() {
    let config = parse_config(
        "[ui]\nscale = 1.5\nlist_look = 'rows'\n\n[window]\nwidth = 1920\nheight = 1080\n",
    )
    .expect("valid graphics configuration");
    assert_eq!(config.graphics.scale_limit_k, Some(3));
    assert_eq!(config.graphics.list_look, "rows");
    assert_eq!(
        (config.graphics.width, config.graphics.height),
        (1920, 1080)
    );
    for bad in [
        "[window]\nwidth = 1279\n",
        "[window]\nheight = 16385\n",
        "[ui]\nlist_look = 'columns'\n",
        "[ui]\nplace_names = 'french'\n",
    ] {
        assert!(parse_config(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_place_name_choice_defaults_to_english_and_the_settings_file_keeps_a_valid_one() {
    assert_eq!(
        parse_config("").expect("empty config").graphics.place_names,
        "english"
    );
    assert_eq!(
        parse_config("[ui]\nplace_names = 'local'\n")
            .expect("local accepted")
            .graphics
            .place_names,
        "local"
    );
    let dir = crate::testing::Dir::new();
    let config_path = dir.0.join("config.toml");
    fs::write(&config_path, "[game]\nscenario = 'scenario'\n").expect("write config");
    let settings = load(&config_path)
        .expect("load")
        .settings_file
        .expect("settings path");
    fs::write(&settings, "[ui]\nplace_names = 'local'\n").expect("write settings");
    let config = load(&config_path).expect("load with settings");
    assert_eq!(config.graphics.place_names, "local");
    assert_eq!(config.settings_overrides.ui_place_names, Some("local"));
    assert_eq!(config.settings_base_graphics.place_names, "english");
    fs::write(&settings, "[ui]\nplace_names = 'klingon'\n").expect("write bad settings");
    let config = load(&config_path).expect("a bad kept value is a warning");
    assert_eq!(config.graphics.place_names, "english");
    assert!(
        config
            .settings_warnings
            .iter()
            .any(|warning| warning.contains("place_names") && warning.contains("english or local")),
        "{:?}",
        config.settings_warnings
    );
}

#[test]
fn graphics_settings_file_overrides_config_and_reports_each_bad_sibling() {
    let dir = crate::testing::Dir::new();
    let config_path = dir.0.join("config.toml");
    fs::write(
        &config_path,
        "[ui]\nscale = 1\nlist_look = 'cards'\n\n[window]\nwidth = 1600\nheight = 900\n",
    )
    .expect("write config");
    let settings_path = dir.0.join("settings.toml");
    fs::write(
        &settings_path,
        "[ui]\nscale = 2\nlist_look = 'rows'\n\n[window]\nwidth = 20000\nheight = 1000\nmode = 'fullscreen'\n",
    )
    .expect("write settings");
    let config = load(&config_path).expect("load config");
    assert_eq!(config.graphics.scale_limit_k, Some(4));
    assert_eq!(config.ui_scale_limit_k, Some(4));
    assert_eq!(config.graphics.list_look, "rows");
    assert_eq!(
        (config.graphics.width, config.graphics.height),
        (1600, 1000)
    );
    assert_eq!(config.graphics.mode, WindowMode::Fullscreen);
    assert_eq!(
        config.settings_overrides.window_mode,
        Some(WindowMode::Fullscreen)
    );
    assert_eq!(config.settings_base_graphics.width, 1600);
    assert_eq!(config.settings_warnings.len(), 1);
    assert!(config.settings_warnings[0].contains("width"));
}

#[test]
fn an_invalid_settings_window_mode_is_ignored_with_a_named_warning() {
    let dir = crate::testing::Dir::new();
    let config_path = dir.0.join("config.toml");
    fs::write(&config_path, "[window]\nmode = 'windowed_fullscreen'\n").expect("write config");
    fs::write(
        dir.0.join("settings.toml"),
        "[window]\nmode = 'exclusive'\n",
    )
    .expect("write settings");

    let config = load(&config_path).expect("invalid player setting is ignored");
    assert_eq!(config.graphics.mode, WindowMode::WindowedFullscreen);
    assert!(config.settings_overrides.window_mode.is_none());
    assert_eq!(config.settings_warnings.len(), 1);
    assert!(config.settings_warnings[0].contains("mode"));
    assert!(config.settings_warnings[0].contains("exclusive"));
}

#[test]
fn fps_limit_is_a_whole_number_from_30_to_240_or_none_and_defaults_to_none() {
    // Arithmetic on the key only: no frame is drawn under any of these numbers.
    assert_eq!(parse_config("").expect("empty").graphics.fps_limit, None);
    for (text, expected) in [
        ("[frame]\nfps_limit = 30\n", Some(30)),
        ("[frame]\nfps_limit = 60\n", Some(60)),
        ("[frame]\nfps_limit = 240\n", Some(240)),
        ("[frame]\nfps_limit = 'none'\n", None),
    ] {
        let config = parse_config(text).unwrap_or_else(|error| panic!("{text}: {error}"));
        assert_eq!(config.graphics.fps_limit, expected, "{text}");
        assert_eq!(config.settings_base_graphics.fps_limit, expected, "{text}");
    }
    for bad in [
        "[frame]\nfps_limit = 29\n",
        "[frame]\nfps_limit = 241\n",
        "[frame]\nfps_limit = 0\n",
        "[frame]\nfps_limit = -60\n",
        "[frame]\nfps_limit = 60.5\n",
        "[frame]\nfps_limit = 60.0\n",
        "[frame]\nfps_limit = 'fast'\n",
        "[frame]\nfps_limit = 'None'\n",
        "[frame]\nfps_limit = true\n",
    ] {
        let error = parse_config(bad).expect_err(bad);
        assert!(error.contains("fps_limit"), "{bad}: {error}");
    }
}

#[test]
fn vsync_is_a_boolean_and_defaults_on() {
    assert!(parse_config("").expect("empty config").graphics.vsync);
    for enabled in [true, false] {
        let text = format!("[frame]\nvsync = {enabled}\n");
        let config = parse_config(&text).unwrap_or_else(|error| panic!("{text}: {error}"));
        assert_eq!(config.graphics.vsync, enabled);
        assert_eq!(config.settings_base_graphics.vsync, enabled);
    }
    for text in [
        "[frame]\nvsync = 1\n",
        "[frame]\nvsync = 'off'\n",
        "[frame]\nvsync = 0.0\n",
    ] {
        let error = parse_config(text).expect_err(text);
        assert!(error.contains("vsync"), "{text}: {error}");
    }
}

#[test]
fn fps_limit_changes_neither_the_update_rate_nor_the_largest_delta() {
    let without = parse_config("").expect("defaults");
    let limited = parse_config("[frame]\nfps_limit = 30\n").expect("limited");
    assert_eq!(limited.frame, without.frame);
    assert_eq!(limited.frame, FrameConfig::default());
    let both = parse_config(
        "[frame]\nupdates_per_second = 30\nmax_delta_seconds = 0.25\nfps_limit = 60\n",
    )
    .expect("all three keys");
    assert_eq!(both.frame.updates_per_second, 30);
    assert_eq!(both.frame.max_delta, Duration::from_millis(250));
    assert_eq!(both.graphics.fps_limit, Some(60));
}

#[test]
fn vsync_settings_file_overrides_config_and_ignores_invalid_values() {
    let dir = crate::testing::Dir::new();
    let config_path = dir.0.join("config.toml");
    let settings_path = dir.0.join("settings.toml");
    let load_with = |config_text: &str, settings_text: &str| {
        fs::write(&config_path, config_text).expect("write config");
        fs::write(&settings_path, settings_text).expect("write settings");
        load(&config_path).expect("load config")
    };
    let kept = load_with("[frame]\nvsync = false\n", "[frame]\nvsync = true\n");
    assert!(kept.graphics.vsync);
    assert!(!kept.settings_base_graphics.vsync);
    assert_eq!(kept.settings_overrides.frame_vsync, Some(true));
    let bad = load_with("[frame]\nvsync = false\n", "[frame]\nvsync = 'off'\n");
    assert!(!bad.graphics.vsync);
    assert_eq!(bad.settings_overrides.frame_vsync, None);
    assert_eq!(bad.settings_warnings.len(), 1);
    assert!(bad.settings_warnings[0].contains("vsync"));
}

#[test]
fn fps_limit_settings_file_overrides_the_configuration_and_names_what_it_ignores() {
    let dir = crate::testing::Dir::new();
    let config_path = dir.0.join("config.toml");
    let settings_path = dir.0.join("settings.toml");
    let load_with = |config_text: &str, settings_text: &str| {
        fs::write(&config_path, config_text).expect("write config");
        fs::write(&settings_path, settings_text).expect("write settings");
        load(&config_path).expect("load config")
    };
    let kept = load_with("", "[frame]\nfps_limit = 60\n");
    assert_eq!(kept.graphics.fps_limit, Some(60));
    assert_eq!(kept.settings_base_graphics.fps_limit, None);
    assert_eq!(kept.settings_overrides.frame_fps_limit, Some(Some(60)));
    assert!(kept.settings_warnings.is_empty());
    let none = load_with(
        "[frame]\nfps_limit = 120\n",
        "[frame]\nfps_limit = 'none'\n",
    );
    assert_eq!(
        none.graphics.fps_limit, None,
        "a kept none beats the configuration's limit"
    );
    assert_eq!(none.settings_base_graphics.fps_limit, Some(120));
    assert_eq!(none.settings_overrides.frame_fps_limit, Some(None));
    for bad in ["29", "241", "1.5", "'fast'", "true"] {
        let config = load_with(
            "[frame]\nfps_limit = 30\n",
            &format!("[frame]\nfps_limit = {bad}\n"),
        );
        assert_eq!(config.graphics.fps_limit, Some(30), "{bad} is ignored");
        assert_eq!(config.settings_overrides.frame_fps_limit, None, "{bad}");
        assert_eq!(config.settings_warnings.len(), 1, "{bad}");
        assert!(config.settings_warnings[0].contains("fps_limit"), "{bad}");
    }
    let other = load_with("", "[frame]\nupdates_per_second = 30\n");
    assert_eq!(
        other.frame.updates_per_second, 60,
        "the settings file cannot change the update rate"
    );
    assert_eq!(other.settings_warnings.len(), 1);
    assert!(other.settings_warnings[0].contains("updates_per_second"));
}

#[test]
fn settings_file_overrides_the_tooltip_values_without_changing_config() {
    let dir = crate::testing::Dir::new();
    let path = dir.0.join("config.toml");
    fs::write(&path, "[ui.tooltips]\ndelay = 0.4\nlock = \"timer\"\n").expect("write config");
    fs::write(
        dir.0.join("settings.toml"),
        "[ui.tooltips]\ndelay = 0.8\nlock = \"disabled\"\n",
    )
    .expect("write settings");

    let config = load(&path).expect("settings overrides are optional and valid");

    assert!((config.tooltips.delay - 0.8).abs() < f64::EPSILON);
    assert_eq!(config.tooltips.lock, "disabled");
    assert_eq!(
        config.whole,
        to_config_value(
            &toml::from_str::<toml::Value>("[ui.tooltips]\ndelay = 0.4\nlock = \"timer\"\n")
                .unwrap()
        )
    );
}

#[test]
fn settings_file_keeps_valid_siblings_and_reports_invalid_entries_by_name() {
    let dir = crate::testing::Dir::new();
    let path = dir.0.join("config.toml");
    fs::write(
        &path,
        "[map]\ndirectory = 'map'\nzoom_steps_per_second = 7\n",
    )
    .expect("write config");
    fs::write(
        dir.0.join("settings.toml"),
        "[ui.tooltips]\ndelay = 0.8\nlock_timer = 0.25\nextra = true\n[map]\npan_pixels_per_frame = 9\ndirectory = 'wrong'\nscroll_points_per_step = 400\n",
    )
    .expect("write settings");

    let config = load(&path).expect("invalid settings entries are ignored");

    assert!((config.tooltips.delay - 0.8).abs() < f64::EPSILON);
    assert!((config.tooltips.lock_timer - 1.0).abs() < f64::EPSILON);
    assert_eq!(config.map_settings.pan_pixels_per_frame, 9);
    assert_eq!(config.map_settings.zoom_steps_per_second, 7);
    assert_eq!(config.map_settings.scroll_points_per_step, 24);
    assert_eq!(config.map.as_ref().unwrap().pan_pixels_per_frame, 9);
    assert_eq!(config.settings_warnings.len(), 4);
    for name in ["lock_timer", "extra", "directory", "scroll_points_per_step"] {
        if name == "scroll_points_per_step" {
            assert!(
                config
                    .settings_warnings
                    .iter()
                    .any(|warning| warning.contains(name))
            );
        } else if name == "directory" {
            assert!(
                config
                    .settings_warnings
                    .iter()
                    .any(|warning| warning.contains("[map] directory"))
            );
        } else {
            assert!(
                config
                    .settings_warnings
                    .iter()
                    .any(|warning| warning.contains(name))
            );
        }
    }
}

#[test]
fn settings_bindings_allowlist_entries_are_independent_and_configuration_values_are_defaults() {
    let dir = crate::testing::Dir::new();
    let path = dir.0.join("config.toml");
    fs::write(&path, "[map]\ndirectory = '.'\n").expect("write config");
    fs::write(
        dir.0.join("settings.toml"),
        "[input.bindings]\nmap_pan_left = ['KeyA', 'Shift+KeyA']\nmap_zoom_out = []\nclose = ['KeyQ']\nmove_left = ['KeyZ']\ntime_pause = ['Space']\nmap_pan_right = ['KeyB', 'KeyB']\nmap_pan_up = ['bad key']\nmap_pan_down = ['KeyA', 'KeyB', 'KeyC']\n",
    )
    .expect("write settings");

    let config = load(&path).expect("bad player entries are ignored independently");
    let bindings = &config.bindings;
    assert_eq!(bindings.action("map_pan_left").unwrap().bindings().len(), 2);
    assert!(
        bindings
            .action("map_zoom_out")
            .unwrap()
            .bindings()
            .is_empty()
    );
    assert_eq!(
        bindings.action("close").unwrap().bindings()[0].key(),
        ck_input::Key::Escape
    );
    assert_eq!(
        bindings.action("move_left").unwrap().bindings()[0].key(),
        ck_input::Key::KeyA
    );
    assert_eq!(
        bindings.action("map_pan_right").unwrap().bindings()[0].key(),
        ck_input::Key::ArrowRight
    );
    assert_eq!(config.settings_overrides.bindings.len(), 2);
    for name in [
        "close",
        "move_left",
        "time_pause",
        "map_pan_right",
        "map_pan_up",
        "map_pan_down",
    ] {
        assert!(
            config
                .settings_warnings
                .iter()
                .any(|warning| warning.contains(name)),
            "missing warning for {name}: {:?}",
            config.settings_warnings
        );
    }
}

#[test]
fn malformed_settings_are_ignored_and_missing_settings_are_silent() {
    let dir = crate::testing::Dir::new();
    let path = dir.0.join("config.toml");
    fs::write(&path, "[ui.tooltips]\ndelay = 0.4\n").expect("write config");
    let absent = load(&path).expect("missing settings are allowed");
    assert!(absent.settings_warnings.is_empty());
    assert!((absent.tooltips.delay - 0.4).abs() < f64::EPSILON);

    fs::write(dir.0.join("settings.toml"), "[ui.tooltips\ndelay = 1").expect("write invalid TOML");
    let malformed = load(&path).expect("malformed settings are ignored");
    assert!((malformed.tooltips.delay - 0.4).abs() < f64::EPSILON);
    assert_eq!(malformed.settings_warnings.len(), 1);
    assert!(malformed.settings_warnings[0].contains("settings.toml"));
}

#[test]
fn settings_path_uses_the_parent_of_the_configured_saves_directory() {
    let dir = crate::testing::Dir::new();
    let config_dir = dir.0.join("config");
    fs::create_dir_all(&config_dir).expect("create config directory");
    let path = config_dir.join("game.toml");
    fs::write(
        &path,
        "[game]\nscenario = '../scenario'\nsaves = '../saves'\n",
    )
    .expect("write config");
    fs::write(
        dir.0.join("settings.toml"),
        "[map]\nzoom_steps_per_second = 33\n",
    )
    .expect("write settings beside the saves directory");

    let config = load(&path).expect("load configured saves and settings");

    assert_eq!(
        config.settings_file,
        Some(config_dir.join("../settings.toml"))
    );
    assert_eq!(config.map_settings.zoom_steps_per_second, 33);
}

#[test]
fn every_bad_settings_entry_is_ignored_independently() {
    let dir = crate::testing::Dir::new();
    let path = dir.0.join("config.toml");
    fs::write(&path, "").expect("write config");
    fs::write(
        dir.0.join("settings.toml"),
        "[ui.tooltips]\ndelay = 0.25\nlock = 'never'\nlock_timer = 3.1\nextra = true\n\n[map]\npan_pixels_per_frame = 0\nzoom_steps_per_second = 61\nscroll_points_per_step = '24'\ndirectory = 'map'\n\n[graphics]\nscale = 2\n",
    )
    .expect("write bad values");

    let config = load(&path).expect("bad settings do not prevent startup");

    assert_eq!(config.tooltips, TooltipsConfig::default());
    assert_eq!(config.map_settings, MapSettings::default());
    assert_eq!(config.settings_warnings.len(), 9);
    for name in [
        "delay",
        "lock",
        "lock_timer",
        "extra",
        "pan_pixels_per_frame",
        "zoom_steps_per_second",
        "scroll_points_per_step",
        "directory",
        "graphics",
    ] {
        assert!(
            config
                .settings_warnings
                .iter()
                .any(|warning| warning.contains(name)),
            "missing warning for {name}: {:?}",
            config.settings_warnings
        );
    }
}

#[test]
fn an_out_of_range_tooltip_delay_is_ignored_without_losing_valid_siblings() {
    let dir = crate::testing::Dir::new();
    let path = dir.0.join("config.toml");
    fs::write(&path, "").expect("write config");
    fs::write(
        dir.0.join("settings.toml"),
        "[ui.tooltips]\ndelay = 2.1\nlock_timer = 2.0\n",
    )
    .expect("write settings");

    let config = load(&path).expect("invalid delay is ignored");

    assert!((config.tooltips.delay - TooltipsConfig::default().delay).abs() < 1.0e-9);
    assert!((config.tooltips.lock_timer - 2.0).abs() < 1.0e-9);
    assert_eq!(config.settings_warnings.len(), 1);
    assert!(config.settings_warnings[0].contains("delay"));
    assert!(config.settings_warnings[0].contains("2.1"));
}
