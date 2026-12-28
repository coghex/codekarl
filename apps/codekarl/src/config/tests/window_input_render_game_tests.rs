//! Tests for window, input bindings, render assets/filters, game scenario and UI scale config.

use super::*;

fn window_backend(text: &str) -> Result<Option<Backend>, String> {
    parse_config(text).map(|config| config.window_backend)
}

#[test]
fn a_window_table_names_a_backend_or_none() {
    assert_eq!(window_backend(""), Ok(None));
    assert_eq!(
        window_backend("[window]\n"),
        Ok(None),
        "an empty table has no backend"
    );
    assert_eq!(
        window_backend("window = {}\n"),
        Ok(None),
        "also as an inline table"
    );
    for backend in [Backend::NativeMetal, Backend::GlfwVulkan] {
        assert_eq!(
            window_backend(&format!("[window]\nbackend = \"{}\"\n", backend.name())),
            Ok(Some(backend))
        );
    }
    // The whole file, `[window]` included, is still every VM's `config`.
    let whole = parse_config("[window]\nbackend = \"glfw-vulkan\"\n")
        .expect("valid")
        .whole;
    let ConfigValue::Table(entries) = whole else {
        panic!("a table");
    };
    assert!(entries.contains_key("window"));
}

#[test]
fn window_errors_are_configuration_errors_with_the_path_and_the_line() {
    for (text, needle) in [
        ("[window]\nbackend = \"metal\"\n", "metal"),
        ("[window]\nbackend = 3\n", "integer `3`"),
        ("[window]\nbackend = true\n", "boolean"),
        ("[window]\nbackend = []\n", "sequence"),
        ("[window]\nbackend = \"\"\n", "unknown backend"),
        ("[window]\nbacked = \"glfw-vulkan\"\n", "backed"),
        ("[window]\ntitle = \"x\"\n", "title"),
        ("window = 3\n", "`window`"),
        ("window = \"native-metal\"\n", "`window`"),
        ("window = []\n", "`window`"),
        ("window = [{ backend = \"glfw-vulkan\" }]\n", "`window`"),
    ] {
        let error = window_backend(text).expect_err(text);
        assert!(error.starts_with(PATH), "{text:?}: {error}");
        assert!(error.contains("line "), "{text:?}: {error}");
        assert!(error.contains(needle), "{text:?}: {error}");
        assert!(!error.contains('\n'), "{text:?}: {error}");
    }
}

#[test]
fn an_unavailable_backend_is_not_a_configuration_error_at_load() {
    // Availability is checked only for a windowed run (`mode::select`), never when loading.
    assert_eq!(
        window_backend("[window]\nbackend = \"native-metal\"\n"),
        Ok(Some(Backend::NativeMetal))
    );
}

#[test]
fn a_window_mode_is_validated_and_defaults_to_windowed() {
    assert_eq!(
        parse_config("").expect("empty config").graphics.mode,
        WindowMode::Windowed
    );
    for (text, mode) in [
        ("windowed", WindowMode::Windowed),
        ("windowed_fullscreen", WindowMode::WindowedFullscreen),
        ("fullscreen", WindowMode::Fullscreen),
    ] {
        let config = parse_config(&format!("[window]\nmode = {text:?}\n")).expect("known mode");
        assert_eq!(config.graphics.mode, mode);
    }
    let error = parse_config("[window]\nmode = 'exclusive'\n")
        .expect_err("unknown modes are refused in config");
    assert!(error.contains("exclusive"), "{error}");
}

fn input_bindings(text: &str) -> Result<Bindings, String> {
    parse_config(text).map(|config| config.bindings)
}

fn bindings_of(entries: &[(&str, &[&str])]) -> Bindings {
    Bindings::from_entries(entries.iter().map(|(action, keys)| {
        (
            (*action).to_owned(),
            keys.iter().map(|key| (*key).to_owned()).collect(),
        )
    }))
    .expect("valid bindings")
}

#[test]
fn an_absent_input_table_gives_the_default_bindings() {
    let defaults = bindings_of(&[]);
    for text in [
        "",
        "[input]
",
        "[input.bindings]
",
    ] {
        assert_eq!(input_bindings(text), Ok(defaults.clone()), "{text:?}");
    }
    assert_eq!(Config::default().bindings, defaults);
}

#[test]
fn a_valid_bindings_table_gives_those_bindings_and_defaults_for_the_rest() {
    let text = "[input.bindings]\nclose = [\"KeyQ\", \"Control+KeyW\"]\njump = [\"Space\"]\n";
    let parsed = input_bindings(text).expect("valid");
    assert_eq!(
        parsed,
        bindings_of(&[("close", &["KeyQ", "Control+KeyW"]), ("jump", &["Space"])])
    );
    assert!(
        parsed.action("move_left").is_some(),
        "the defaults fill the rest"
    );
    assert_eq!(
        parsed.action("close").map(|action| action.bindings().len()),
        Some(2)
    );
}

#[test]
fn an_explicit_empty_list_unbinds_the_action() {
    let parsed = input_bindings("[input.bindings]\nclose = []\n").expect("valid");
    assert_eq!(
        parsed.action("close").map(|action| action.bindings().len()),
        Some(0),
        "Escape no longer closes"
    );
    assert!(
        parsed
            .action("move_left")
            .is_some_and(|action| !action.bindings().is_empty())
    );
}

#[test]
fn every_ck_input_refusal_fails_the_load_with_its_message_naming_the_action_and_entry() {
    for (text, action, entry) in [
        ("[input.bindings]\nclose = [\"Esc\"]\n", "close", "Esc"),
        (
            "[input.bindings]\nclose = [\"Shift+Control+KeyA\"]\n",
            "close",
            "Shift+Control+KeyA",
        ),
        (
            "[input.bindings]\nclose = [\"KeyA\", \"KeyA\"]\n",
            "close",
            "KeyA",
        ),
        ("[input.bindings]\nBad = [\"KeyA\"]\n", "Bad", "Bad"),
        (
            "[input.bindings]\njump = [\"Control+ShiftLeft\"]\n",
            "jump",
            "Control+ShiftLeft",
        ),
        ("[input.bindings]\njump = [\"\"]\n", "jump", ""),
    ] {
        let error = input_bindings(text).expect_err(text);
        assert!(error.starts_with(PATH), "{text:?}: {error}");
        assert!(error.contains("[input.bindings]"), "{text:?}: {error}");
        assert!(
            error.contains(&format!("action {action:?}")),
            "{text:?}: {error}"
        );
        assert!(
            error.contains(&format!("entry {entry:?}")),
            "{text:?}: {error}"
        );
    }
    let nine = "[input.bindings]\nclose = [\"KeyA\",\"KeyB\",\"KeyC\",\"KeyD\",\"KeyE\",\"KeyF\",\"KeyG\",\"KeyH\",\"KeyI\"]\n";
    let error = input_bindings(nine).expect_err("nine bindings");
    assert!(error.contains("at most 8"), "{error}");
}

#[test]
fn an_unknown_key_in_input_or_a_malformed_table_fails_the_load() {
    for (text, needle) in [
        ("[input]\nbindingz = {}\n", "bindingz"),
        ("[input]\ncolour_scheme = true\n", "colour_scheme"),
        ("[input]\nbindings = 3\n", "input.bindings"),
        ("input = 3\n", "`input`"),
        ("input = []\n", "`input`"),
        ("[input.bindings]\nclose = \"Escape\"\n", "sequence"),
        ("[input.bindings]\nclose = [3]\n", "string"),
    ] {
        let error = input_bindings(text).expect_err(text);
        assert!(error.starts_with(PATH), "{text:?}: {error}");
        assert!(error.contains(needle), "{text:?}: {error}");
    }
}

#[test]
fn the_input_table_is_part_of_the_whole_file_every_vm_sees() {
    let config = parse_config("[input.bindings]\nclose = [\"KeyQ\"]\n").expect("valid");
    let ConfigValue::Table(entries) = &config.whole else {
        panic!("a table");
    };
    assert!(entries.contains_key("input"));
}

fn render(text: &str) -> Result<RenderConfig, String> {
    parse_config(text).map(|config| config.render)
}

#[test]
fn an_absent_render_table_or_keys_give_nearest_and_the_assets_directory_beside_the_file() {
    for text in ["", "[render]\n", "[render]\nassets = \"assets\"\n"] {
        let config = render(text).expect(text);
        assert_eq!(config.filter, ImageFilter::Nearest, "{text:?}");
        assert_eq!(
            config.assets,
            Some(PathBuf::from("/tmp/codekarl-test/assets")),
            "{text:?}"
        );
    }
    // Without a configuration file there is no directory to be relative to.
    assert_eq!(Config::default().render, RenderConfig::default());
    assert_eq!(Config::default().render.assets, None);
}

#[test]
fn each_valid_filter_and_a_relative_assets_directory_are_read() {
    for (name, filter) in [
        ("nearest", ImageFilter::Nearest),
        ("linear", ImageFilter::Linear),
    ] {
        let config = render(&format!("[render]\nfilter = \"{name}\"\n")).expect(name);
        assert_eq!(config.filter, filter);
    }
    let config = render("[render]\nassets = \"../pictures/png\"\n").expect("assets");
    assert_eq!(
        config.assets,
        Some(PathBuf::from("/tmp/codekarl-test/../pictures/png")),
        "relative to the configuration file's directory"
    );
    let config = render("[render]\nassets = \"/srv/art\"\n").expect("absolute");
    assert_eq!(
        config.assets,
        Some(PathBuf::from("/srv/art")),
        "an absolute path stands"
    );
}

#[test]
fn render_errors_are_configuration_errors_with_the_path_and_the_line() {
    for (text, needle) in [
        ("[render]\nfilter = \"bilinear\"\n", "unknown filter"),
        ("[render]\nfilter = \"\"\n", "nearest"),
        ("[render]\nfilter = 3\n", "integer `3`"),
        ("[render]\nassets = 3\n", "integer `3`"),
        ("[render]\nassets = true\n", "boolean"),
        ("[render]\nfiltre = \"linear\"\n", "filtre"),
        ("[render]\nscale = 2\n", "scale"),
        ("render = 3\n", "`render`"),
        ("render = \"linear\"\n", "`render`"),
        ("render = []\n", "`render`"),
    ] {
        let error = render(text).expect_err(text);
        assert!(error.starts_with(PATH), "{text:?}: {error}");
        assert!(error.contains("line "), "{text:?}: {error}");
        assert!(error.contains(needle), "{text:?}: {error}");
        assert!(!error.contains('\n'), "{text:?}: {error}");
    }
}

#[test]
fn the_render_table_is_part_of_the_whole_file_every_vm_sees() {
    let whole = parse_config("[render]\nfilter = \"linear\"\n")
        .expect("valid")
        .whole;
    let ConfigValue::Table(entries) = whole else {
        panic!("a table");
    };
    assert!(entries.contains_key("render"));
}

#[test]
fn game_names_a_scenario_and_defaults_the_saves_directory_beside_the_file() {
    let config = parse_config("[game]\nscenario = \"scenario\"\n").unwrap();
    assert_eq!(
        config.game,
        Some(GameConfig {
            scenario: PathBuf::from("/tmp/codekarl-test/scenario"),
            saves: PathBuf::from("/tmp/codekarl-test/saves"),
            events_fixture: None,
        })
    );
    // The scenario is the map source, with the default camera rates.
    assert_eq!(
        config.map,
        Some(MapConfig {
            directory: PathBuf::from("/tmp/codekarl-test/scenario"),
            pan_pixels_per_frame: 4,
            zoom_steps_per_second: 20,
            scroll_points_per_step: 24,
        })
    );
    let custom = parse_config(
        "[game]\nscenario = \"s\"\nsaves = \"elsewhere/slots\"\n[map]\npan_pixels_per_frame = 7\n",
    )
    .unwrap();
    assert_eq!(
        custom.game.unwrap().saves,
        PathBuf::from("/tmp/codekarl-test/elsewhere/slots")
    );
    assert_eq!(custom.map.unwrap().pan_pixels_per_frame, 7);
}

#[test]
fn no_game_table_means_no_simulation() {
    assert_eq!(parse_config("").unwrap().game, None);
    assert_eq!(
        parse_config("[map]\ndirectory = \"m\"\n").unwrap().game,
        None
    );
}

#[test]
fn game_without_a_scenario_or_with_an_unknown_key_is_refused() {
    let missing = parse_config("[game]\nsaves = \"s\"\n").unwrap_err();
    assert!(
        missing.contains("[game]: scenario is required"),
        "{missing}"
    );
    let empty = parse_config("[game]\n").unwrap_err();
    assert!(empty.contains("[game]"), "{empty}");
    let unknown = parse_config("[game]\nscenario = \"s\"\nspeed = 3\n").unwrap_err();
    assert!(unknown.contains("speed"), "{unknown}");
    assert!(parse_config("game = 3\n").is_err());
    assert!(parse_config("[game]\nscenario = 3\n").is_err());
}

#[test]
fn a_scenario_and_a_map_directory_cannot_both_be_set() {
    let error = parse_config("[game]\nscenario = \"s\"\n[map]\ndirectory = \"m\"\n").unwrap_err();
    assert!(
        error.contains("[game] scenario and [map] directory cannot both be set"),
        "{error}"
    );
}

#[test]
fn typed_text_adds_no_bound_action_a_games_bindings_include_find() {
    // CK-314: a digit, a letter or an editing key reaches a widget as a typed entry, never as an action. The game's actions are the
    // loop's 6 (the map's pan and zoom among them), the 10 time and save actions, the fullscreen, find and debug layer keys.
    let config = parse_config("[game]\nscenario = \"s\"\n").unwrap();
    let names: Vec<_> = config
        .bindings
        .actions()
        .iter()
        .map(ck_window::ActionBindings::name)
        .collect();
    assert_eq!(names.len(), 25, "{names:?}");
    assert_eq!(
        config.bindings.action("debug_layer").unwrap().bindings()[0].key(),
        ck_input::Key::F3
    );
    assert!(
        names.iter().all(|name| ![
            "type",
            "typed",
            "text",
            "backspace",
            "enter",
            "tab",
            "edit_left",
            "edit_right"
        ]
        .contains(name)),
        "{names:?}"
    );
}

#[test]
fn the_time_and_save_actions_have_defaults_only_with_a_scenario() {
    let actions = [
        ("time_pause", "Space"),
        ("time_speed_1", "Digit1"),
        ("time_speed_2", "Digit2"),
        ("time_speed_3", "Digit3"),
        ("time_speed_4", "Digit4"),
        ("time_speed_5", "Digit5"),
        ("time_faster", "BracketRight"),
        ("time_slower", "BracketLeft"),
        ("game_quicksave", "F5"),
        ("game_quickload", "F9"),
        ("window_fullscreen", "F11"),
        ("game_find", "KeyF"),
    ];
    for text in ["", "[map]\ndirectory = \"m\"\n"] {
        let config = parse_config(text).unwrap();
        for (action, _) in actions {
            assert!(config.bindings.action(action).is_none(), "{action}");
        }
    }
    let config = parse_config("[game]\nscenario = \"s\"\n").unwrap();
    for (action, key) in actions {
        let bindings = config.bindings.action(action).unwrap().bindings();
        assert_eq!(bindings.len(), 1, "{action}");
        assert_eq!(bindings[0].key().name(), key, "{action}");
    }
    // The map's defaults are still there, and a configured binding replaces a default.
    assert!(config.bindings.action("map_pan_left").is_some());
    let rebound = parse_config(
        "[game]\nscenario = \"s\"\n[input.bindings]\ntime_pause = [\"KeyP\"]\ngame_quickload = []\n",
    )
    .unwrap();
    assert_eq!(
        rebound.bindings.action("time_pause").unwrap().bindings()[0]
            .key()
            .name(),
        "KeyP"
    );
    assert!(
        rebound
            .bindings
            .action("game_quickload")
            .unwrap()
            .bindings()
            .is_empty()
    );
}

#[test]
fn the_fullscreen_action_is_rebindable_and_clearable_in_the_config() {
    let rebound =
        parse_config("[game]\nscenario = \"s\"\n[input.bindings]\nwindow_fullscreen = [\"F10\"]\n")
            .unwrap();
    let keys: Vec<_> = rebound
        .bindings
        .action("window_fullscreen")
        .unwrap()
        .bindings()
        .iter()
        .map(|binding| binding.key().name())
        .collect();
    assert_eq!(keys, ["F10"]);
    let cleared =
        parse_config("[game]\nscenario = \"s\"\n[input.bindings]\nwindow_fullscreen = []\n")
            .unwrap();
    assert!(
        cleared
            .bindings
            .action("window_fullscreen")
            .unwrap()
            .bindings()
            .is_empty()
    );
    assert!(
        REBINDABLE_ACTIONS.contains(&"window_fullscreen"),
        "the per-entry validation admits it"
    );
    assert!(REBINDABLE_ACTIONS.contains(&"debug_layer"));
    assert!(REBINDABLE_ACTIONS.contains(&"game_find"));
    let find = parse_config("[game]\nscenario = \"s\"\n[input.bindings]\ngame_find = [\"KeyG\"]\n")
        .unwrap();
    assert_eq!(
        find.bindings.action("game_find").unwrap().bindings()[0]
            .key()
            .name(),
        "KeyG"
    );
}

#[test]
fn ui_scale_is_one_one_and_a_half_or_two_and_unknown_ui_keys_are_refused() {
    for (text, k) in [
        ("[ui]\nscale = 1\n", Some(2)),
        ("[ui]\nscale = 1.5\n", Some(3)),
        ("[ui]\nscale = 2\n", Some(4)),
        ("[ui]\nscale = 2.0\n", Some(4)),
        ("[ui]\nscale = 1.0\n", Some(2)),
        ("", None),
        ("[ui]\n", None),
    ] {
        let config = parse_config(text).unwrap();
        assert_eq!(config.ui_scale_limit_k, k, "{text:?}");
    }
    for bad in ["0", "3", "1.25", "\"2\"", "-1", "true"] {
        let refused = parse_config(&format!("[ui]\nscale = {bad}\n")).unwrap_err();
        assert!(
            refused.contains("[ui]") && refused.contains("use 1, 1.5 or 2"),
            "{bad}: {refused}"
        );
    }
    let unknown = parse_config("[ui]\ncolour = 1\n").unwrap_err();
    assert!(unknown.contains("colour"), "{unknown}");
    assert!(parse_config("ui = 3\n").is_err());
}

#[test]
fn points_per_pixel_is_retired_and_the_refusal_names_the_new_key() {
    for value in ["2", "1", "9", "\"x\""] {
        let refused = parse_config(&format!("[ui]\npoints_per_pixel = {value}\n")).unwrap_err();
        assert!(
            refused.contains("points_per_pixel is retired") && refused.contains("scale"),
            "{value}: {refused}"
        );
    }
}

#[test]
fn the_old_font_scale_key_is_refused_naming_the_new_one_alone_and_beside_it() {
    let expected = "[ui]: font_points_per_pixel was renamed: use scale (1, 1.5 or 2)";
    for text in [
        "[ui]\nfont_points_per_pixel = 2\n",
        "[ui]\nfont_points_per_pixel = 2\npoints_per_pixel = 2\n",
        "[ui]\npoints_per_pixel = 2\nfont_points_per_pixel = 9\n",
        "[ui]\nfont_points_per_pixel = \"x\"\n",
    ] {
        let refused = parse_config(text).unwrap_err();
        assert!(refused.ends_with(expected), "{text:?}: {refused}");
        assert!(
            refused.starts_with("/tmp/codekarl-test/config.toml: "),
            "{text:?}: {refused}"
        );
    }
}

#[test]
fn a_scenario_requires_nearest_sampling_and_names_both_keys_otherwise() {
    let game = "[game]\nscenario = \"s\"\n";
    parse_config(game).unwrap();
    parse_config(&format!("{game}[render]\nfilter = \"nearest\"\n")).unwrap();
    let refused = parse_config(&format!("{game}[render]\nfilter = \"linear\"\n")).unwrap_err();
    assert!(
        refused.contains("[render] filter") && refused.contains("[game] scenario"),
        "{refused}"
    );
    // Without a scenario nothing changes.
    let linear = parse_config("[render]\nfilter = \"linear\"\n").unwrap();
    assert_eq!(linear.render.filter, ImageFilter::Linear);
}
