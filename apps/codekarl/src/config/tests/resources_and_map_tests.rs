//! Tests for resource/scene/bindless limits, map control rates and logging/TOML diagnostics.

use super::*;

#[test]
fn resource_and_scene_settings_fill_the_spec_defaults() {
    let config = parse_config("").expect("built-in defaults");
    assert_eq!(config.resources, ResourceConfig::default());
    assert_eq!(config.render.max_quads, 131_072);
    // The application's default texture count is its own (CK-201); every other service limit is the service's default.
    assert_eq!(
        config.resources.service,
        ResourceLimits {
            max_textures: DEFAULT_MAX_TEXTURES,
            ..ResourceLimits::DEFAULT
        }
    );
    let configured = parse_config(
        "[resources]\nmax_textures=7\nmax_pending_jobs=8\ndecode_workers=2\n\
         cpu_pixel_bytes=67108864\nmetadata_bytes=1048576\nmax_prepared_images=32\n\
         max_upload_images_per_batch=16\nmax_upload_bytes_per_batch=1048576\n\
         staging_bytes=134217728\ntexture_bytes=67108864\nmax_extra_revisions=3\n\
         max_adoptions_per_frame=4\nbinding_geometry_bytes=1048576\n\
         [render]\nmax_quads=99\n",
    )
    .expect("all settings are read");
    assert_eq!(configured.resources.service.max_textures, 7);
    assert_eq!(configured.resources.service.max_pending_jobs, 8);
    assert_eq!(configured.resources.service.decode_workers, 2);
    assert_eq!(configured.resources.service.cpu_pixel_bytes, 64 << 20);
    assert_eq!(configured.resources.service.metadata_bytes, 1 << 20);
    assert_eq!(configured.resources.max_prepared_images, 32);
    assert_eq!(configured.resources.max_upload_images_per_batch, 16);
    assert_eq!(configured.resources.max_upload_bytes_per_batch, 1 << 20);
    assert_eq!(configured.resources.staging_bytes, 128 << 20);
    assert_eq!(configured.resources.texture_bytes, 64 << 20);
    assert_eq!(configured.resources.max_extra_revisions, 3);
    assert_eq!(configured.resources.max_adoptions_per_frame, 4);
    assert_eq!(configured.resources.binding_geometry_bytes, 1 << 20);
    assert_eq!(configured.render.max_quads, 99);
    let ConfigValue::Table(whole) = configured.whole else {
        panic!("whole table");
    };
    let ConfigValue::Table(resources) = &whole["resources"] else {
        panic!("VM resources table");
    };
    let ConfigValue::Table(render) = &whole["render"] else {
        panic!("VM render table");
    };
    assert_eq!(resources["max_textures"], ConfigValue::Integer(7));
    assert_eq!(resources["decode_workers"], ConfigValue::Integer(2));
    assert_eq!(
        resources["max_adoptions_per_frame"],
        ConfigValue::Integer(4)
    );
    assert_eq!(render["max_quads"], ConfigValue::Integer(99));
}

#[test]
fn map_is_opt_in_with_mockup_derived_keyboard_defaults_and_custom_rates() {
    let without_map = parse_config("").expect("empty configuration");
    assert!(without_map.map.is_none());
    assert_eq!(
        without_map.bindings,
        ck_window::LoopSettings::default().bindings().clone()
    );

    let defaults = parse_config("[map]\ndirectory = \"fixture\"\n").expect("map defaults");
    let map = defaults.map.expect("configured map");
    assert_eq!(
        map.directory,
        Path::new(PATH).parent().unwrap().join("fixture")
    );
    assert_eq!(map.pan_pixels_per_frame, 4);
    assert_eq!(map.zoom_steps_per_second, 20);
    assert_eq!(map.scroll_points_per_step, 24);
    assert_eq!(
        defaults.bindings.action("map_pan_left").unwrap().bindings()[0]
            .key()
            .name(),
        "ArrowLeft"
    );
    let zoom_in = defaults.bindings.action("map_zoom_in").unwrap().bindings();
    assert_eq!(zoom_in.len(), 2);
    assert_eq!(zoom_in[0].key().name(), "Equal");
    assert_eq!(zoom_in[1].key().name(), "Equal");
    let expected_zoom_in = Bindings::from_entries([(
        "map_zoom_in".to_owned(),
        vec!["Equal".to_owned(), "Shift+Equal".to_owned()],
    )])
    .expect("valid map zoom defaults");
    assert_eq!(
        zoom_in,
        expected_zoom_in
            .action("map_zoom_in")
            .expect("zoom action")
            .bindings()
    );
    assert_eq!(
        defaults.bindings.action("map_zoom_out").unwrap().bindings()[0]
            .key()
            .name(),
        "Minus"
    );

    let mut mapper = ck_input::Mapper::new(defaults.bindings.clone());
    mapper.key(ck_input::Key::Equal, true, false);
    let plain_equal = mapper.snapshot();
    assert!(input_action(&plain_equal, "map_zoom_in").pressed);
    mapper.acknowledge(plain_equal.sequence);
    mapper.key(ck_input::Key::Equal, false, false);
    let released_equal = mapper.snapshot();
    mapper.acknowledge(released_equal.sequence);
    mapper.key(ck_input::Key::ShiftLeft, true, false);
    mapper.key(ck_input::Key::Equal, true, false);
    let shifted_equal = mapper.snapshot();
    assert!(input_action(&shifted_equal, "map_zoom_in").pressed);
    assert!(!input_action(&shifted_equal, "map_zoom_out").pressed);
    mapper.acknowledge(shifted_equal.sequence);
    mapper.key(ck_input::Key::Minus, true, false);
    let modified_minus = mapper.snapshot();
    assert!(!input_action(&modified_minus, "map_zoom_out").held);
    assert!(!modified_minus.actions.iter().any(|state| state.pressed));
    mapper.key(ck_input::Key::ArrowLeft, true, false);
    let modified_arrow = mapper.snapshot();
    assert!(!input_action(&modified_arrow, "map_pan_left").held);

    let custom = parse_config(
        "[map]\ndirectory = \"fixture\"\npan_pixels_per_frame = 9\nzoom_steps_per_second = 31\nscroll_points_per_step = 40\n\
         [input.bindings]\nmap_pan_left = [\"KeyA\"]\n",
    )
    .expect("custom map controls");
    let map = custom.map.expect("configured map");
    assert_eq!(map.pan_pixels_per_frame, 9);
    assert_eq!(map.zoom_steps_per_second, 31);
    assert_eq!(map.scroll_points_per_step, 40);
    assert_eq!(
        custom.bindings.action("map_pan_left").unwrap().bindings()[0]
            .key()
            .name(),
        "KeyA"
    );
    assert_eq!(
        custom.bindings.action("map_pan_right").unwrap().bindings()[0]
            .key()
            .name(),
        "ArrowRight"
    );
}

#[test]
fn map_control_rates_reject_values_outside_their_approved_ranges() {
    for (key, value, range) in [
        ("pan_pixels_per_frame", "0", "1..=32"),
        ("pan_pixels_per_frame", "33", "1..=32"),
        ("zoom_steps_per_second", "0", "1..=60"),
        ("zoom_steps_per_second", "61", "1..=60"),
        ("scroll_points_per_step", "0", "1..=256"),
        ("scroll_points_per_step", "257", "1..=256"),
    ] {
        let text = format!("[map]\ndirectory = \"fixture\"\n{key} = {value}\n");
        let error = parse_config(&text).expect_err(&text);
        assert!(error.contains(key) && error.contains(range), "{error}");
    }
}

#[test]
fn every_new_setting_rejects_one_past_its_range_and_names_the_key() {
    let cases = [
        ("max_textures", "0", "1..=1048576"),
        ("max_pending_jobs", "1048577", "1..=1048576"),
        ("decode_workers", "17", "1..=16"),
        ("cpu_pixel_bytes", "67108863", "67108864..=68719476736"),
        ("metadata_bytes", "17179869185", "1048576..=17179869184"),
        ("max_prepared_images", "4097", "2..=4096"),
        ("max_upload_images_per_batch", "2049", "1..=2048"),
        (
            "max_upload_bytes_per_batch",
            "1048575",
            "1048576..=268435456",
        ),
        ("staging_bytes", "134217727", "134217728..=4294967296"),
        ("texture_bytes", "67108863", "67108864..=68719476736"),
        ("max_extra_revisions", "0", "1..=65536"),
        ("max_adoptions_per_frame", "65537", "1..=65536"),
        (
            "binding_geometry_bytes",
            "4294967297",
            "1048576..=4294967296",
        ),
    ];
    for (key, value, range) in cases {
        let text = format!("[resources]\n{key}={value}\n");
        let error = parse_config(&text).expect_err(&text);
        assert!(
            error.contains(key) && error.contains(range),
            "{key}: {error}"
        );
    }
    for value in ["0", "1048577"] {
        let text = format!("[render]\nmax_quads={value}\n");
        let error = parse_config(&text).expect_err(&text);
        assert!(
            error.contains("max_quads") && error.contains("1..=1048576"),
            "{error}"
        );
    }
    for value in ["0", "65537"] {
        let text = format!("[render]\nmax_groups={value}\n");
        let error = parse_config(&text).expect_err(&text);
        assert!(
            error.contains("max_groups") && error.contains("1..=65536"),
            "{error}"
        );
    }
}

#[test]
fn every_new_setting_accepts_both_range_endpoints() {
    let cases = [
        // The top of `max_textures` is bounded by the bindless table (design §7.1): with the default `max_extra_revisions` (1024)
        // and the checker's slot the largest table (1,000,000 slots) covers 998,975 textures; 1,048,576 is refused with the
        // three numbers (`the_bindless_table_must_cover_the_textures_the_extra_revisions_and_the_checker`).
        ("max_textures", "1", "1", ""),
        ("max_pending_jobs", "1", "1048576", ""),
        ("decode_workers", "1", "16", ""),
        ("cpu_pixel_bytes", "67108864", "68719476736", ""),
        ("metadata_bytes", "1048576", "17179869184", ""),
        (
            "max_prepared_images",
            "2",
            "4096",
            "max_upload_images_per_batch=1\n",
        ),
        (
            "max_upload_images_per_batch",
            "1",
            "2048",
            "max_prepared_images=4096\n",
        ),
        (
            "max_upload_bytes_per_batch",
            "1048576",
            "268435456",
            "staging_bytes=536870912\n",
        ),
        ("staging_bytes", "134217728", "4294967296", ""),
        ("texture_bytes", "67108864", "68719476736", ""),
        // 65,536 textures + 65,536 extra revisions + the checker is one above the default table: a larger one is named.
        (
            "max_extra_revisions",
            "1",
            "65536",
            "[render]\nbindless_texture_slots=200000\n",
        ),
        ("max_adoptions_per_frame", "1", "65536", ""),
        ("binding_geometry_bytes", "1048576", "4294967296", ""),
    ];
    for (key, minimum, maximum, companion) in cases {
        for value in [minimum, maximum] {
            let text = format!("[resources]\n{key}={value}\n{companion}");
            parse_config(&text)
                .unwrap_or_else(|error| panic!("{key}={value} endpoint must be accepted: {error}"));
        }
    }
    // The top `max_textures` that any table can cover, with the largest table.
    parse_config("[resources]\nmax_textures=998975\n[render]\nbindless_texture_slots=1000000\n")
        .expect("the largest table covers 998,975 textures and 1,024 extra revisions");
    for value in ["2", "1000000"] {
        let text = format!("[render]\nbindless_texture_slots={value}\n");
        let result = parse_config(&text);
        // The largest table accepts the default capacities; the smallest table is below the rule and refused (below).
        assert_eq!(result.is_ok(), value == "1000000", "{value}: {result:?}");
    }
    for value in ["1", "1048576"] {
        let text = format!("[render]\nmax_quads={value}\n");
        parse_config(&text).unwrap_or_else(|error| {
            panic!("render.max_quads={value} endpoint must be accepted: {error}")
        });
    }
    for value in ["1", "4096", "65536"] {
        let text = format!("[render]\nmax_groups={value}\n");
        let config = parse_config(&text).unwrap_or_else(|error| {
            panic!("render.max_groups={value} endpoint must be accepted: {error}")
        });
        assert_eq!(config.render.max_groups.to_string(), value);
    }
    assert_eq!(parse_config("").unwrap().render.max_groups, 4_096);
}

#[test]
fn the_bindless_table_must_cover_the_textures_the_extra_revisions_and_the_checker() {
    // Default: 4,096 slots against 2,048 + 1,024 + 1 (CK-201: the table's size is a per-draw cost on MoltenVK).
    let defaults = parse_config("").expect("defaults");
    assert_eq!(defaults.render.bindless_texture_slots, 4_096);
    assert_eq!(defaults.resources.service.max_textures, 2_048);
    assert_eq!(defaults.resources.max_extra_revisions, 1_024);
    assert!(
        u64::from(defaults.render.bindless_texture_slots)
            > u64::from(defaults.resources.service.max_textures)
                + defaults.resources.max_extra_revisions as u64
    );
    // A large table still works when it is configured with the limits it covers: the scale runs' values.
    let scale = "[resources]\nmax_textures=65536\nmax_extra_revisions=1024\n[render]\nbindless_texture_slots=131072\n";
    let scaled = parse_config(scale).expect("the scale runs' explicit limits");
    assert_eq!(scaled.render.bindless_texture_slots, 131_072);
    assert_eq!(scaled.resources.service.max_textures, 65_536);
    // Asking for more textures than the default table covers is refused with the three numbers, never accepted silently.
    let over = "[resources]\nmax_textures=4096\n";
    let error = parse_config(over).expect_err("more textures than the default table covers");
    assert!(
        error.contains("bindless_texture_slots=4096")
            && error.contains("max_textures=4096")
            && error.contains("max_extra_revisions=1024")
            && error.contains("5121"),
        "{error}"
    );
    // One below the rule is refused with the three numbers; exactly the rule is accepted (negative control: a check that
    // forgot the checker's slot would accept 67,560 here).
    let below = "[resources]\nmax_textures=65536\nmax_extra_revisions=1024\n[render]\nbindless_texture_slots=66560\n";
    let error = parse_config(below).expect_err("one below the minimum");
    assert!(
        error.contains("bindless_texture_slots=66560")
            && error.contains("max_textures=65536")
            && error.contains("max_extra_revisions=1024")
            && error.contains("66561"),
        "{error}"
    );
    let exact = below.replace("66560", "66561");
    assert_eq!(
        parse_config(&exact)
            .expect("exactly the rule")
            .render
            .bindless_texture_slots,
        66_561
    );
    // The `[resources]` values move the same slot count from accepted to refused, and back.
    let moved = "[resources]\nmax_textures=65537\nmax_extra_revisions=1024\n[render]\nbindless_texture_slots=66561\n";
    assert!(
        parse_config(moved)
            .expect_err("one more texture")
            .contains("66562")
    );
    let fewer = "[resources]\nmax_textures=100\nmax_extra_revisions=10\n[render]\nbindless_texture_slots=111\n";
    assert!(parse_config(fewer).is_ok());
    // Out of the table's range: refused before the rule is looked at.
    for value in ["0", "1", "1000001", "4294967296"] {
        let text = format!("[render]\nbindless_texture_slots={value}\n");
        let error = parse_config(&text).expect_err("outside the range");
        assert!(error.contains("2..=1000000"), "{value}: {error}");
    }
    // The top of the `max_textures` range cannot be covered by any table: refused with the three numbers.
    let top = "[resources]\nmax_textures=1048576\n[render]\nbindless_texture_slots=1000000\n";
    let error = parse_config(top).expect_err("more textures than any table holds");
    assert!(
        error.contains("max_textures=1048576") && error.contains("1049601"),
        "{error}"
    );
}

#[test]
fn a_capacity_sum_that_would_overflow_u32_is_refused_not_wrapped() {
    // The sum is taken with `checked_add`: `max_textures + max_extra_revisions + 1` above `u32::MAX` is its own refusal. (The
    // `[resources]` ranges keep a parsed pair far below it, so the helper is exercised with the values the ranges forbid.)
    let resources = ResourceConfig {
        max_extra_revisions: usize::try_from(u32::MAX).expect("64-bit"),
        ..ResourceConfig::default()
    };
    let error = bindless_slots(Path::new(PATH), Some(1_000_000), &resources)
        .expect_err("the sum overflows u32");
    assert!(error.contains("overflows u32"), "{error}");
    let wrapped = ResourceConfig {
        max_extra_revisions: usize::try_from(u32::MAX).expect("64-bit")
            - usize::try_from(DEFAULT_MAX_TEXTURES).expect("64-bit"),
        ..ResourceConfig::default()
    };
    // max_textures + (u32::MAX - max_textures) + 1 wraps to 0 in u32 arithmetic: a wrapping sum would accept any table.
    let error = bindless_slots(Path::new(PATH), Some(2), &wrapped).expect_err("wrapped to zero");
    assert!(error.contains("overflows u32"), "{error}");
}

#[test]
fn resource_tables_reject_unknown_and_cross_inconsistent_limits() {
    let unknown = parse_config("[resources]\nmax_texture=7\n").expect_err("unknown key");
    assert!(unknown.contains("max_texture"), "{unknown}");
    let prepared =
        parse_config("[resources]\nmax_prepared_images=2\n").expect_err("inconsistent caps");
    assert!(
        prepared.contains("max_prepared_images") && prepared.contains("twice"),
        "{prepared}"
    );
    let bytes = parse_config("[resources]\nmax_upload_bytes_per_batch=268435456\n")
        .expect_err("staging cap");
    assert!(
        bytes.contains("max_upload_bytes_per_batch") && bytes.contains("staging_bytes/2"),
        "{bytes}"
    );
}

#[test]
fn every_key_is_read() {
    let config = parse_text(
        "[log]\nlevel = \"warn\"\ntimestamps = false\ncolour = \"always\"\n\
         [log.categories]\nruntime = \"debug\"\n\"lua.ui\" = \"trace\"\n",
    )
    .expect("a valid file");
    assert_eq!(config.level, Level::Warn);
    assert!(!config.timestamps);
    assert_eq!(config.colour, ColourMode::Always);
    assert_eq!(
        config.categories,
        [
            ("lua.ui".to_owned(), Level::Trace),
            ("runtime".to_owned(), Level::Debug)
        ]
    );
}

#[test]
fn the_settings_follow_the_category_rules() {
    let config = parse_text(
        "[log]\nlevel = \"warn\"\n[log.categories]\nruntime = \"info\"\n\"lua.ui\" = \"debug\"\n",
    )
    .expect("a valid file");
    let settings = config.settings(false, None).expect("valid categories");
    assert!(settings.filter.allows(Level::Info, "runtime"));
    assert!(!settings.filter.allows(Level::Debug, "runtime"));
    assert!(settings.filter.allows(Level::Debug, "lua.ui.deep"));
    assert!(!settings.filter.allows(Level::Info, "config"));
    assert!(settings.filter.allows(Level::Warn, "config"));
    assert!(settings.timestamps);
    assert!(!settings.colour, "auto colour is off for a pipe");
}

#[test]
fn auto_colour_needs_a_terminal_and_no_no_color() {
    let config = LogConfig::default();
    assert!(config.settings(true, None).expect("settings").colour);
    assert!(
        !config
            .settings(true, Some(OsStr::new("1")))
            .expect("settings")
            .colour
    );
    assert!(!config.settings(false, None).expect("settings").colour);
    let always = parse_text("[log]\ncolour = \"always\"\n").expect("valid");
    assert!(
        always
            .settings(false, Some(OsStr::new("1")))
            .expect("settings")
            .colour
    );
    let never = parse_text("[log]\ncolour = \"never\"\n").expect("valid");
    assert!(!never.settings(true, None).expect("settings").colour);
}

#[test]
fn invalid_toml_names_the_path_and_the_line() {
    let error = parse_text("[log]\nlevel = = 3\n").expect_err("invalid TOML");
    assert!(error.starts_with(PATH), "{error}");
    assert!(error.contains("line 2"), "{error}");
    assert!(!error.contains('\n'), "{error}");
    let first = parse_text("[log\n").expect_err("invalid TOML");
    assert!(first.contains("line 1"), "{first}");
}

#[test]
fn unknown_keys_are_rejected_at_every_level() {
    let top = parse_text("\n\nverbose = true\n").expect_err("unknown key");
    assert!(top.contains("line 3") && top.contains("verbose"), "{top}");
    let log = parse_text("[log]\nlevel = \"info\"\nlouder = true\n").expect_err("unknown key");
    assert!(log.contains("line 3") && log.contains("louder"), "{log}");
    let table = parse_text("[logging]\n").expect_err("unknown table");
    assert!(table.contains("logging"), "{table}");
}

#[test]
fn wrong_types_and_invalid_names_name_the_value() {
    let level = parse_text("[log]\nlevel = \"loud\"\n").expect_err("invalid level");
    assert!(
        level.starts_with(PATH) && level.contains("line 2"),
        "{level}"
    );
    assert!(level.contains("loud"), "{level}");
    let colour = parse_text("[log]\ncolour = \"bright\"\n").expect_err("invalid colour");
    assert!(colour.contains("bright"), "{colour}");
    let kind = parse_text("[log]\ntimestamps = \"yes\"\n").expect_err("wrong type");
    assert!(kind.contains("line 2"), "{kind}");
    let number = parse_text("[log]\nlevel = 3\n").expect_err("wrong type");
    assert!(number.contains("line 2"), "{number}");
    let category = parse_text("[log.categories]\n\"bad name\" = \"info\"\n")
        .expect_err("invalid category name");
    assert!(category.contains("bad name"), "{category}");
    let category_level =
        parse_text("[log.categories]\nruntime = \"loud\"\n").expect_err("invalid level");
    assert!(category_level.contains("loud"), "{category_level}");
}

#[test]
fn log_must_be_a_table_not_an_array() {
    for text in [
        "log = []\n",
        "log = [\"warn\"]\n",
        "log = [\"info\", false, \"never\"]\n",
        "\nlog = [{ level = \"warn\" }]\n",
    ] {
        let error = parse_text(text).expect_err("an array is not a table");
        assert!(error.starts_with(PATH), "{text:?}: {error}");
        assert!(
            error.contains("`log`"),
            "{text:?} does not name the key: {error}"
        );
        assert!(error.contains("line "), "{text:?}: {error}");
        assert!(!error.contains('\n'), "{text:?}: {error}");
    }
    // Wrong scalar types for the whole table, and an array for the categories, are rejected too.
    for text in ["log = 3\n", "log = \"warn\"\n", "[log]\ncategories = []\n"] {
        assert!(parse_text(text).is_err(), "{text:?}");
    }
}

#[test]
fn a_table_is_accepted_in_every_toml_spelling() {
    let expected = parse_text("[log]\nlevel = \"warn\"\ntimestamps = false\n").expect("valid");
    assert_eq!(expected.level, Level::Warn);
    assert_eq!(
        parse_text("log = { level = \"warn\", timestamps = false }\n"),
        Ok(expected),
        "an inline table"
    );
    assert_eq!(parse_text("[log]\n"), Ok(LogConfig::default()));
    assert_eq!(parse_text("log = {}\n"), Ok(LogConfig::default()));
    assert_eq!(
        parse_text(""),
        Ok(LogConfig::default()),
        "absent means the defaults"
    );
}

#[test]
fn an_unreadable_file_names_the_path_and_the_os_error() {
    let error =
        load(Path::new("/nonexistent/codekarl-test/missing.toml")).expect_err("no such file");
    assert_eq!(
        error,
        "cannot read /nonexistent/codekarl-test/missing.toml: \
         No such file or directory (os error 2)"
    );
}
