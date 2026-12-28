//! Tests for runtime deadlines, frame/tooltip range checks, Lua VMs and TOML value conversion.

use super::*;

// ---- the `runtime` table

fn deadlines(text: &str) -> Result<OwnerDeadlines, String> {
    parse_config(text).map(|config| config.deadlines)
}

#[test]
fn the_owner_deadlines_default_to_5_5_and_1_seconds() {
    let defaults = OwnerDeadlines {
        start: Duration::from_secs(5),
        stop: Duration::from_secs(5),
        cleanup: Duration::from_secs(1),
    };
    assert_eq!(OwnerDeadlines::default(), defaults);
    assert_eq!(deadlines(""), Ok(defaults));
    assert_eq!(deadlines("[runtime]\n"), Ok(defaults));
}

#[test]
fn each_timeout_is_read_as_integer_or_fractional_seconds() {
    let read =
        deadlines("[runtime]\nstart_timeout = 60\nstop_timeout = 0.2\ncleanup_timeout = 2.5\n")
            .expect("valid timeouts");
    assert_eq!(read.start, Duration::from_secs(60));
    assert_eq!(read.stop, Duration::from_millis(200));
    assert_eq!(read.cleanup, Duration::from_millis(2500));
    let one = deadlines("[runtime]\nstop_timeout = 1\n").expect("one second");
    assert_eq!(one.stop, Duration::from_secs(1));
    assert_eq!(
        one.start,
        Duration::from_secs(5),
        "the others keep their defaults"
    );
    assert_eq!(
        deadlines("runtime = { start_timeout = 7 }\n")
            .expect("inline")
            .start,
        Duration::from_secs(7)
    );
}

#[test]
fn timeouts_that_are_not_numbers_or_are_out_of_range_are_configuration_errors() {
    for value in [
        "\"5\"",
        "true",
        "[5]",
        "{ a = 1 }",
        "nan",
        "-nan",
        "inf",
        "-inf",
        "0",
        "0.0",
        "-1",
        "-0.5",
        "60.0001",
        "61",
        "1e300",
        "1e-400",
        "9223372036854775807",
        "-9223372036854775808",
        "2026-10-19",
        "2026-10-19T10:00:00Z",
    ] {
        for key in ["start_timeout", "stop_timeout", "cleanup_timeout"] {
            let text = format!("[runtime]\n{key} = {value}\n");
            let error = deadlines(&text).expect_err(&text);
            assert!(
                error.starts_with(PATH) && error.contains("line 2"),
                "{text:?}: {error}"
            );
            assert!(!error.contains('\n'), "{text:?}: {error}");
        }
    }
    let range = deadlines("[runtime]\nstop_timeout = 61\n").expect_err("out of range");
    assert!(
        range.contains("61") && range.contains("at most 60"),
        "{range}"
    );
    let kind = deadlines("[runtime]\nstop_timeout = \"5\"\n").expect_err("a string");
    assert!(kind.contains("number of seconds"), "{kind}");
}

#[test]
fn frame_absent_gives_the_design_defaults() {
    for text in ["", "[frame]\n", "# nothing\n"] {
        let config = parse_config(text).expect(text);
        assert_eq!(config.frame, FrameConfig::default(), "{text:?}");
        assert_eq!(config.frame.updates_per_second, 60);
        assert_eq!(config.frame.max_delta, Duration::from_millis(100));
    }
    // Each key alone leaves the other at its default.
    let rate = parse_config("[frame]\nupdates_per_second = 30\n").expect("a rate");
    assert_eq!(rate.frame.updates_per_second, 30);
    assert_eq!(rate.frame.max_delta, Duration::from_millis(100));
    let delta = parse_config("[frame]\nmax_delta_seconds = 0.25\n").expect("a delta");
    assert_eq!(delta.frame.updates_per_second, 60);
    assert_eq!(delta.frame.max_delta, Duration::from_millis(250));
}

#[test]
fn tooltip_settings_default_and_accept_endpoints_and_export_to_lua() {
    let defaults = parse_config("").expect("empty config").tooltips;
    assert_eq!(defaults, TooltipsConfig::default());
    let configured =
        parse_config("[ui.tooltips]\ndelay = 0\nlock = \"middle_mouse\"\nlock_timer = 3\n")
            .expect("valid tooltip settings")
            .tooltips;
    assert!((configured.delay - 0.0).abs() < f64::EPSILON);
    assert_eq!(configured.lock, "middle_mouse");
    assert!((configured.lock_timer - 3.0).abs() < f64::EPSILON);
    let ConfigValue::Table(table) = configured.value() else {
        panic!("tooltip settings table")
    };
    assert_eq!(table.get("delay"), Some(&ConfigValue::Float(0.0)));
    assert_eq!(
        table.get("lock"),
        Some(&ConfigValue::String("middle_mouse".to_owned()))
    );
    assert_eq!(table.get("lock_timer"), Some(&ConfigValue::Float(3.0)));
}

#[test]
fn invalid_tooltip_settings_name_the_table_key_and_accepted_values() {
    for (text, key) in [
        ("[ui.tooltips]\ndelay = 2.1\n", "delay"),
        ("[ui.tooltips]\ndelay = 0.25\n", "delay"),
        ("[ui.tooltips]\nlock = \"always\"\n", "lock"),
        ("[ui.tooltips]\nlock_timer = 0.2\n", "lock_timer"),
        ("[ui.tooltips]\nother = 1\n", "other"),
        ("[ui.tooltips]\ndelay = \"0.3\"\n", "delay"),
    ] {
        let error = parse_config(text).expect_err(text);
        assert!(
            error.contains("[ui.tooltips]") && error.contains(key),
            "{text:?}: {error}"
        );
    }
}

#[test]
fn frame_values_are_accepted_at_the_ends_of_their_ranges() {
    for (rate, delta, seconds) in [
        ("1", "1.0", Duration::from_secs(1)),
        ("1", "1", Duration::from_secs(1)),
        ("240", "0.001", Duration::from_millis(1)),
        ("240", "0.5", Duration::from_millis(500)),
    ] {
        let text = format!("[frame]\nupdates_per_second = {rate}\nmax_delta_seconds = {delta}\n");
        let config = parse_config(&text).expect(&text);
        assert_eq!(config.frame.updates_per_second.to_string(), rate, "{text}");
        assert_eq!(config.frame.max_delta, seconds, "{text}");
        config.frame.update_settings().expect("the loop takes them");
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the table of refusals and the checks on each read best together"
)]
fn a_frame_value_out_of_range_fails_the_load_naming_the_key_the_value_and_the_range() {
    for (text, key, shown, range) in [
        (
            "updates_per_second = 0",
            "updates_per_second",
            "0",
            "1 to 240",
        ),
        (
            "updates_per_second = 241",
            "updates_per_second",
            "241",
            "1 to 240",
        ),
        (
            "updates_per_second = -5",
            "updates_per_second",
            "-5",
            "1 to 240",
        ),
        (
            "updates_per_second = 4294967296",
            "updates_per_second",
            "4294967296",
            "1 to 240",
        ),
        (
            "updates_per_second = 60.5",
            "updates_per_second",
            "60.5",
            "integer",
        ),
        (
            "updates_per_second = 60.0",
            "updates_per_second",
            "60",
            "integer",
        ),
        (
            "updates_per_second = \"60\"",
            "updates_per_second",
            "",
            "integer",
        ),
        (
            "max_delta_seconds = 0",
            "max_delta_seconds",
            "0",
            "greater than 0 and at most 1",
        ),
        (
            "max_delta_seconds = 0.0",
            "max_delta_seconds",
            "0",
            "greater than 0 and at most 1",
        ),
        (
            "max_delta_seconds = -0.1",
            "max_delta_seconds",
            "-0.1",
            "greater than 0 and at most 1",
        ),
        (
            "max_delta_seconds = 1.5",
            "max_delta_seconds",
            "1.5",
            "greater than 0 and at most 1",
        ),
        (
            "max_delta_seconds = 2",
            "max_delta_seconds",
            "2",
            "greater than 0 and at most 1",
        ),
        (
            "max_delta_seconds = inf",
            "max_delta_seconds",
            "inf",
            "greater than 0 and at most 1",
        ),
        (
            "max_delta_seconds = nan",
            "max_delta_seconds",
            "NaN",
            "greater than 0 and at most 1",
        ),
        (
            "max_delta_seconds = \"0.1\"",
            "max_delta_seconds",
            "",
            "number",
        ),
    ] {
        let text = format!("[frame]\n{text}\n");
        let error = parse_config(&text).expect_err(&text);
        assert!(
            error.starts_with(PATH) && error.contains("line 2"),
            "{text:?}: {error}"
        );
        assert!(error.contains(key), "{text:?} names the key: {error}");
        assert!(error.contains(shown), "{text:?} shows the value: {error}");
        assert!(error.contains(range), "{text:?} states the range: {error}");
        assert!(!error.contains('\n'), "{text:?}: {error}");
    }
}

#[test]
fn a_positive_max_delta_below_the_timer_resolution_is_refused_for_that_reason() {
    // Negative control: accepting the zero duration, or giving such a value the numeric-range wording, fails
    // here (the range sentence would claim 1e-12 is outside "greater than 0 and at most 1").
    // Below the minimum, whether it would round to zero (1e-12, 4e-10, 5e-10) or up to one nanosecond (0.999e-9 and the
    // next f64 below 1e-9): all refused, none by rounding.
    let below_one_nanosecond = f64::from_bits(1e-9_f64.to_bits() - 1);
    let next_below = format!("{below_one_nanosecond:e}");
    let next_below_shown = below_one_nanosecond.to_string();
    for (written, shown) in [
        ("1e-12", "0.000000000001"),
        ("4e-10", "0.0000000004"),
        ("5e-10", "0.0000000005"),
        ("9.99e-10", "0.000000000999"),
        ("0.0000000001", "0.0000000001"),
        (next_below.as_str(), next_below_shown.as_str()),
    ] {
        let text = format!("[frame]\nmax_delta_seconds = {written}\n");
        let error = parse_config(&text).expect_err(&text);
        assert!(
            error.starts_with(PATH) && error.contains("line 2"),
            "{error}"
        );
        assert!(
            error.contains("max_delta_seconds"),
            "names the key: {error}"
        );
        assert!(error.contains(shown), "shows the value: {error}");
        assert!(error.contains("timer resolution"), "states why: {error}");
        assert!(
            error.contains("one nanosecond"),
            "states the limit: {error}"
        );
        assert!(
            !error.contains("out of range"),
            "not the range wording: {error}"
        );
        assert!(!error.contains('\n'), "{error}");
    }
}

#[test]
fn the_smallest_accepted_max_delta_is_exactly_one_nanosecond_and_range_errors_keep_their_wording() {
    let config = parse_config("[frame]\nmax_delta_seconds = 1e-9\n").expect("one nanosecond");
    assert_eq!(config.frame.max_delta, Duration::from_nanos(1));
    // Just above it is accepted too, as the nearest nanosecond.
    let above = f64::from_bits(1e-9_f64.to_bits() + 1);
    let config =
        parse_config(&format!("[frame]\nmax_delta_seconds = {above:e}\n")).expect("just above");
    assert_eq!(config.frame.max_delta, Duration::from_nanos(1));
    for text in [
        "max_delta_seconds = 0",
        "max_delta_seconds = 1.5",
        "max_delta_seconds = -1e-12",
    ] {
        let error = parse_config(&format!("[frame]\n{text}\n")).expect_err(text);
        assert!(error.contains("out of range"), "{text}: {error}");
        assert!(!error.contains("timer resolution"), "{text}: {error}");
    }
}

#[test]
fn the_frame_table_rejects_unknown_keys_and_non_tables() {
    for text in [
        "[frame]\nrate = 60\n",
        "[frame]\nupdates_per_second = 60\nfps = 1\n",
        "frame = 60\n",
        "frame = [60, 0.1]\n",
        "frame = \"fast\"\n",
    ] {
        let error = parse_config(text).expect_err(text);
        assert!(error.starts_with(PATH), "{text:?}: {error}");
    }
}

#[test]
fn the_runtime_table_rejects_unknown_keys_and_non_tables() {
    for text in [
        "[runtime]\ntimeout = 5\n",
        "[runtime]\nstart = 5\n",
        "runtime = []\n",
        "runtime = [5, 5, 1]\n",
        "runtime = 5\n",
        "runtime = \"fast\"\n",
    ] {
        let error = deadlines(text).expect_err(text);
        assert!(error.starts_with(PATH), "{text:?}: {error}");
    }
}

#[test]
fn only_a_number_of_seconds_in_range_becomes_a_duration() {
    assert_eq!(
        Seconds::from_f64(0.2),
        Some(Seconds(Duration::from_millis(200)))
    );
    assert_eq!(
        Seconds::from_f64(60.0),
        Some(Seconds(Duration::from_secs(60)))
    );
    for bad in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        0.0,
        -0.0,
        -1.0,
        60.000_001,
        f64::MAX,
        1e-300,
    ] {
        assert_eq!(Seconds::from_f64(bad), None, "{bad}");
    }
    assert_eq!(Seconds::from_u64(1), Some(Seconds(Duration::from_secs(1))));
    assert_eq!(
        Seconds::from_u64(60),
        Some(Seconds(Duration::from_secs(60)))
    );
    assert_eq!(Seconds::from_u64(0), None);
    assert_eq!(Seconds::from_u64(61), None);
    assert_eq!(Seconds::from_u64(u64::MAX), None);
}

// ---- the `lua` tables

fn vms(text: &str) -> Result<Vec<(String, String)>, String> {
    parse_config(text).map(|config| {
        config
            .vms
            .into_iter()
            .map(|vm| (vm.name, vm.entry.display().to_string()))
            .collect()
    })
}

#[test]
fn no_lua_table_means_no_vms() {
    assert_eq!(vms(""), Ok(Vec::new()));
    assert_eq!(vms("[log]\nlevel = \"warn\"\n"), Ok(Vec::new()));
    assert_eq!(vms("[lua]\n"), Ok(Vec::new()));
    assert_eq!(Config::default().vms, Vec::new());
}

#[test]
fn vms_are_listed_in_name_order_with_entries_resolved_against_the_configuration_directory() {
    let text = "[lua.ui]\nentry = \"ui/main.lua\"\n\
                [lua.gameplay]\nentry = \"../scripts/gameplay/main.lua\"\n\
                [lua.a_1]\nentry = \"/abs/a.lua\"\n";
    assert_eq!(
        vms(text),
        Ok(vec![
            ("a_1".to_owned(), "/abs/a.lua".to_owned()),
            (
                "gameplay".to_owned(),
                "/tmp/codekarl-test/../scripts/gameplay/main.lua".to_owned()
            ),
            ("ui".to_owned(), "/tmp/codekarl-test/ui/main.lua".to_owned()),
        ])
    );
    // A configuration file named without a directory resolves against the working directory.
    let config = parse(
        Path::new("codekarl.toml"),
        "[lua.ui]\nentry = \"main.lua\"\n",
    )
    .expect("valid");
    assert_eq!(config.vms[0].entry, Path::new("main.lua"));
    // Inline tables work like standard ones.
    assert_eq!(
        vms("lua = { ui = { entry = \"m.lua\" } }\n"),
        Ok(vec![(
            "ui".to_owned(),
            "/tmp/codekarl-test/m.lua".to_owned()
        )])
    );
}

#[test]
fn a_missing_entry_script_file_is_not_a_configuration_error() {
    assert!(vms("[lua.ui]\nentry = \"does/not/exist.lua\"\n").is_ok());
}

#[test]
fn lua_tables_with_bad_shapes_names_or_keys_are_configuration_errors() {
    for text in [
        "[lua.ui]\n",            // no entry
        "[lua.ui]\nentry = 3\n", // a non-string entry
        "[lua.ui]\nentry = [\"m.lua\"]\n",
        "[lua.ui]\nentry = \"m.lua\"\nextra = 1\n", // an unknown key
        "[lua.ui]\nentry = \"m.lua\"\nconfig = {}\n",
        "[lua.UI]\nentry = \"m.lua\"\n", // invalid names
        "[lua.\"a-b\"]\nentry = \"m.lua\"\n",
        "[lua.\"\"]\nentry = \"m.lua\"\n",
        "[lua.\"a b\"]\nentry = \"m.lua\"\n",
        "[lua.\"ü\"]\nentry = \"m.lua\"\n",
        "lua = 3\n", // not a table of tables
        "lua = \"ui\"\n",
        "lua = []\n",
        "lua = [{ entry = \"m.lua\" }]\n",
        "[lua]\nui = 3\n",
        "[lua]\nui = \"m.lua\"\n",
        "[lua]\nui = []\n",
        "[lua]\nui = [\"m.lua\"]\n",
        "[lua]\nentry = \"m.lua\"\n",
    ] {
        let error = vms(text).expect_err(text);
        assert!(error.starts_with(PATH), "{text:?}: {error}");
        assert!(!error.contains('\n'), "{text:?}: {error}");
    }
    let name = vms("[lua.\"a-b\"]\nentry = \"m.lua\"\n").expect_err("invalid name");
    assert!(name.contains("a-b") && name.contains("lowercase"), "{name}");
    let key = vms("[lua.ui]\nentry = \"m.lua\"\nextra = 1\n").expect_err("unknown key");
    assert!(key.contains("line 3") && key.contains("extra"), "{key}");
}

// ---- the whole file as the VMs' `config`

/// `text` as TOML, converted the way the whole file is.
fn converted(text: &str) -> BTreeMap<String, ConfigValue> {
    let table = text.parse::<toml::Table>().expect("valid TOML");
    let ConfigValue::Table(whole) = to_config_value(&toml::Value::Table(table)) else {
        panic!("a table converts to a table");
    };
    whole
}

#[test]
fn every_toml_type_converts_to_a_config_value() {
    let whole = converted(
        "title = \"codekarl\"\nanswer = 42\npi = 3.5\nflag = true\nmixed = [1, \"two\", 3.0]\n\
         when = 2026-10-19T10:11:12Z\nday = 2026-10-19\nclock = 10:11:12\n\
         [nested]\nlevel = \"warn\"\n[nested.deeper]\nok = false\n[[items]]\nid = 1\n[[items]]\nid = 2\n",
    );
    assert_eq!(whole["title"], ConfigValue::String("codekarl".to_owned()));
    assert_eq!(whole["answer"], ConfigValue::Integer(42));
    assert_eq!(whole["pi"], ConfigValue::Float(3.5));
    assert_eq!(whole["flag"], ConfigValue::Bool(true));
    assert_eq!(
        whole["mixed"],
        ConfigValue::Array(vec![
            ConfigValue::Integer(1),
            ConfigValue::String("two".to_owned()),
            ConfigValue::Float(3.0),
        ])
    );
    assert_eq!(
        whole["when"],
        ConfigValue::String("2026-10-19T10:11:12Z".to_owned())
    );
    assert_eq!(whole["day"], ConfigValue::String("2026-10-19".to_owned()));
    assert_eq!(whole["clock"], ConfigValue::String("10:11:12".to_owned()));
    let ConfigValue::Table(nested) = &whole["nested"] else {
        panic!("nested is a table");
    };
    assert_eq!(nested["level"], ConfigValue::String("warn".to_owned()));
    assert_eq!(
        nested["deeper"],
        ConfigValue::Table([("ok".to_owned(), ConfigValue::Bool(false))].into())
    );
    assert_eq!(
        whole["items"],
        ConfigValue::Array(vec![
            ConfigValue::Table([("id".to_owned(), ConfigValue::Integer(1))].into()),
            ConfigValue::Table([("id".to_owned(), ConfigValue::Integer(2))].into()),
        ])
    );
}

#[test]
fn non_finite_floats_and_extreme_integers_survive_the_conversion() {
    let whole = converted("a = inf\nb = -inf\nc = 9223372036854775807\nd = -9223372036854775808\n");
    assert_eq!(whole["a"], ConfigValue::Float(f64::INFINITY));
    assert_eq!(whole["b"], ConfigValue::Float(f64::NEG_INFINITY));
    assert_eq!(whole["c"], ConfigValue::Integer(i64::MAX));
    assert_eq!(whole["d"], ConfigValue::Integer(i64::MIN));
    let nan = converted("n = nan\n");
    assert!(matches!(nan["n"], ConfigValue::Float(number) if number.is_nan()));
}

#[test]
fn the_loaded_whole_file_holds_the_log_runtime_and_lua_tables_as_written() {
    let config = parse_config(
        "[log]\nlevel = \"warn\"\n[runtime]\nstop_timeout = 0.5\n[lua.ui]\nentry = \"m.lua\"\n",
    )
    .expect("valid");
    let ConfigValue::Table(whole) = &config.whole else {
        panic!("the whole file is a table: {:?}", config.whole);
    };
    assert_eq!(
        whole.keys().map(String::as_str).collect::<Vec<_>>(),
        ["log", "lua", "runtime"]
    );
    let ConfigValue::Table(runtime) = &whole["runtime"] else {
        panic!("runtime is a table");
    };
    assert_eq!(runtime["stop_timeout"], ConfigValue::Float(0.5));
    let ConfigValue::Table(lua) = &whole["lua"] else {
        panic!("lua is a table");
    };
    let ConfigValue::Table(ui) = &lua["ui"] else {
        panic!("lua.ui is a table");
    };
    assert_eq!(
        ui["entry"],
        ConfigValue::String("m.lua".to_owned()),
        "as written, not resolved"
    );
    assert_eq!(
        Config::default().whole,
        ConfigValue::Table(BTreeMap::new()),
        "the built-in defaults are an empty table"
    );
    assert_eq!(
        parse_config("").expect("empty").whole,
        Config::default().whole
    );
}
