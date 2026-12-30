use super::*;

pub(super) fn assert_both_backend_fixture_vms(
    child: &str,
    windowed: &str,
    vulkan: &str,
    test_name: &str,
) {
    for (selected, other) in [(windowed, vulkan), (vulkan, windowed)] {
        let markers = crate::testing::Dir::new();
        let output = crate::boundary::supervisor::output_guarded(
            Command::new(std::env::current_exe().expect("the current test binary"))
                .args(["--exact", test_name, "--nocapture"])
                .env(child, "1")
                .env(selected, &markers.0)
                .env_remove(other),
        )
        .expect("the isolated real-VM fixture test");
        assert!(
            output.status.success(),
            "the real-VM fixture test with {selected} failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_fixture_vm_markers(&markers.0, selected);
    }
}

fn assert_fixture_vm_markers(markers: &std::path::Path, backend: &str) {
    for (marker, message) in [
        (
            "frame-ready",
            "fixture body must observe its first frame before the driver acts",
        ),
        (
            "scroll-frame-observed",
            "fixture body must observe a frame after the map-owned scroll",
        ),
        (
            "place-ready",
            "Lua must write place-ready to the worker marker directory",
        ),
        (
            "fixture-frame-pointer-events",
            "fixture body must receive pointer events in frame_update",
        ),
        (
            "help-ready",
            "pointer events must reach the fixture button callback",
        ),
    ] {
        assert!(markers.join(marker).is_file(), "the {backend} {message}");
    }
}

pub(super) fn run_map_selection_fixture_vm(markers: &std::path::Path) {
    let mut rig = Rig::new_fixture_body(map_selection_fixture::body());
    open_map_selection_fixture(&mut rig, markers);
    verify_map_owned_scroll(&mut rig, markers);
    select_fixture_place(&mut rig, markers);
    verify_map_marker_drag(&mut rig, markers);
    open_and_raise_fixture_windows(&mut rig, markers);
    move_fixture_place_window(&mut rig, markers);
    close_fixture_windows(&mut rig, markers);
    assert!(
        rig.control_receiver
            .try_iter()
            .all(|message| !matches!(message, crate::game::core::Message::MarkUnsaved)),
        "map scrolling and window open, raise, move, and close are navigation"
    );
    drop(rig);
    std::fs::remove_file(markers.join("drag-verified")).unwrap();
    let mut control = Rig::new_fixture_body(map_selection_fixture::body());
    open_map_selection_fixture(&mut control, markers);
    select_fixture_place(&mut control, markers);
    // The wider minimum panel covers the marker; close it before the second map click.
    control
        .link
        .post(UiEvent::CloseRequested {
            source: CloseSource::Key,
        })
        .unwrap();
    assert!(matches!(answer(&mut control.link).answer, Answer::Decline));
    control.deliver_fixture_frame();
    std::fs::write(markers.join("map-marker-drag-injected"), "x").unwrap();
    let x = f64::from(control.map_pointer.x) / 256.0;
    let y = f64::from(control.map_pointer.y) / 256.0;
    let before = crate::map_app::lock(&control.map).selection().unwrap().seq;
    control.feed(&[down(x, y)]);
    control.feed(&[up(x, y), PointerEvent::Move(points(10.0, 10.0))]);
    assert_eq!(
        crate::map_app::lock(&control.map).selection().unwrap().seq,
        before + 1,
        "the release selected before the barrier frame"
    );
    control.deliver_fixture_frame();
    assert!(
        !markers.join("drag-verified").exists(),
        "selection remains pending at the barrier frame"
    );
    control.sequence += 1;
    control.link.post(update(control.sequence)).unwrap();
    let result = answer(&mut control.link).answer;
    assert!(
        matches!(result, Answer::Failed { .. }),
        "late selection must fail: {result:?}"
    );
    assert!(!markers.join("drag-verified").exists());
}

#[test]
fn real_map_hover_in_main_lua_resolves_the_shared_location_class() {
    let text_field = |table: &ConfigValue, name: &str| match field(table, name) {
        ConfigValue::String(value) => value.clone(),
        other => panic!("{name}: expected a string, got {other:?}"),
    };
    let main = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ui/main.lua"),
    )
    .expect("the shipped UI entry point");
    let fixture = r#"
local classes = require("lib.classes")
classes.set_revision(0)
game.places = function()
  return {{id = "fixture-town", name = "Fixture Town", kind = "town", size = 1}}
end
game.place = function(id, revision)
  if id ~= "fixture-town" or revision ~= 0 then return nil end
  return {id = id, workers = 412, dependents = 0, pops = {},
    land = {usable = {}, land = {}, sea = 0},
    last_month = {closed = true, produced = {}, used_by_pops = {}, lost = {}}}
end
local tooltip = require("lib.tooltip")
local map_hover = tooltip.map_hover
tooltip.map_hover = function(hover, source)
  if hover ~= nil then
    local content = tooltip.content(source.class, source.args)
    local spans = {}
    for _, span in ipairs(content[1]) do
      spans[#spans + 1] = type(span) == "table" and span.text or span
    end
    window.record({id = hover.id, class = source.class, title = content.title,
      population = table.concat(spans)})
  end
  map_hover(hover, source)
end
"#;
    let mut rig = Rig::new_fixture_body(&format!("{main}\n{fixture}"));
    rig.opened();
    rig.feed(&[PointerEvent::Move(rig.map_pointer)]);
    for _ in 0..24 {
        rig.deliver_fixture_frame();
    }

    let observed = rig
        .tables
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|table| text_field(table, "id") == "fixture-town")
        .cloned()
        .expect("the real map controller delivered its marker hover to main.lua");
    assert_eq!(text_field(&observed, "class"), "location");
    assert_eq!(text_field(&observed, "title"), "Fixture Town");
    assert_eq!(text_field(&observed, "population"), "population 412");
    assert!(
        rig.control_receiver
            .try_iter()
            .all(|message| !matches!(message, crate::game::core::Message::MarkUnsaved)),
        "map hover and its tooltip are navigation"
    );
}

#[test]
fn the_real_map_population_tooltip_locks_and_opens_its_nested_tooltip() {
    let main = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ui/main.lua"),
    )
    .expect("the shipped UI entry point");
    let fixture = r#"
local classes = require("lib.classes")
classes.set_revision(0)
game.places = function()
  return {{id = "fixture-town", name = "Fixture Town", kind = "town", size = 1}}
end
game.place = function(id, revision)
  if id ~= "fixture-town" or revision ~= 0 then return nil end
  return {id = id, workers = 412, dependents = 0, pops = {},
    land = {usable = {}, land = {}, sea = 0},
    last_month = {closed = true, produced = {}, used_by_pops = {}, lost = {}}}
end
local tooltip = require("lib.tooltip")
local content = tooltip.content
tooltip.content = function(class, args)
  window.record({tooltip_class = class})
  return content(class, args)
end
"#;
    let mut rig = Rig::new_fixture_body(&format!("{main}\n{fixture}"));
    rig.opened();
    rig.feed(&[PointerEvent::Move(rig.map_pointer)]);

    // Timer locking takes the open delay plus the configured one-second lock. This also drives the real render extension,
    // rather than a test double, through the span hit keys that crashed in the owner's run.
    for _ in 0..100 {
        rig.deliver_fixture_frame();
    }
    let hits = rig
        .harness
        .bridge
        .hit_regions()
        .expect("published hit regions");
    let span_keys: Vec<_> = hits
        .regions()
        .iter()
        .filter(|region| region.key().starts_with("tooltip_span_"))
        .map(|region| region.key().to_owned())
        .collect();
    assert!(
        span_keys.len() >= 2,
        "the locked location tooltip publishes its glossary and population spans: {span_keys:?}"
    );

    // The first visible line is `population` plus its linked number. The second span is the number's population link.
    let population_number = span_keys[1].clone();
    let target = pointer_inside_hit_key(&rig, &population_number);
    rig.feed(&[PointerEvent::Move(target)]);
    for _ in 0..100 {
        rig.deliver_fixture_frame();
    }

    let classes: Vec<_> = rig
        .tables
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter_map(|table| match field(table, "tooltip_class") {
            ConfigValue::String(class) => Some(class.clone()),
            _ => None,
        })
        .collect();
    assert!(
        classes.contains(&"population".to_owned()),
        "the real population span opens its nested tooltip: {classes:?}"
    );
    let panel_keys: Vec<_> = rig
        .harness
        .bridge
        .hit_regions()
        .expect("published hit regions")
        .regions()
        .iter()
        .filter(|region| region.key().starts_with("tooltip_panel_"))
        .map(|region| region.key().to_owned())
        .collect();
    assert!(
        panel_keys.len() >= 2,
        "the root and nested tooltip panels coexist: {panel_keys:?}"
    );

    let published = rig.sink.count();
    for _ in 0..10 {
        rig.deliver_fixture_frame();
    }
    assert_eq!(
        rig.sink.count(),
        published,
        "ten unchanged updates with the locked nested tooltip open publish no snapshots"
    );

    // Match the loop's teardown boundary: the bridge is detached while the resource service and
    // writer slot still exist, then an already-posted update runs with the locked tooltip open.
    // The accepted tree refuses tooltip.update's raise_groups here and reports the close as failed.
    rig.harness.bridge.detach();
    rig.deliver_fixture_frame();
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one real-input witness follows label opening, overlap routing, and the underlying speed-control click"
)]
fn a_speed_label_has_no_hit_and_the_real_hit_route_delivers_the_underlying_press() {
    let main = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ui/main.lua"),
    )
    .expect("the shipped UI entry point");
    let fixture = r#"
local panel = require("lib.panel")
local panel_new = panel.new
panel.new = function(spec)
  local value = panel_new(spec)
  if spec.kind == "tooltip" then
    window.record({tooltip_panel = true, x = value.x, y = value.y,
      width = value.width, height = value.height})
  end
  return value
end
local control = game.control
game.control = function(name)
  window.record({control = name})
  return control(name)
end
"#;
    let mut rig = Rig::new_fixture_body(&format!("{fixture}\n{main}"));
    rig.opened();
    rig.deliver_game_time(&crate::readout_tests::snapshot(0, 1, None));
    for _ in 0..4 {
        rig.deliver_fixture_frame();
    }

    let speed_one = (0..400)
        .flat_map(|y| (0..400).map(move |x| (x, y)))
        .find(|(x, y)| rig.key_at(f64::from(*x), f64::from(*y)).as_deref() == Some("speed_1"))
        .expect("the real time bar publishes speed 1's control region");
    let speed_one_point = points(f64::from(speed_one.0) + 0.25, f64::from(speed_one.1) + 0.25);
    rig.feed(&[PointerEvent::Move(speed_one_point)]);
    for _ in 0..40 {
        rig.deliver_fixture_frame();
    }
    let label = rig
        .tables
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .rev()
        .find(|table| match table {
            ConfigValue::Table(fields) => {
                fields.get("tooltip_panel") == Some(&ConfigValue::Bool(true))
            }
            _ => false,
        })
        .cloned()
        .expect("the speed label's panel is visible in the real scene");
    let number = |name: &str| match field(&label, name) {
        ConfigValue::Integer(value) => {
            f64::from(i32::try_from(*value).expect("fixture UI coordinates fit i32"))
        }
        ConfigValue::Float(value) => *value,
        other => panic!("{name} is numeric: {other:?}"),
    };
    let (left, top, right, bottom) = (
        number("x"),
        number("y"),
        number("x") + number("width"),
        number("y") + number("height"),
    );
    let overlap = (0..400)
        .flat_map(|y| (0..400).map(move |x| (x, y)))
        .map(|(x, y)| (f64::from(x) + 0.25, f64::from(y) + 0.25))
        .find(|(x, y)| {
            *x >= left
                && *x < right
                && *y >= top
                && *y < bottom
                && rig.key_at(*x, *y).as_deref() == Some("speed_2")
        })
        .expect("the label rectangle overlaps speed 2's real control hit region");
    let hit_regions = rig.harness.bridge.hit_regions().expect("real hit regions");
    assert!(
        !hit_regions
            .regions()
            .iter()
            .any(|region| region.key().starts_with("tooltip_panel_")),
        "a label publishes no panel hit key"
    );

    // Move out of speed 1 and click at a point covered by its visible label and speed 2.
    // The real hit router, not this fixture, chooses the widget for the press.
    let click_point = points(overlap.0, overlap.1);
    rig.feed(&[PointerEvent::Move(click_point)]);
    rig.deliver_fixture_frame();
    rig.feed(&[
        PointerEvent::Down(click_point),
        PointerEvent::Up(click_point),
    ]);
    rig.deliver_fixture_frame();
    let controls: Vec<_> = rig
        .tables
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter_map(|table| match table {
            ConfigValue::Table(fields) => match fields.get("control") {
                Some(ConfigValue::String(name)) => Some(name.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(controls, ["time_speed_2"]);
}

#[test]
fn a_speed_label_draws_its_one_line_in_the_tooltip_text_colour_with_no_number_colour() {
    let main = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ui/main.lua"),
    )
    .expect("the shipped UI entry point");
    let fixture = r#"
local text = require("lib.text")
local theme = require("lib.theme")
local set = text.set
text.set = function(line, value)
  set(line, value)
  if line.font_name == "small" then
    window.record({run = value, colour = line.colour, tooltip_text = theme.kind("tooltip").text,
      number = theme.colour("number"), over_limit = theme.colour("over_limit")})
  end
end
"#;
    let mut rig = Rig::new_fixture_body(&format!("{fixture}\n{main}"));
    rig.opened();
    rig.deliver_game_time(&crate::readout_tests::snapshot(0, 1, None));
    for _ in 0..4 {
        rig.deliver_fixture_frame();
    }
    let speed_three = (0..400)
        .flat_map(|y| (0..400).map(move |x| (x, y)))
        .find(|(x, y)| rig.key_at(f64::from(*x), f64::from(*y)).as_deref() == Some("speed_3"))
        .expect("the real time bar publishes speed 3's control region");
    let before = rig
        .tables
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .len();
    rig.feed(&[PointerEvent::Move(points(
        f64::from(speed_three.0) + 0.25,
        f64::from(speed_three.1) + 0.25,
    ))]);
    for _ in 0..40 {
        rig.deliver_fixture_frame();
    }
    let tables = rig.tables.lock().unwrap_or_else(PoisonError::into_inner);
    let text_of = |table: &ConfigValue, name: &str| match field(table, name) {
        ConfigValue::String(value) => value.clone(),
        other => panic!("{name} is a string: {other:?}"),
    };
    let drawn: Vec<&ConfigValue> = tables[before..]
        .iter()
        .filter(|table| matches!(table, ConfigValue::Table(fields) if fields.contains_key("run")))
        .collect();
    assert!(
        drawn
            .iter()
            .any(|table| text_of(table, "run").contains("speed 3")),
        "the label's one line is drawn whole: {drawn:?}"
    );
    for table in drawn {
        // The colours are read from the theme in the same VM, not copied here.
        assert_ne!(
            text_of(table, "colour"),
            text_of(table, "number"),
            "no label run is in the number colour: {table:?}"
        );
        assert_ne!(
            text_of(table, "colour"),
            text_of(table, "over_limit"),
            "no label run is in the over-limit colour: {table:?}"
        );
        assert_eq!(
            text_of(table, "colour"),
            text_of(table, "tooltip_text"),
            "every label run is in the tooltip text colour: {table:?}"
        );
    }
}

#[test]
fn the_open_pause_label_reads_play_after_a_game_time_update() {
    let main = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ui/main.lua"),
    )
    .expect("the shipped UI entry point");
    let fixture = r#"
local tooltip = require("lib.tooltip")
local label = tooltip.label
tooltip.label = function(key, words)
  if words == "pause" or words == "play" then
    window.record({pause_key = key, label_words = words})
  end
  return label(key, words)
end
"#;
    let mut rig = Rig::new_fixture_body(&format!("{fixture}\n{main}"));
    rig.opened();
    rig.deliver_game_time(&crate::readout_tests::snapshot(0, 1, None));
    for _ in 0..3 {
        rig.deliver_fixture_frame();
    }
    let pause_key = rig
        .tables
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find_map(|table| match table {
            ConfigValue::Table(fields) => fields.get("pause_key").and_then(|value| match value {
                ConfigValue::String(key) => Some(key.clone()),
                _ => None,
            }),
            _ => None,
        })
        .unwrap_or_else(|| {
            panic!(
                "the pause button exposes its key to this observer: {:?}",
                rig.tables.lock().unwrap_or_else(PoisonError::into_inner)
            )
        });
    let pause_point = points(50.25, 20.25);
    assert_eq!(
        rig.key_at(50.25, 20.25).as_deref(),
        Some(pause_key.as_str()),
        "the time bar publishes the pause button's hit region"
    );
    rig.feed(&[PointerEvent::Move(pause_point)]);
    for _ in 0..40 {
        rig.deliver_fixture_frame();
    }
    rig.deliver_game_time(&crate::readout_tests::snapshot(
        0,
        1,
        Some(PauseReason::Load),
    ));
    assert!(
        rig.tables
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|table| matches!(table, ConfigValue::Table(fields)
            if fields.get("label_words") == Some(&ConfigValue::String("play".to_owned())))),
        "the real game_time callback updates the pause label to play"
    );
}

fn open_map_selection_fixture(rig: &mut Rig, markers: &std::path::Path) {
    rig.opened();
    assert!(
        rig.select_registered
            .load(std::sync::atomic::Ordering::SeqCst),
        "the fixture body registered its game_select callback"
    );
    rig.deliver_fixture_frame();
    assert!(
        markers.join("frame-ready").is_file(),
        "the exact map-selection body must observe its first frame before input"
    );
}

fn verify_map_owned_scroll(rig: &mut Rig, markers: &std::path::Path) {
    rig.feed(&[PointerEvent::Scroll {
        position: rig.map_pointer,
        amount: -256,
        unit: ScrollUnit::Lines,
    }]);
    std::fs::write(markers.join("scroll-injected"), "x")
        .expect("the timer poll marks its map-owned scroll for the next UI frame");
    rig.deliver_fixture_frame();
    assert!(
        markers.join("scroll-frame-observed").is_file(),
        "the exact map-selection body must observe a frame after the scroll stage"
    );
    assert!(
        !markers.join("fixture-frame-pointer-events").is_file(),
        "a map-owned scroll is not delivered as UI pointer events"
    );
}

fn select_fixture_place(rig: &mut Rig, markers: &std::path::Path) {
    // A map-owned click exercises game.on_select and runs the fixture's place-window callback in this UI VM.
    let map_pointer = (
        f64::from(rig.map_pointer.x) / 256.0,
        f64::from(rig.map_pointer.y) / 256.0,
    );
    rig.feed(&[down(map_pointer.0, map_pointer.1)]);
    rig.feed(&[up(map_pointer.0, map_pointer.1)]);
    assert!(
        crate::map_app::lock(&rig.map).selection().is_some(),
        "the fixture click must select its map marker before the link can deliver game_select"
    );
    rig.deliver_fixture_frame();
    // game_select uses its own latest-wins channel, so the first frame's answer intake posts it;
    // the next frame lets the real UI VM run the selection callback before the pointer witness.
    rig.deliver_fixture_frame();
    assert!(
        markers.join("frame-ready").is_file(),
        "the exact map-selection body must run a frame callback before accepting input"
    );
    assert!(
        markers.join("place-ready").is_file(),
        "a retained map click must deliver game_select to the fixture body"
    );
}

fn verify_map_marker_drag(rig: &mut Rig, markers: &std::path::Path) {
    // The window driver observes that dragging a map marker opened nothing before opening Help.
    std::fs::write(markers.join("map-marker-drag-injected"), "x")
        .expect("the map drag stage marker");
    rig.deliver_fixture_frame();
    assert!(
        !markers.join("drag-verified").exists(),
        "the marker alone cannot prove the drag completed"
    );
    let dragged = PointerPosition {
        x: rig.map_pointer.x + 20 * 256,
        y: rig.map_pointer.y + 10 * 256,
    };
    rig.feed(&[down(
        f64::from(rig.map_pointer.x) / 256.0,
        f64::from(rig.map_pointer.y) / 256.0,
    )]);
    rig.feed(&[PointerEvent::Move(dragged)]);
    rig.deliver_fixture_frame();
    assert!(
        !markers.join("drag-verified").exists(),
        "the drag move cannot prove release was handled"
    );
    rig.feed(&[up(
        f64::from(dragged.x) / 256.0,
        f64::from(dragged.y) / 256.0,
    )]);
    rig.deliver_fixture_frame();
    assert!(
        !markers.join("drag-verified").exists(),
        "the fixture needs the post-release barrier"
    );
    rig.feed(&[PointerEvent::Move(points(10.0, 10.0))]);
    rig.deliver_fixture_frame();
    assert!(
        !markers.join("drag-verified").exists(),
        "the barrier frame precedes selection delivery"
    );
    rig.deliver_fixture_frame();
    assert!(
        markers.join("drag-verified").is_file(),
        "the exact body must verify a map drag leaves the selected place window alone"
    );
}

fn open_and_raise_fixture_windows(rig: &mut Rig, markers: &std::path::Path) {
    // A separate UI-owned click reaches the same body's own frame callback with pointer events.
    rig.feed(&[down(20.0, 20.0), up(20.0, 20.0)]);
    rig.deliver_fixture_frame();
    assert!(
        markers.join("fixture-frame-pointer-events").is_file(),
        "the exact map-selection body must run a pointer-bearing frame_update"
    );
    assert!(
        markers.join("help-ready").is_file(),
        "the pointer events must reach the fixture's actual button callback"
    );
    std::fs::write(markers.join("place-click-injected"), "x")
        .expect("the place-window click stage reached the UI frame callback");
    rig.feed(&[down(50.0, 100.0), up(50.0, 100.0)]);
    rig.deliver_fixture_frame();
    assert!(
        markers.join("place-raised").is_file(),
        "the exact body must observe the place window raised above Help"
    );
}

fn move_fixture_place_window(rig: &mut Rig, markers: &std::path::Path) {
    std::fs::write(markers.join("title-drag-injected"), "x")
        .expect("the title drag stage reached the UI frame callback");
    rig.deliver_fixture_frame();
    assert!(
        !markers.join("title-moved").exists(),
        "the marker alone cannot prove the drag completed"
    );
    // The place panel's title bar holds the tabs, the go-to button and the close button, and at its floor width nothing between them is
    // free: drag from the title bar's left end, before the first tab (CK-381).
    rig.feed(&[down(12.0, 75.0)]);
    rig.feed(&[PointerEvent::Move(points(42.0, 95.0))]);
    rig.deliver_fixture_frame();
    assert!(
        !markers.join("title-moved").exists(),
        "the move alone cannot prove the drag completed"
    );
    rig.feed(&[up(42.0, 95.0)]);
    rig.deliver_fixture_frame();
    assert!(
        markers.join("title-moved").is_file(),
        "the exact body must observe the place window moved by the title drag"
    );
}

fn close_fixture_windows(rig: &mut Rig, markers: &std::path::Path) {
    for (marker, wanted) in [
        ("place-closed", Answer::Decline),
        ("help-closed", Answer::Decline),
        ("close-requested", Answer::Accept),
    ] {
        rig.link
            .post(UiEvent::CloseRequested {
                source: CloseSource::Key,
            })
            .expect("the Escape stage posts a key close request");
        let got = answer(&mut rig.link);
        assert_eq!(
            got.answer, wanted,
            "the Escape stage returns the right action"
        );
        if marker != "close-requested" {
            assert!(
                !markers.join(marker).exists(),
                "the close callback must return before the driver step marker appears"
            );
            rig.deliver_fixture_frame();
        }
        assert!(
            markers.join(marker).is_file(),
            "the exact body must write its {marker} Escape marker"
        );
    }
}
