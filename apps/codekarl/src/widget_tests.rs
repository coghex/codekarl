//! The widget library (`scripts/ui/lib/`) run for real in a UI VM over a scene that records its calls: the anchors, units and
//! snapping, the label and the button, the pointer dispatcher, and the library-based `main.lua` (layout against the window's
//! current size and the idle rule).
//!
//! Nothing sleeps: each script runs to the end of its main chunk, or a `frame_update` is posted and awaited.

use std::collections::BTreeMap;

use ck_lua::ConfigValue;

use crate::config::TooltipsConfig;
use crate::readout_tests::Readout;

fn pointer_packet(over: &str, x: f64, events: Vec<ConfigValue>) -> ConfigValue {
    ConfigValue::Table(BTreeMap::from([
        ("x".to_owned(), ConfigValue::Float(x)),
        ("y".to_owned(), ConfigValue::Float(28.0)),
        ("held".to_owned(), ConfigValue::Bool(false)),
        ("overflow".to_owned(), ConfigValue::Bool(false)),
        ("over".to_owned(), ConfigValue::String(over.to_owned())),
        ("events".to_owned(), ConfigValue::Array(events)),
    ]))
}

fn pointer_event(kind: &str, key: Option<&str>, functional: Option<bool>) -> ConfigValue {
    let mut fields = BTreeMap::from([
        ("kind".to_owned(), ConfigValue::String(kind.to_owned())),
        ("x".to_owned(), ConfigValue::Float(32.0)),
        ("y".to_owned(), ConfigValue::Float(28.0)),
        ("inside".to_owned(), ConfigValue::Bool(true)),
    ]);
    fields.insert(
        "key".to_owned(),
        key.map_or(ConfigValue::Bool(false), |key| {
            ConfigValue::String(key.to_owned())
        }),
    );
    if let Some(functional) = functional {
        fields.insert("functional".to_owned(), ConfigValue::Bool(functional));
    }
    ConfigValue::Table(fields)
}

#[path = "../tests/support/time_bar.rs"]
pub(crate) mod time_bar_witness;

#[test]
fn the_window_witness_assertions_validate_captured_output_offline() {
    const CAPTURED: &str = "lua.ui: time-bar speed 1 load boxes 1\nlua.ui: time-bar icon play initial\nlua.ui: time-bar speed 3 load boxes 3\nlua.ui: time-bar UI extent 1280 800\nlua.ui: time-bar box down speed_5 inside true\nlua.ui: time-bar box up speed_5 inside true\nlua.ui: time-bar speed 5 load boxes 5\nlua.ui: time-bar speed 3 load boxes 3\nlua.ui: time-bar speed 4 load boxes 4\nlua.ui: time-bar icon pause after\nlua.ui: time-bar box down speed_3 inside true\nlua.ui: time-bar box up speed_3 inside false\nlua.ui: time-bar speed 4 running boxes 4\nwindow: window closed\ncamera 0 782630912 782630912\ntime-bar-speed5-click-injected\ntime-bar-speed3-reset-injected\ntime-bar-fast-forward-injected\ntime-bar-resume-injected\ntime-bar-box-drag-injected\ntime-bar-box-drag-observed-injected\n";
    assert!(time_bar_witness::validate(CAPTURED).is_ok());
    time_bar_witness::captured_failure_and_doctored_output_are_checked_offline();
    let out_of_order = CAPTURED
        .replace("lua.ui: time-bar icon play initial\n", "")
        .replace(
            "lua.ui: time-bar box up speed_5 inside true\n",
            "lua.ui: time-bar box up speed_5 inside true\nlua.ui: time-bar icon play initial\n",
        );
    assert!(time_bar_witness::validate(&out_of_order).is_err());
    assert!(
        time_bar_witness::validate(&format!("{CAPTURED}camera 0 782630912 782630912\n")).is_err()
    );
    assert!(
        time_bar_witness::validate(
            &CAPTURED.replace("time-bar speed 4 running", "time-bar speed 3 running")
        )
        .is_err()
    );
    assert!(
        time_bar_witness::validate(&CAPTURED.replace(
            "camera 0 782630912 782630912",
            "camera 0 782598144 782663680"
        ))
        .is_err()
    );
    assert!(time_bar_witness::script().contains("game.control(\"time_faster\")"));
    let fixture = crate::testing::Dir::new();
    time_bar_witness::install_fixture_assets(&fixture.0, &fixture.0);
    assert!(fixture.0.join("lib/button.lua").is_file());
    assert!(fixture.0.join("ui/theme/white.png").is_file());
    assert!(fixture.0.join("ui/theme.toml").is_file());
}

#[test]
fn the_window_witness_observes_down_move_and_up_in_one_real_ui_update() {
    let mut readout = Readout::script(&time_bar_witness::script());
    readout.deliver(&crate::readout_tests::snapshot(
        14,
        3,
        Some(crate::game::slot::PauseReason::Player),
    ));
    let event = |kind: &str, x: i64, inside: bool| {
        ConfigValue::Table(BTreeMap::from([
            ("kind".to_owned(), ConfigValue::String(kind.to_owned())),
            ("key".to_owned(), ConfigValue::String("speed_3".to_owned())),
            ("x".to_owned(), ConfigValue::Integer(x)),
            ("y".to_owned(), ConfigValue::Integer(20)),
            ("inside".to_owned(), ConfigValue::Bool(inside)),
        ]))
    };
    let pointer = ConfigValue::Table(BTreeMap::from([
        ("x".to_owned(), ConfigValue::Integer(32)),
        ("y".to_owned(), ConfigValue::Integer(20)),
        ("held".to_owned(), ConfigValue::Bool(false)),
        ("overflow".to_owned(), ConfigValue::Bool(false)),
        ("over".to_owned(), ConfigValue::String("speed_3".to_owned())),
        (
            "events".to_owned(),
            ConfigValue::Array(vec![
                event("down", 32, true),
                event("move", 40, false),
                event("up", 40, false),
            ]),
        ),
    ]));

    readout.update(800, 600, Some(pointer));

    let entries = readout.entries();
    assert!(
        entries
            .iter()
            .any(|entry| entry == "record time-bar box down speed_3 inside true"),
        "{entries:?}"
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry == "record time-bar box up speed_3 inside false"),
        "{entries:?}"
    );
}

/// The records of a script (`window.record`), without the `record ` prefix and without the marks that split the scene calls.
fn records(readout: &Readout) -> Vec<String> {
    readout
        .entries()
        .iter()
        .filter_map(|entry| entry.strip_prefix("record ").map(str::to_owned))
        .filter(|record| record != "mark")
        .collect()
}

/// A quad's rectangle as the scene calls leave it.
type Rect = (i64, i64, i64, i64);

/// Replays `create`, `set_position`, `set_rect` and `destroy` entries into the quads that are alive and where they are.
fn quads(entries: &[String]) -> BTreeMap<String, Rect> {
    let mut alive = BTreeMap::new();
    for entry in entries {
        let parts: Vec<&str> = entry.split(' ').collect();
        let numbers = |from: usize| -> Vec<i64> {
            parts[from..]
                .iter()
                .map(|part| part.parse().expect("a number"))
                .collect()
        };
        match parts[0] {
            "create" => {
                let n = numbers(3);
                alive.insert(parts[1].to_owned(), (n[0], n[1], n[2], n[3]));
            }
            "set_position" => {
                let n = numbers(2);
                let rect = alive.get_mut(parts[1]).expect("a live quad");
                (rect.0, rect.1) = (n[0], n[1]);
            }
            "set_rect" => {
                let n = numbers(2);
                alive.insert(parts[1].to_owned(), (n[0], n[1], n[2], n[3]));
            }
            "destroy" => {
                alive.remove(parts[1]);
            }
            _ => {}
        }
    }
    alive
}

/// The shipped font fixture identifies each glyph by code point; pair those glyphs with their latest scene tint.
fn tooltip_glyphs(readout: &Readout) -> Vec<(char, Rect, String)> {
    let entries = readout.entries();
    let alive = quads(&entries);
    let tints: BTreeMap<String, String> = readout
        .tints()
        .iter()
        .filter_map(|entry| {
            let mut fields = entry.split_whitespace();
            let operation = fields.next()?;
            if !matches!(operation, "create" | "set_tint") {
                return None;
            }
            Some((fields.next()?.to_owned(), fields.next()?.to_owned()))
        })
        .collect();
    entries
        .iter()
        .filter_map(|entry| {
            let mut fields = entry.split_whitespace();
            if fields.next()? != "create" {
                return None;
            }
            let quad = fields.next()?.to_owned();
            let texture = fields.next()?;
            let code = texture
                .strip_prefix("ui/font/")?
                .split_once("/U+")?
                .1
                .strip_suffix(".png")?;
            let character = char::from_u32(u32::from_str_radix(code, 16).ok()?)?;
            let rect = alive.get(&quad).copied()?;
            Some((
                character,
                rect,
                tints.get(&quad).cloned().unwrap_or_default(),
            ))
        })
        .collect()
}

fn assert_tooltip_text_tint(readout: &Readout, text: &str, colour: &str) {
    let rectangles = tooltip_text_rects(readout, text);
    let glyphs = tooltip_glyphs(readout);
    let found = rectangles.iter().any(|rectangles| {
        rectangles.iter().all(|rect| {
            glyphs
                .iter()
                .find(|(_, glyph_rect, _)| glyph_rect == rect)
                .is_some_and(|(_, _, tint)| tint == colour)
        })
    });
    assert!(
        found,
        "{text:?} is not rendered in {colour}; entries: {:?}",
        readout.entries()
    );
}

fn tooltip_text_rects(readout: &Readout, text: &str) -> Vec<Vec<Rect>> {
    let wanted: Vec<char> = text.chars().collect();
    let mut glyphs = tooltip_glyphs(readout);
    glyphs.sort_by_key(|(character, rect, _)| (rect.1, rect.0, *character));
    glyphs
        .windows(wanted.len())
        .filter_map(|window| {
            let row_y = window[0].1.1;
            (window
                .iter()
                .map(|(character, _, _)| *character)
                .eq(wanted.iter().copied())
                && window.iter().all(|(_, rect, _)| rect.1 == row_y))
            .then(|| window.iter().map(|(_, rect, _)| *rect).collect())
        })
        .collect()
}

fn tooltip_scroll_readout(lock: &'static str, mixed_fonts: bool) -> Readout {
    let font_choice = if mixed_fonts {
        "index % 2 == 0 and 'tiny' or 'small'"
    } else {
        "'small'"
    };
    Readout::script_with_tooltips(
        &format!(
            r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
pointer.register("long_target", {{on_event = function() end, on_hover = function() end, on_overflow = function() end}})
render.set_hit("long_target", {{{{x = 20, y = 20, width = 80, height = 24}}}})
local lines = {{}}
for index = 1, 20 do
  lines[index] = {{{{text = string.format("row%02d", index), font = {font_choice}, tooltip = function() return {{"child"}} end}}}}
end
tooltip.attach("long_target", function() return lines end)
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  if update.pointer.over == "refresh_short" then
    for index = 20, 16, -1 do lines[index] = nil end
    tooltip.refresh()
  end
  tooltip.update(update)
end)
"#
        ),
        TooltipsConfig {
            delay: 0.0,
            lock,
            lock_timer: 1.0,
        },
    )
}

fn long_tooltip_pointer_event(
    kind: &str,
    key: &str,
    amount: Option<f64>,
    unit: Option<&str>,
) -> ConfigValue {
    let mut fields = BTreeMap::from([
        ("kind".to_owned(), ConfigValue::String(kind.to_owned())),
        ("key".to_owned(), ConfigValue::String(key.to_owned())),
        ("x".to_owned(), ConfigValue::Float(32.0)),
        ("y".to_owned(), ConfigValue::Float(28.0)),
        ("inside".to_owned(), ConfigValue::Bool(true)),
    ]);
    if let Some(amount) = amount {
        fields.insert("amount".to_owned(), ConfigValue::Float(amount));
    }
    if let Some(unit) = unit {
        fields.insert("unit".to_owned(), ConfigValue::String(unit.to_owned()));
    }
    ConfigValue::Table(fields)
}

fn tooltip_scroll_thumb(readout: &Readout) -> Rect {
    let tints: BTreeMap<String, String> = readout
        .tints()
        .iter()
        .filter_map(|entry| {
            let mut fields = entry.split_whitespace();
            let operation = fields.next()?;
            if !matches!(operation, "create" | "set_tint") {
                return None;
            }
            Some((fields.next()?.to_owned(), fields.next()?.to_owned()))
        })
        .collect();
    let alive = quads(&readout.entries());
    alive
        .into_iter()
        .find_map(|(quad, rect)| {
            (rect.2 == 6 && rect.3 == 126 && tints.get(&quad).is_some_and(|tint| tint == "#ece3cb"))
                .then_some(rect)
        })
        .expect("the 63-unit scroll thumb")
}

fn tooltip_panel_rect(readout: &Readout) -> Option<Rect> {
    let entries = readout.entries();
    let alive = quads(&entries);
    let panel_quads: Vec<Rect> = entries
        .iter()
        .filter(|entry| entry.starts_with("create ") && entry.contains("ui/theme/cut3_"))
        .filter_map(|entry| entry.split_whitespace().nth(1))
        .filter_map(|name| alive.get(name).copied())
        .collect();
    let left = panel_quads.iter().map(|rect| rect.0).min()?;
    let top = panel_quads.iter().map(|rect| rect.1).min()?;
    let right = panel_quads.iter().map(|rect| rect.0 + rect.2).max()?;
    let bottom = panel_quads.iter().map(|rect| rect.1 + rect.3).max()?;
    Some((left, top, right - left, bottom - top))
}

fn tooltip_panel_count(readout: &Readout) -> usize {
    let entries = readout.entries();
    let alive = quads(&entries);
    entries
        .iter()
        .filter(|entry| entry.starts_with("create ") && entry.contains("ui/theme/cut3_tl_fill.png"))
        .filter_map(|entry| entry.split_whitespace().nth(1))
        .filter(|name| alive.contains_key(*name))
        .count()
}

fn assert_mixed_tooltip_rows(readout: &Readout, first: usize, panel_y: i64) {
    for index in first..first + 12 {
        let label = format!("row{index:02}");
        let rects = tooltip_text_rects(readout, &label)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("visible row {label} has glyphs"));
        let expected_y = panel_y + 4 + i64::try_from(index - first).unwrap() * 18;
        let expected_height = if index % 2 == 0 { 16 } else { 18 };
        assert!(
            rects
                .iter()
                .all(|rect| rect.1 == expected_y && rect.3 == expected_height),
            "{label} uses its fixed mixed-font row: {rects:?}"
        );
        assert!(
            rects.iter().all(|rect| rect.1 + rect.3 <= panel_y + 220),
            "{label} stays inside the 112-pixel panel"
        );
    }
}

fn current_hits(entries: &[String], prefix: &str) -> BTreeMap<String, String> {
    let mut hits = BTreeMap::new();
    for entry in entries
        .iter()
        .filter_map(|entry| entry.strip_prefix("set_hit "))
    {
        let mut fields = entry.split_whitespace();
        let Some(key) = fields.next() else { continue };
        if !key.starts_with(prefix) {
            continue;
        }
        let rect = fields.collect::<Vec<_>>().join(" ");
        if rect == "nil" {
            hits.remove(key);
        } else {
            hits.insert(key.to_owned(), rect);
        }
    }
    hits
}

/// The tints of the frame whose first quad is `first` (11 quads for a frame cut at both corners, in painter order: five fill quads, then
/// six line quads), replayed from the readout's tint log up to its `mark`th mark (all of it when `None`).
fn frame_colours(readout: &Readout, first: usize, mark: Option<usize>) -> Vec<String> {
    let mut colours = vec![String::new(); 11];
    let mut marks = 0;
    for entry in readout.tints() {
        let parts: Vec<&str> = entry.split(' ').collect();
        if entry == "record mark" {
            marks += 1;
            if mark == Some(marks) {
                break;
            }
            continue;
        }
        if parts.len() != 3 || !matches!(parts[0], "create" | "set_tint") {
            continue;
        }
        let Some(number) = parts[1]
            .strip_prefix('q')
            .and_then(|n| n.parse::<usize>().ok())
        else {
            continue;
        };
        if (first..first + 11).contains(&number) {
            colours[number - first] = parts[2].to_owned();
        }
    }
    colours
}

/// The colours of a frame filled `fill` and outlined `line`: five fill quads, then six line quads.
fn look(fill: &str, line: &str) -> Vec<String> {
    let mut colours = vec![fill.to_owned(); 5];
    colours.extend(vec![line.to_owned(); 6]);
    colours
}

/// The `set_tint` calls that give quads `first` to `last` the colour.
fn retint(first: usize, last: usize, colour: &str) -> Vec<String> {
    (first..=last)
        .map(|quad| format!("set_tint q{quad} {colour}"))
        .collect()
}

/// The entries without the load and creation of the theme's frame quads (their literals are in `theme_tests`).
fn without_frames(entries: Vec<String>) -> Vec<String> {
    entries
        .into_iter()
        .filter(|entry| !entry.contains("ui/theme/"))
        .collect()
}

const GO_BUTTON: &str = r#"
local button = require("lib.button")
local pointer = require("lib.pointer")
local clicks = 0
local b = button.new{x = 10, y = 20, text = "Go", on_click = function() clicks = clicks + 1 end}
local key = b.key
local function packet(over, events, overflow, held)
  return {x = 0, y = 0, held = held or false, over = over, overflow = overflow or false, events = events}
end
-- An event as routing gives it: `inside` says whether the position lay in the button's published rectangle (x 10..42, y 20..50).
local function ev(kind, x, y)
  return {kind = kind, x = x, y = y, key = key, inside = x >= 10 and x < 42 and y >= 20 and y < 50}
end
-- Dispatches a packet and checks what `dispatch` reported.
local function send(p, expect)
  local changed = pointer.dispatch(p)
  assert(changed == expect, "dispatch reported " .. tostring(changed) .. ", expected " .. tostring(expect))
end
local function mark()
  window.record("mark")
end
local function clicked()
  window.record("clicks " .. clicks)
end
"#;

/// Whether any part of `rect` (in points) lies inside an 800 by 600 point window, which is where `main.lua` assumes the window is
/// until the first update: a quad wholly outside it is never placed.
fn on_screen(rect: Rect) -> bool {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a test window of a few hundred points"
    )]
    let (x, y, w, h) = (rect.0 as f64, rect.1 as f64, rect.2 as f64, rect.3 as f64);
    x + w > 0.0 && x < 800.0 && y + h > 0.0 && y < 600.0
}

mod event_log_and_icons;
mod layout_and_controls;
mod main_and_bars;
mod pointer_dispatch;
mod speed_boxes;
mod tooltips_basic;
mod tooltips_content;
mod tooltips_nesting;
mod tooltips_scroll_and_locks;
