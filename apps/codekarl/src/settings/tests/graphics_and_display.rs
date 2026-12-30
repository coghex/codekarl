use super::*;

#[test]
fn window_mode_is_checked_queued_persisted_and_reset_with_graphics_defaults() {
    let rig = LiveRig::new(
        "[window]\nwidth = 1600\nheight = 900\n",
        Some(ck_window::ScreenSnapshot {
            backing: 1.0,
            screen_points: (1920, 1200),
            visible_points: (1920, 1080),
        }),
        false,
    );
    {
        let _start = rig.run(
            "window.open{title='mode test', width=1280, height=800, clear={0,0,0}, resizable=true}\nlocal w, h = settings.resize(1600, 900)\nassert(w == 1600 and h == 900)\nsettings.set('window.mode', 'fullscreen')\nlocal g = settings.graphics()\nassert(g.mode == 'fullscreen' and g.width == 1600 and g.height == 900)",
        );
    }
    let first = rig.requests.reader().take();
    assert!(first.open.is_some());
    assert_eq!(first.resize, Some((1600, 900)));
    let layout = first.mode.expect("fullscreen request");
    assert_eq!(layout.mode, WindowMode::Fullscreen);
    assert_eq!(
        layout.picture,
        ck_window::ModeRect {
            x: 0,
            y: 60,
            width: 1920,
            height: 1080
        }
    );
    assert_eq!(layout.pixels, (1600, 900));
    assert_eq!(layout.resolution_kept, (1600, 900));
    let written: toml::Value =
        toml::from_str(&fs::read_to_string(&rig.settings_path).expect("mode persists"))
            .expect("settings TOML parses");
    assert_eq!(written["window"]["mode"].as_str(), Some("fullscreen"));

    {
        let _invalid = rig.run(
            "local ok, message = pcall(function() settings.set('window.mode', 'exclusive') end)\nassert(not ok and string.find(tostring(message), 'exclusive', 1, true))\nassert(settings.graphics().mode == 'fullscreen')",
        );
    }
    assert!(rig.requests.reader().take().mode.is_none());

    {
        let _borderless = rig.run("settings.set('window.mode', 'windowed_fullscreen')");
    }
    let borderless = rig.requests.reader().take();
    let layout = borderless.mode.expect("windowed fullscreen request");
    assert_eq!(layout.mode, WindowMode::WindowedFullscreen);
    assert_eq!(layout.outer_points, (1920, 1200));
    assert_eq!(layout.pixels, (1920, 1200));
    assert_eq!(layout.resolution_kept, (1600, 900));
    assert_eq!(borderless.resize, None, "a mode change does not resize");
    let written: toml::Value =
        toml::from_str(&fs::read_to_string(&rig.settings_path).expect("mode persists"))
            .expect("settings TOML parses");
    assert_eq!(written["window"]["width"].as_integer(), Some(1600));
    assert_eq!(written["window"]["height"].as_integer(), Some(900));
    assert_eq!(
        written["window"]["mode"].as_str(),
        Some("windowed_fullscreen")
    );

    {
        let _reset =
            rig.run("settings.reset('graphics')\nassert(settings.graphics().mode == 'windowed')");
    }
    let reset = rig.requests.reader().take();
    assert_eq!(reset.resize, Some((1600, 900)));
    assert_eq!(
        reset.mode.expect("default mode request").mode,
        WindowMode::Windowed
    );
    let reset_text = fs::read_to_string(&rig.settings_path).expect("reset persists");
    let reset_settings: toml::Value = toml::from_str(&reset_text).expect("settings TOML parses");
    assert!(reset_settings.get("window").is_none(), "{reset_text}");
    let second = crate::config::load(&rig.config_path).expect("restart uses config default");
    assert_eq!(second.graphics.mode, WindowMode::Windowed);
    assert!(second.settings_warnings.is_empty());
}

#[test]
fn settings_resize_clamps_above_maximum_through_the_lua_call() {
    let rig = LiveRig::new(
        "",
        Some(ck_window::ScreenSnapshot {
            backing: 1.0,
            screen_points: (20_000, 12_000),
            visible_points: (20_000, 12_000),
        }),
        false,
    );
    {
        let _inside = rig.run(
            "window.open{title='settings test', width=1280, height=800, clear={0,0,0}, resizable=true}\nlocal width, height = settings.resize(1400, 850)\nassert(width == 1400 and height == 850)",
        );
    }
    assert_eq!(rig.requests.reader().take().resize, Some((1400, 850)));
    {
        let _above = rig.run(
            "local width, height = settings.resize(20000, 12000)\nassert(width == 16384 and height == 12000)",
        );
    }
    assert_eq!(rig.requests.reader().take().resize, Some((16_384, 12_000)));
    let written: toml::Value =
        toml::from_str(&fs::read_to_string(&rig.settings_path).expect("resize writes settings"))
            .expect("settings TOML parses");
    assert_eq!(written["window"]["width"].as_integer(), Some(16_384));
    assert_eq!(written["window"]["height"].as_integer(), Some(12_000));
}

#[test]
fn mode_round_trips_preserve_resolution_on_small_and_over_limit_screens() {
    for (screen_points, requested, expected_kept, expected_used) in [
        ((1024, 768), (1920, 1200), (1280, 800), (1024, 768)),
        (
            (20_000, 12_000),
            (20_000, 12_000),
            (16_384, 12_000),
            (16_384, 12_000),
        ),
    ] {
        let rig = LiveRig::new(
            "",
            Some(ck_window::ScreenSnapshot {
                backing: 1.0,
                screen_points,
                visible_points: screen_points,
            }),
            false,
        );
        let start = format!(
            "window.open{{title='mode clamp', width=1280, height=800, clear={{0,0,0}}, resizable=true}}\nlocal w, h = settings.resize({}, {})\nassert(w == {} and h == {}){}",
            requested.0,
            requested.1,
            expected_used.0,
            expected_used.1,
            if screen_points == (1024, 768) {
                "\nlocal low_w, low_h = settings.resize(900, 600)\nassert(low_w == 1024 and low_h == 768)"
            } else {
                ""
            }
        );
        let _start = rig.run(&start);
        let changes = rig.requests.reader().take();
        assert_eq!(changes.resize, Some(expected_used));
        assert_eq!(
            changes.resize_pixels,
            Some(ck_window::PixelSize {
                width: expected_kept.0,
                height: expected_kept.1,
            })
        );
        let written: toml::Value = toml::from_str(
            &fs::read_to_string(&rig.settings_path).expect("resize persists the kept size"),
        )
        .expect("settings TOML parses");
        assert_eq!(
            written["window"]["width"].as_integer(),
            Some(i64::from(expected_kept.0))
        );
        assert_eq!(
            written["window"]["height"].as_integer(),
            Some(i64::from(expected_kept.1))
        );

        for (name, mode) in [
            ("windowed_fullscreen", WindowMode::WindowedFullscreen),
            ("windowed", WindowMode::Windowed),
            ("fullscreen", WindowMode::Fullscreen),
        ] {
            let script = format!(
                "settings.set('window.mode', '{name}')\nlocal g = settings.graphics()\nassert(g.width == {} and g.height == {} and g.mode == '{name}')",
                expected_kept.0, expected_kept.1
            );
            let _mode = rig.run(&script);
            let changes = rig.requests.reader().take();
            let layout = changes.mode.expect("mode change is queued");
            assert_eq!(layout.mode, mode);
            assert_eq!(layout.resolution_kept, expected_kept);
            assert_eq!(layout.pixels, expected_used);
            if mode == WindowMode::WindowedFullscreen {
                assert_eq!(layout.outer_points, screen_points);
            }
            assert_eq!(changes.resize, None, "changing a mode never resizes");
            let written: toml::Value =
                toml::from_str(&fs::read_to_string(&rig.settings_path).expect("mode persists"))
                    .expect("settings TOML parses");
            assert_eq!(
                written["window"]["width"].as_integer(),
                Some(i64::from(expected_kept.0))
            );
            assert_eq!(
                written["window"]["height"].as_integer(),
                Some(i64::from(expected_kept.1))
            );
        }
        let second = crate::config::load(&rig.config_path).expect("second start");
        assert!(second.settings_warnings.is_empty());
        assert_eq!(second.graphics.mode, WindowMode::Fullscreen);
        assert_eq!(
            (second.graphics.width, second.graphics.height),
            expected_kept
        );
        assert_eq!(
            WindowMode::Fullscreen
                .layout(screen_points, screen_points, expected_kept)
                .pixels,
            expected_used
        );
    }
}

#[test]
fn fullscreen_resize_uses_the_screen_pixels_while_windowed_uses_visible_pixels() {
    for (mode_setting, mode, expected) in [
        ("", WindowMode::Windowed, (1920, 1080)),
        (
            "settings.set('window.mode', 'fullscreen')\n",
            WindowMode::Fullscreen,
            (1920, 1200),
        ),
    ] {
        let rig = LiveRig::new(
            "",
            Some(ck_window::ScreenSnapshot {
                backing: 1.0,
                screen_points: (1920, 1200),
                visible_points: (1920, 1080),
            }),
            false,
        );
        let _run = rig.run(&format!(
            "window.open{{title='mode-aware resize', width=1280, height=800, clear={{0,0,0}}, resizable=true}}\n{mode_setting}local width, height = settings.resize(1920, 1200)\nassert(width == {} and height == {})\nlocal g = settings.graphics()\nassert(g.width == {} and g.height == {})",
            expected.0, expected.1, expected.0, expected.1
        ));

        let changes = rig.requests.reader().take();
        assert_eq!(changes.resize, Some(expected), "{mode:?}");
        assert_eq!(
            changes.resize_pixels,
            Some(ck_window::PixelSize {
                width: expected.0,
                height: expected.1,
            }),
            "{mode:?}"
        );
        if mode == WindowMode::Fullscreen {
            assert_eq!(changes.mode.expect("fullscreen mode request").mode, mode);
        }
        let written: toml::Value =
            toml::from_str(&fs::read_to_string(&rig.settings_path).expect("resize persists"))
                .expect("settings TOML parses");
        assert_eq!(
            written["window"]["width"].as_integer(),
            Some(i64::from(expected.0))
        );
        assert_eq!(
            written["window"]["height"].as_integer(),
            Some(i64::from(expected.1))
        );
    }
}

#[test]
fn headless_settings_resize_is_kept_and_counted_without_a_backend() {
    let rig = LiveRig::new("", None, true);
    {
        let _headless = rig.run(
            "window.open{title='settings test', width=1280, height=800, clear={0,0,0}, resizable=true}\nlocal width, height = settings.resize(20000, 1200)\nassert(width == 16384 and height == 1200)",
        );
    }
    let changes = rig.requests.reader().take();
    assert!(changes.open.is_some());
    assert_eq!(changes.resize, Some((16_384, 1_200)));
    assert_eq!(
        rig.headless.as_ref().and_then(|notes| notes.final_count()),
        Some("1 further window request(s) ignored: headless run".to_owned())
    );
    let second = crate::config::load(&rig.config_path).expect("second headless start");
    assert!(second.settings_warnings.is_empty());
    assert_eq!(
        (second.graphics.width, second.graphics.height),
        (16_384, 1_200)
    );
}

#[test]
fn settings_scale_set_and_graphics_reset_update_the_live_bridge() {
    for (config_text, wanted) in [("[ui]\nscale = 2.0\n", [4, 3, 4]), ("", [4, 3, 4])] {
        let rig = LiveRig::new(
            config_text,
            Some(ck_window::ScreenSnapshot {
                backing: 2.0,
                screen_points: (1280, 800),
                visible_points: (1280, 800),
            }),
            false,
        );
        let _sink = rig.attach_scale_bridge((2560, 1600));
        let control_before = format!("{:?}", rig.update_control);
        let observed: Arc<Mutex<Vec<Option<u32>>>> = Arc::default();
        let observe: HostFunction = {
            let observed = Arc::clone(&observed);
            let bridge = Arc::clone(&rig.bridge);
            Arc::new(move |_| {
                observed
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(bridge.ui_scale(ck_window::PixelSize {
                        width: 2560,
                        height: 1600,
                    }));
                Ok(Vec::new())
            })
        };
        {
            let _harness = crate::testing::Harness::new(
                "window.open{title='scale settings', width=640, height=400, clear={0,0,0}, resizable=true}\nwindow.observe()\nsettings.set('ui.scale', 1.5)\nwindow.observe()\nsettings.reset('graphics')\nwindow.observe()",
                crate::testing::Extras {
                    functions: vec![("observe", observe)],
                    extensions: vec![rig.runtime.extension()],
                    requests: Some(rig.requests.clone()),
                    notifier: Some(Arc::clone(&rig.notifier)),
                    bridge: Some(Arc::clone(&rig.bridge)),
                    screen: Some(Arc::clone(&rig.screen)),
                    ui_scale_limit_k: rig.config.ui_scale_limit_k,
                    ..Default::default()
                },
            );
        }
        assert_eq!(*observed.lock().unwrap(), wanted.map(Some));
        assert_ne!(format!("{:?}", rig.update_control), control_before);
    }
}

#[test]
fn settings_set_to_an_unreachable_scale_keeps_the_visible_layout() {
    let rig = LiveRig::new(
        "",
        Some(ck_window::ScreenSnapshot {
            backing: 1.0,
            screen_points: (1280, 800),
            visible_points: (1280, 800),
        }),
        false,
    );
    let sink = rig.attach_scale_bridge((1280, 800));
    let generation = rig.bridge.metrics_generation();
    {
        let _harness = rig.run_with_bridge(
            "window.open{title='small settings scale', width=1280, height=800, clear={0,0,0}, resizable=true}\nrender.set_hit('probe', {{x=0,y=0,width=20,height=20}})\nsettings.set('ui.scale', 2)",
        );
    }
    assert_eq!(rig.bridge.metrics_generation(), generation);
    assert!(rig.bridge.hit_regions().is_some());
    assert_eq!(
        *sink.0.lock().unwrap(),
        2,
        "only attach and hit layout publish"
    );
    assert_eq!(
        rig.bridge.ui_scale(ck_window::PixelSize {
            width: 1280,
            height: 800
        }),
        Some(2)
    );
}

#[test]
fn vsync_is_set_persisted_validated_and_reset_with_the_graphics_tab() {
    let rig = LiveRig::with_saved_settings(
        "[frame]\nvsync = true\nfps_limit = 120\n",
        Some("[frame]\nvsync = false\n"),
        Some(ck_window::ScreenSnapshot {
            backing: 1.0,
            screen_points: (2560, 1600),
            visible_points: (2560, 1600),
        }),
        false,
    );
    assert!(
        !rig.relay.vsync(),
        "the live runtime primes its relay from the effective configured setting"
    );
    {
        let _harness = rig.run(
            "window.open{title='vsync', width=1280, height=800, clear={0,0,0}, resizable=true}\nassert(settings.graphics().vsync == false)\nsettings.set('frame.vsync', true)\nsettings.set('frame.fps_limit', 60)\nassert(settings.graphics().vsync == true)",
        );
    }
    assert!(rig.relay.vsync(), "a valid set reaches the presenter relay");
    let read = || -> toml::Value {
        toml::from_str(&fs::read_to_string(&rig.settings_path).expect("settings file"))
            .expect("settings TOML parses")
    };
    assert_eq!(read()["frame"]["vsync"].as_bool(), Some(true));
    assert_eq!(read()["frame"]["fps_limit"].as_integer(), Some(60));
    let reloaded = crate::config::load(&rig.config_path).expect("reload persisted settings");
    assert!(reloaded.graphics.vsync, "the saved value loads back");
    assert_eq!(reloaded.graphics.fps_limit, Some(60));
    let text = fs::read_to_string(&rig.settings_path).expect("settings file");
    assert_eq!(text.matches("[frame]").count(), 1);
    let before = fs::read_to_string(&rig.settings_path).expect("settings file");
    {
        let _harness = rig.run(
            "for _, bad in ipairs({'off', 0, 1}) do local ok, message = pcall(function() settings.set('frame.vsync', bad) end); assert(not ok and string.find(tostring(message), 'frame.vsync', 1, true)) end",
        );
    }
    assert!(
        rig.relay.vsync(),
        "refused values do not change relay state"
    );
    assert_eq!(fs::read_to_string(&rig.settings_path).unwrap(), before);
    let reset = LiveRig::with_saved_settings(
        "[frame]\nvsync = true\nfps_limit = 120\n",
        Some("[frame]\nvsync = false\n"),
        Some(ck_window::ScreenSnapshot {
            backing: 1.0,
            screen_points: (2560, 1600),
            visible_points: (2560, 1600),
        }),
        false,
    );
    {
        let _harness = reset.run(
            "window.open{title='vsync reset', width=1280, height=800, clear={0,0,0}, resizable=true}\nsettings.set('frame.vsync', false)\nsettings.set('frame.fps_limit', 60)\nsettings.reset('graphics')\nassert(settings.graphics().vsync == true)",
        );
    }
    assert!(
        reset.relay.vsync(),
        "graphics reset reapplies the configured value"
    );
    let written = fs::read_to_string(&reset.settings_path).expect("settings file");
    assert!(
        !written.contains("[frame]"),
        "reset removes both frame overrides"
    );
}

#[test]
fn the_frame_rate_limit_is_set_kept_reset_and_given_to_the_presenter_at_once() {
    // Limits of 30 and 60 only, and nothing is drawn: the relay stands for the render thread.
    let rig = LiveRig::new(
        "[frame]\nfps_limit = 120\n",
        Some(ck_window::ScreenSnapshot {
            backing: 1.0,
            screen_points: (2560, 1600),
            visible_points: (2560, 1600),
        }),
        false,
    );
    let read = || -> toml::Value {
        toml::from_str(&fs::read_to_string(&rig.settings_path).expect("settings file"))
            .expect("settings TOML parses")
    };
    assert_eq!(
        rig.relay.frame_limit(),
        Some(120),
        "the configured limit is in force first"
    );
    {
        let _harness = rig.run(
            "window.open{title='frame rate', width=1280, height=800, clear={0,0,0}, resizable=true}\nassert(settings.graphics().fps_limit == 120)\nsettings.set('frame.fps_limit', 30)\nassert(settings.graphics().fps_limit == 30)",
        );
    }
    assert_eq!(rig.relay.frame_limit(), Some(30), "a set acts at once");
    assert_eq!(read()["frame"]["fps_limit"].as_integer(), Some(30));
    {
        let _harness = rig.run("settings.set('frame.fps_limit', 60)");
    }
    assert_eq!(rig.relay.frame_limit(), Some(60));
    assert_eq!(read()["frame"]["fps_limit"].as_integer(), Some(60));
    {
        let _harness = rig.run(
            "settings.set('frame.fps_limit', 'none')\nassert(settings.graphics().fps_limit == nil)",
        );
    }
    assert_eq!(rig.relay.frame_limit(), None);
    assert_eq!(
        read()["frame"]["fps_limit"].as_str(),
        Some("none"),
        "a kept none is written, since the configuration says 120"
    );
    let before = fs::read_to_string(&rig.settings_path).expect("settings file");
    {
        let _harness = rig.run(
            "for _, bad in ipairs({29, 241, 30.5, 'fast', true, 0}) do\n  local ok, message = pcall(function() settings.set('frame.fps_limit', bad) end)\n  assert(not ok and string.find(tostring(message), 'frame.fps_limit', 1, true), tostring(bad))\nend",
        );
    }
    assert_eq!(
        rig.relay.frame_limit(),
        None,
        "a refused value changes nothing"
    );
    assert_eq!(fs::read_to_string(&rig.settings_path).unwrap(), before);
    // The graphics reset (it needs its own run: a run opens its window once).
    let reset = LiveRig::new(
        "[frame]\nfps_limit = 120\n",
        Some(ck_window::ScreenSnapshot {
            backing: 1.0,
            screen_points: (2560, 1600),
            visible_points: (2560, 1600),
        }),
        false,
    );
    {
        let _harness = reset.run(
            "window.open{title='frame rate', width=1280, height=800, clear={0,0,0}, resizable=true}\nsettings.set('frame.fps_limit', 60)\nassert(settings.graphics().fps_limit == 60)\nsettings.reset('graphics')\nassert(settings.graphics().fps_limit == 120)",
        );
    }
    assert_eq!(
        reset.relay.frame_limit(),
        Some(120),
        "the graphics reset puts the configured limit back"
    );
    let written: toml::Value =
        toml::from_str(&fs::read_to_string(&reset.settings_path).expect("settings file"))
            .expect("settings TOML parses");
    assert!(
        written.get("frame").is_none(),
        "and takes the key out of the settings file"
    );
}

#[test]
fn graphics_reset_without_a_resizable_open_keeps_all_overrides() {
    let rig = LiveRig::new("[ui]\nscale = 2.0\n", None, false);
    {
        let _harness = rig.run(
            "settings.set('ui.scale', 1.5)\nlocal before = settings.graphics()\nlocal ok, message = pcall(function() settings.reset('graphics') end)\nassert(not ok and string.find(tostring(message), 'window.resize', 1, true))\nlocal after = settings.graphics()\nassert(before.scale == 1.5 and after.scale == 1.5)",
        );
    }
    let text = fs::read_to_string(&rig.settings_path).expect("the scale override was written");
    let written: toml::Value = toml::from_str(&text).expect("settings TOML parses");
    assert_eq!(written["ui"]["scale"].as_float(), Some(1.5));
    assert_eq!(rig.requests.reader().take().resize, None);
}
