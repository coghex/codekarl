//! Tooltip placement, attachment, locking, wrapping, lock bar and delay tests.

use super::*;

#[test]
fn the_tooltip_places_no_panel_while_hidden_and_exactly_one_when_shown() {
    let mut readout = Readout::new(crate::readout_tests::PLACE_TOOLTIP_TEST_FIXTURE);
    let panel_rects = |readout: &Readout| -> Vec<Rect> {
        let entries = readout.entries();
        let alive = quads(&entries);
        entries
            .iter()
            .filter(|entry| {
                entry.starts_with("create ") && entry.contains("ui/theme/cut3_tl_fill.png")
            })
            .map(|entry| entry.split(' ').nth(1).expect("a quad name").to_owned())
            .filter_map(|name| alive.get(&name).copied())
            .collect()
    };
    let before = panel_rects(&readout);
    readout.deliver_hover(Some(("town", "Alpha", 100, 160, 80)));
    assert!(
        panel_rects(&readout) == before,
        "the tooltip waits through its delay: before={before:?} after={:?}",
        panel_rects(&readout)
    );
    for _ in 0..20 {
        readout.update(800, 600, None);
    }
    let shown = panel_rects(&readout);
    assert_eq!(shown.len(), before.len() + 1, "{shown:?} vs {before:?}");
    assert!(
        on_screen(shown[0]),
        "the shown tooltip's panel is placed: {shown:?}"
    );
    readout.deliver_hover(None);
    readout.update(800, 600, None);
    let hidden = panel_rects(&readout);
    assert_eq!(
        hidden.len(),
        before.len(),
        "an unlocked tooltip is destroyed when its target leaves"
    );
    readout.deliver_hover(Some(("town", "Alpha", 100, 160, 80)));
    for _ in 0..20 {
        readout.update(800, 600, None);
    }
    let again = panel_rects(&readout);
    assert!(
        on_screen(again[0]),
        "and placed again when shown: {again:?}"
    );
}

#[test]
fn button_tooltips_open_change_on_the_next_hover_and_absent_labels_stay_hidden() {
    let mut readout = Readout::new(
        r#"
local button = require("lib.button")
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
local text = require("lib.text")
local real_set = text.set
local capture = false
text.set = function(line, value)
  real_set(line, value)
  if capture then window.record("tooltip_text " .. value) end
end
local labelled = button.new{x = 10, y = 20, text = "Go", tooltip = "yield map"}
local plain = button.new{x = 100, y = 20, text = "No"}
local updates = 0
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  tooltip.update(update)
  updates = updates + 1
  if updates == 24 then labelled:set_tooltip("play") end
end)
window.record("labelled " .. labelled.key)
window.record("plain " .. plain.key)
capture = true
"#,
    );
    let key = |name: &str| {
        records(&readout)
            .iter()
            .find_map(|entry| entry.strip_prefix(&format!("{name} ")).map(str::to_owned))
            .expect("the button key")
    };
    let labelled = key("labelled");
    let plain = key("plain");
    let hover = |key: &str, x| pointer_packet(key, x, vec![pointer_event("move", Some(key), None)]);
    readout.update(800, 600, Some(hover(&labelled, 20.0)));
    for _ in 0..24 {
        readout.update(800, 600, Some(hover(&labelled, 20.0)));
    }
    let after_first = records(&readout);
    assert!(
        after_first
            .iter()
            .any(|entry| entry == "tooltip_text yield map")
    );

    readout.update(800, 600, Some(pointer_packet("", 0.0, Vec::new())));
    let before_changed = records(&readout).len();
    for _ in 0..22 {
        readout.update(800, 600, Some(hover(&labelled, 20.0)));
    }
    let changed = records(&readout);
    assert!(
        changed[before_changed..]
            .iter()
            .any(|entry| entry == "tooltip_text play"),
        "set_tooltip did not change the next tooltip: {changed:?}"
    );

    readout.update(800, 600, Some(pointer_packet("", 0.0, Vec::new())));
    let before_plain = records(&readout).len();
    for _ in 0..22 {
        readout.update(800, 600, Some(hover(&plain, 110.0)));
    }
    let final_records = records(&readout);
    assert!(
        !final_records[before_plain..]
            .iter()
            .any(|entry| entry.starts_with("tooltip_text ")),
        "a button without a tooltip opened one: {final_records:?}"
    );
}

#[test]
fn attached_tooltip_waits_locks_colours_and_survives_leaving_its_target() {
    let mut readout = Readout::script_with_tooltips(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
local key = "tooltip_target"
local widget = {on_event = function() end, on_hover = function() end, on_overflow = function() end}
pointer.register(key, widget)
render.set_hit(key, {{x = 20, y = 20, width = 80, height = 24}})
tooltip.define("population", function()
  return {title = "Population", {"value ", {text = "96.5", class = "population", args = {}}}}
end)
tooltip.attach(key, {class = "population", args = {}})
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  tooltip.update(update)
end)
"#,
        TooltipsConfig::default(),
    );
    let pointer = |over: Option<&str>| {
        ConfigValue::Table(BTreeMap::from([
            ("x".to_owned(), ConfigValue::Float(32.0)),
            ("y".to_owned(), ConfigValue::Float(28.0)),
            ("held".to_owned(), ConfigValue::Bool(false)),
            ("overflow".to_owned(), ConfigValue::Bool(false)),
            (
                "over".to_owned(),
                over.map_or(ConfigValue::Bool(false), |key| {
                    ConfigValue::String(key.to_owned())
                }),
            ),
            ("events".to_owned(), ConfigValue::Array(Vec::new())),
        ]))
    };
    readout.update(800, 600, Some(pointer(Some("tooltip_target"))));
    assert!(
        !readout.entries().iter().any(|entry| {
            entry.starts_with("create ") && entry.contains("ui/theme/cut3_tl_fill.png")
        }),
        "the configured 0.3 second delay has not elapsed"
    );
    for _ in 0..17 {
        readout.update(800, 600, Some(pointer(Some("tooltip_target"))));
    }
    assert!(
        !readout.entries().iter().any(|entry| {
            entry.starts_with("create ") && entry.contains("ui/theme/cut3_tl_fill.png")
        }),
        "0.288 seconds including the first frame's 0.016 seconds is still below the delay"
    );
    readout.update(800, 600, Some(pointer(Some("tooltip_target"))));
    let shown = readout.entries();
    assert!(
        shown.iter().any(|entry| {
            entry.starts_with("create ") && entry.contains("ui/theme/cut3_tl_fill.png")
        }),
        "tooltip opens after the delay: {shown:?}"
    );
    let tints = readout.tints();
    assert!(
        tints.iter().any(|entry| entry.ends_with("#c9932e")),
        "{tints:?}"
    );
    assert!(
        tints.iter().any(|entry| entry.ends_with("#5fb35a")),
        "{tints:?}"
    );
    for _ in 0..64 {
        readout.update(800, 600, Some(pointer(Some("tooltip_target"))));
    }
    assert!(
        readout
            .entries()
            .iter()
            .any(|entry| entry.starts_with("set_hit tooltip_panel_")),
        "timer lock publishes a hit region"
    );
    let before_leave = readout.entries().len();
    readout.update(800, 600, Some(pointer(None)));
    assert!(
        !readout.entries()[before_leave..]
            .iter()
            .any(|entry| entry.starts_with("destroy q")),
        "a locked tooltip remains after the pointer leaves"
    );
}

#[test]
fn a_locked_link_survives_live_refresh_until_its_child_opens_and_locks() {
    let mut readout = Readout::script(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
local active = true
pointer.register("live_target", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("live_target", {{x = 20, y = 20, width = 80, height = 24}})
tooltip.define("A", function() return active and {{{text = "B", class = "B", args = {}}}} or nil end)
tooltip.define("B", function() return {title = "B", "child body"} end)
tooltip.attach("live_target", {class = "A", args = {}})
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  tooltip.refresh()
  tooltip.update(update)
  if update.pointer.over == "nil_refresh" then active = false; tooltip.refresh() end
end)
"#,
    );
    let pointer = |over: &str| {
        ConfigValue::Table(BTreeMap::from([
            ("x".to_owned(), ConfigValue::Float(32.0)),
            ("y".to_owned(), ConfigValue::Float(28.0)),
            ("held".to_owned(), ConfigValue::Bool(false)),
            ("overflow".to_owned(), ConfigValue::Bool(false)),
            ("over".to_owned(), ConfigValue::String(over.to_owned())),
            ("events".to_owned(), ConfigValue::Array(Vec::new())),
        ]))
    };
    for _ in 0..82 {
        readout.update(800, 600, Some(pointer("live_target")));
    }
    let span_key = readout
        .entries()
        .iter()
        .rev()
        .find_map(|entry| {
            entry
                .strip_prefix("set_hit ")
                .and_then(|rest| rest.split_once(' '))
                .map(|(key, _)| key.to_owned())
                .filter(|key| key.starts_with("tooltip_span_"))
        })
        .expect("the locked parent exposes its link");
    for _ in 0..20 {
        readout.update(800, 600, Some(pointer(&span_key)));
    }
    let opened = readout.entries();
    assert!(
        opened
            .iter()
            .filter(
                |entry| entry.starts_with("create ") && entry.contains("ui/theme/cut3_tl_fill.png")
            )
            .count()
            >= 2,
        "live refresh must not restart the child's delay: {opened:?}"
    );
    for _ in 0..64 {
        readout.update(800, 600, Some(pointer(&span_key)));
    }
    assert!(
        readout
            .entries()
            .iter()
            .any(|entry| entry.starts_with("set_hit tooltip_panel_2 ")),
        "the child must reach its timer lock while live refresh continues"
    );
    readout.update(800, 600, Some(pointer("nil_refresh")));
    assert!(
        current_hits(&readout.entries(), "tooltip_panel_").is_empty(),
        "nil live content closes the parent and its child"
    );
}

#[test]
fn an_explanation_wraps_at_160_font_pixels() {
    let mut readout = Readout::script_with_glossary(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
pointer.register("term_target", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("term_target", {{x = 20, y = 20, width = 80, height = 24}})
tooltip.attach("term_target", function() return {{{text = "term", term = "sample"}}} end)
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  tooltip.update(update)
end)
"#,
        "[term.sample]\ntitle = \"Sample\"\ntext = \"12345678 12345678 12345678 12345678\"\n",
    );
    let pointer = |over: &str| {
        ConfigValue::Table(BTreeMap::from([
            ("x".to_owned(), ConfigValue::Float(32.0)),
            ("y".to_owned(), ConfigValue::Float(28.0)),
            ("held".to_owned(), ConfigValue::Bool(false)),
            ("overflow".to_owned(), ConfigValue::Bool(false)),
            ("over".to_owned(), ConfigValue::String(over.to_owned())),
            ("events".to_owned(), ConfigValue::Array(Vec::new())),
        ]))
    };
    for _ in 0..82 {
        readout.update(800, 600, Some(pointer("term_target")));
    }
    let span_key = readout
        .entries()
        .iter()
        .rev()
        .find_map(|entry| {
            entry
                .strip_prefix("set_hit ")
                .and_then(|rest| rest.split_once(' '))
                .map(|(key, _)| key.to_owned())
                .filter(|key| key.starts_with("tooltip_span_"))
        })
        .expect("the locked term is a link");
    let start = readout.entries().len();
    for _ in 0..20 {
        readout.update(800, 600, Some(pointer(&span_key)));
    }
    let child_glyph_rows: std::collections::BTreeSet<_> = readout.entries()[start..]
        .iter()
        .filter(|entry| entry.starts_with("create ") && entry.contains("ui/font/small/"))
        .filter_map(|entry| entry.split_whitespace().nth(4)?.parse::<i64>().ok())
        .collect();
    let mut glyph_counts: Vec<usize> = readout.entries()[start..]
        .iter()
        .filter(|entry| entry.starts_with("create ") && entry.contains("ui/font/small/"))
        .fold(BTreeMap::<i64, usize>::new(), |mut rows, entry| {
            let y = entry.split_whitespace().nth(4).unwrap().parse().unwrap();
            *rows.entry(y).or_default() += 1;
            rows
        })
        .into_values()
        .collect();
    glyph_counts.sort_unstable();
    assert_eq!(
        child_glyph_rows.len(),
        3,
        "the tooltip title and two wrapped explanation rows: {child_glyph_rows:?}"
    );
    assert_eq!(
        glyph_counts,
        [6, 8, 24],
        "three 40-pixel words fit on the first row; the next word exceeds 160 pixels"
    );
}

#[test]
fn a_full_lock_bar_reaches_the_last_inside_pixel_of_the_cut_corner() {
    let mut readout = Readout::script(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
pointer.register("bar_target", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("bar_target", {{x = 20, y = 20, width = 80, height = 24}})
tooltip.attach("bar_target", function() return {"bar"} end)
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  tooltip.update(update)
end)
"#,
    );
    let pointer = ConfigValue::Table(BTreeMap::from([
        ("x".to_owned(), ConfigValue::Float(32.0)),
        ("y".to_owned(), ConfigValue::Float(28.0)),
        ("held".to_owned(), ConfigValue::Bool(false)),
        ("overflow".to_owned(), ConfigValue::Bool(false)),
        (
            "over".to_owned(),
            ConfigValue::String("bar_target".to_owned()),
        ),
        ("events".to_owned(), ConfigValue::Array(Vec::new())),
    ]));
    for _ in 0..82 {
        readout.update(800, 600, Some(pointer.clone()));
    }
    let tints = readout.tints();
    let bar = tints
        .iter()
        .find_map(|entry| {
            entry
                .strip_prefix("create ")
                .and_then(|rest| rest.split_once(' '))
                .filter(|(_, tint)| *tint == "#f0a830")
                .map(|(quad, _)| quad.to_owned())
        })
        .expect("the full timer bar uses the lock colour");
    let rect = quads(&readout.entries())[&bar].to_owned();
    let entries = readout.entries();
    let panel = entries
        .iter()
        .find(|entry| entry.starts_with("set_hit tooltip_panel_1 "))
        .expect("the locked panel rectangle");
    let panel_values: Vec<i64> = panel
        .split_whitespace()
        .skip(2)
        .map(|value| value.parse().expect("panel coordinate"))
        .collect();
    let p = 2;
    assert_eq!(rect.0, panel_values[0] + p);
    assert_eq!(rect.1, panel_values[1] + panel_values[3] - 2 * p);
    assert_eq!(rect.2, panel_values[2] - 4 * p);
    assert_eq!(rect.3, p);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one delay scenario checks target switching, part switching and nil sources against the same frame driver"
)]
fn tooltip_delay_restarts_on_key_and_part_changes_and_nil_content_stays_hidden() {
    let mut readout = Readout::script_with_tooltips(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
local widget = {on_event = function() end, on_hover = function() end, on_overflow = function() end}
for _, key in ipairs({"a", "b", "nil_source", "part_source"}) do
  pointer.register(key, widget)
  render.set_hit(key, {{x = 20, y = 20, width = 80, height = 24}})
end
tooltip.attach("a", function() return {"A"} end)
tooltip.attach("b", function() return {"B"} end)
tooltip.attach("nil_source", function() return nil end)
tooltip.attach("part_source", function(x) return {"part"}, x < 100 and "left" or "right" end)
frame.on_update(function(update) tooltip.update(update) end)
"#,
        TooltipsConfig {
            delay: 0.3,
            lock: "disabled",
            lock_timer: 1.0,
        },
    );
    for _ in 0..12 {
        readout.update(800, 600, Some(pointer_packet("a", 32.0, Vec::new())));
    }
    for _ in 0..12 {
        readout.update(800, 600, Some(pointer_packet("b", 32.0, Vec::new())));
    }
    assert_eq!(
        readout
            .entries()
            .iter()
            .filter(|entry| entry.contains("ui/theme/cut3_tl_fill.png"))
            .count(),
        0,
        "switching at 0.2 seconds restarts the delay"
    );
    for _ in 0..7 {
        readout.update(800, 600, Some(pointer_packet("b", 32.0, Vec::new())));
    }
    assert!(
        readout
            .entries()
            .iter()
            .any(|entry| entry.contains("ui/theme/cut3_tl_fill.png"))
    );
    let before_nil = readout.entries().len();
    for _ in 0..24 {
        readout.update(
            800,
            600,
            Some(pointer_packet("nil_source", 32.0, Vec::new())),
        );
    }
    assert!(
        !readout.entries()[before_nil..].iter().any(
            |entry| entry.starts_with("create ") && entry.contains("ui/theme/cut3_tl_fill.png")
        ),
        "a nil source opens nothing"
    );

    let mut part = Readout::script_with_tooltips(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
pointer.register("part_source", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("part_source", {{x = 20, y = 20, width = 180, height = 24}})
tooltip.attach("part_source", function(x) return {"part"}, x < 100 and "left" or "right" end)
frame.on_update(function(update) tooltip.update(update) end)
"#,
        TooltipsConfig {
            delay: 0.3,
            lock: "disabled",
            lock_timer: 1.0,
        },
    );
    for _ in 0..12 {
        part.update(
            800,
            600,
            Some(pointer_packet("part_source", 32.0, Vec::new())),
        );
    }
    for _ in 0..6 {
        part.update(
            800,
            600,
            Some(pointer_packet("part_source", 50.0, Vec::new())),
        );
    }
    assert!(
        !part
            .entries()
            .iter()
            .any(|entry| entry.contains("ui/theme/cut3_tl_fill.png")),
        "moving within cell 1 does not skip the remaining delay"
    );
    part.update(
        800,
        600,
        Some(pointer_packet("part_source", 50.0, Vec::new())),
    );
    let first_part_tip_count = part
        .entries()
        .iter()
        .filter(|entry| entry.starts_with("create ") && entry.contains("ui/theme/cut3_tl_fill.png"))
        .count();
    assert!(
        first_part_tip_count > 0,
        "same-cell movement does not restart the delay"
    );

    for _ in 0..12 {
        part.update(
            800,
            600,
            Some(pointer_packet("part_source", 120.0, Vec::new())),
        );
    }
    assert!(
        !part
            .entries()
            .iter()
            .filter(
                |entry| entry.starts_with("create ") && entry.contains("ui/theme/cut3_tl_fill.png")
            )
            .count()
            > 0,
        "cell 1 opens after the original delay"
    );
    let before_second_part_tip = part
        .entries()
        .iter()
        .filter(|entry| entry.starts_with("create ") && entry.contains("ui/theme/cut3_tl_fill.png"))
        .count();
    assert!(
        before_second_part_tip == first_part_tip_count,
        "changing part restarts the delay"
    );
    for _ in 0..7 {
        part.update(
            800,
            600,
            Some(pointer_packet("part_source", 120.0, Vec::new())),
        );
    }
    assert!(
        part.entries()
            .iter()
            .filter(
                |entry| entry.starts_with("create ") && entry.contains("ui/theme/cut3_tl_fill.png")
            )
            .count()
            > first_part_tip_count,
        "cell 2 opens only after its restarted delay"
    );
}
