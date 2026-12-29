//! Long tooltip scrolling, live refresh, mixed rows, timer locks and span hit keys.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one literal scroll contract follows the same 20-line tooltip through every required row and refresh case"
)]
fn long_tooltip_scroll_coverage_pins_thumb_steps_clamps_mixed_rows_and_refresh() {
    let mut readout = tooltip_scroll_readout("middle_mouse", true);
    readout.update(
        800,
        600,
        Some(pointer_packet("long_target", 32.0, Vec::new())),
    );
    readout.update(
        800,
        600,
        Some(pointer_packet(
            "long_target",
            32.0,
            vec![ConfigValue::Table(BTreeMap::from([
                (
                    "kind".to_owned(),
                    ConfigValue::String("button_down".to_owned()),
                ),
                (
                    "button".to_owned(),
                    ConfigValue::String("middle".to_owned()),
                ),
                ("key".to_owned(), ConfigValue::Bool(false)),
                ("x".to_owned(), ConfigValue::Float(32.0)),
                ("y".to_owned(), ConfigValue::Float(28.0)),
                ("inside".to_owned(), ConfigValue::Bool(false)),
            ]))],
        )),
    );
    let panel_y = current_hits(&readout.entries(), "tooltip_panel_")["tooltip_panel_1"]
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<i64>()
        .unwrap();
    let initial_thumb = tooltip_scroll_thumb(&readout);
    assert_eq!(
        initial_thumb.1,
        panel_y + 6,
        "105×12/20 gives a 63-unit thumb at the top"
    );
    assert_eq!(initial_thumb.3, 126);
    assert_eq!(
        tooltip_text_rects(&readout, "row13").len(),
        0,
        "line 13 is initially hidden"
    );
    assert_mixed_tooltip_rows(&readout, 1, panel_y);
    let first_hits = current_hits(&readout.entries(), "tooltip_span_");

    readout.update(
        800,
        600,
        Some(pointer_packet(
            "long_target",
            32.0,
            vec![long_tooltip_pointer_event(
                "scroll",
                "tooltip_panel_1",
                Some(-3.0),
                Some("lines"),
            )],
        )),
    );
    let scrolled_thumb = tooltip_scroll_thumb(&readout);
    assert_eq!(
        scrolled_thumb.1,
        panel_y + 38,
        "scrolling to first=4 moves the thumb to the rounded 38-unit offset"
    );
    let first_four = current_hits(&readout.entries(), "tooltip_span_");
    let still_visible = first_four
        .keys()
        .filter(|key| first_hits.contains_key(*key))
        .count();
    assert_eq!(
        still_visible, 9,
        "scrolling retains keys for the nine shared lines"
    );
    assert_mixed_tooltip_rows(&readout, 4, panel_y);
    assert_eq!(
        tooltip_text_rects(&readout, "row16").len(),
        0,
        "line 16 remains below the viewport"
    );
    readout.update(
        800,
        600,
        Some(pointer_packet(
            "tooltip_panel_1",
            32.0,
            vec![long_tooltip_pointer_event(
                "scroll",
                "tooltip_panel_1",
                Some(3.0),
                Some("lines"),
            )],
        )),
    );
    assert_eq!(
        tooltip_scroll_thumb(&readout).1,
        panel_y + 6,
        "+3 returns the thumb and rows to the top"
    );
    assert_mixed_tooltip_rows(&readout, 1, panel_y);
    let at_top = current_hits(&readout.entries(), "tooltip_span_");
    readout.update(
        800,
        600,
        Some(pointer_packet(
            "tooltip_panel_1",
            32.0,
            vec![long_tooltip_pointer_event(
                "scroll",
                "tooltip_panel_1",
                Some(1.0),
                Some("lines"),
            )],
        )),
    );
    assert_eq!(
        current_hits(&readout.entries(), "tooltip_span_"),
        at_top,
        "+1 at first=1 is clamped"
    );
    readout.update(
        800,
        600,
        Some(pointer_packet(
            "tooltip_panel_1",
            32.0,
            vec![long_tooltip_pointer_event(
                "scroll",
                "tooltip_panel_1",
                Some(-1.5),
                Some("lines"),
            )],
        )),
    );
    assert_mixed_tooltip_rows(&readout, 2, panel_y);
    readout.update(
        800,
        600,
        Some(pointer_packet(
            "tooltip_panel_1",
            32.0,
            vec![long_tooltip_pointer_event(
                "scroll",
                "tooltip_panel_1",
                Some(-1.5),
                Some("lines"),
            )],
        )),
    );
    assert_mixed_tooltip_rows(&readout, 4, panel_y);
    let first_four = current_hits(&readout.entries(), "tooltip_span_");
    assert_eq!(
        first_four.len(),
        12,
        "the scrolled viewport has twelve span keys"
    );
    assert_eq!(
        first_four
            .keys()
            .filter(|key| first_hits.contains_key(*key))
            .count(),
        9,
        "two -1.5-line scrolls preserve the nine overlapping visible lines"
    );
    readout.update(
        800,
        600,
        Some(pointer_packet(
            "tooltip_panel_1",
            32.0,
            vec![long_tooltip_pointer_event(
                "scroll",
                "tooltip_panel_1",
                Some(-30.0),
                Some("lines"),
            )],
        )),
    );
    assert_eq!(current_hits(&readout.entries(), "tooltip_span_").len(), 12);
    readout.update(
        800,
        600,
        Some(pointer_packet("refresh_short", 32.0, Vec::new())),
    );
    let refreshed = current_hits(&readout.entries(), "tooltip_span_");
    assert_eq!(
        refreshed.len(),
        12,
        "refreshing to 15 lines clamps first=9 to 4"
    );

    let mut unlocked = tooltip_scroll_readout("disabled", false);
    unlocked.update(
        800,
        600,
        Some(pointer_packet("long_target", 32.0, Vec::new())),
    );
    unlocked.update(
        800,
        600,
        Some(pointer_packet("long_target", 32.0, Vec::new())),
    );
    let row_one_before = tooltip_text_rects(&unlocked, "row01");
    let row_four_before = tooltip_text_rects(&unlocked, "row04");
    unlocked.update(
        800,
        600,
        Some(pointer_packet(
            "long_target",
            32.0,
            vec![long_tooltip_pointer_event(
                "scroll",
                "tooltip_panel_1",
                Some(-3.0),
                Some("lines"),
            )],
        )),
    );
    assert!(
        tooltip_text_rects(&unlocked, "row01") == row_one_before
            && tooltip_text_rects(&unlocked, "row04") == row_four_before,
        "an unlocked tooltip ignores scroll: row01={:?}, row04={:?}, panels={}",
        tooltip_text_rects(&unlocked, "row01"),
        tooltip_text_rects(&unlocked, "row04"),
        tooltip_panel_count(&unlocked)
    );
}

#[test]
fn live_refresh_redraws_a_changed_value_in_place() {
    let mut readout = Readout::script(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
local value = "96.5"
pointer.register("live_value", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("live_value", {{x = 20, y = 20, width = 80, height = 24}})
tooltip.define("price", function() window.record("rendered price " .. value); return {{"price ", {text = value, tooltip = function() return {"detail"} end}}} end)
tooltip.attach("live_value", {class = "price", args = {}})
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  if update.pointer.over == "refresh_value" then value = "97"; tooltip.refresh() end
  tooltip.update(update)
end)
"#,
    );
    for _ in 0..82 {
        readout.update(
            800,
            600,
            Some(pointer_packet("live_value", 32.0, Vec::new())),
        );
    }
    let before_hits = current_hits(&readout.entries(), "tooltip_span_");
    readout.update(
        800,
        600,
        Some(pointer_packet("refresh_value", 32.0, Vec::new())),
    );
    let after_hits = current_hits(&readout.entries(), "tooltip_span_");
    assert_ne!(
        before_hits.keys().collect::<Vec<_>>(),
        after_hits.keys().collect::<Vec<_>>(),
        "a retired target key is not reused after its link text changes"
    );
    assert!(
        records(&readout)
            .iter()
            .any(|record| record == "rendered price 97")
    );
}

#[test]
fn a_glossary_term_inside_an_explanation_is_blue_and_opens_its_own_explanation() {
    let mut readout = Readout::script_with_glossary(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
pointer.register("term_root", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("term_root", {{x = 20, y = 20, width = 80, height = 24}})
tooltip.attach("term_root", function() return {{{text = "pops", term = "pop"}}} end)
frame.on_update(function(update) pointer.dispatch(update.pointer); tooltip.update(update) end)
"#,
        "[term.pop]\ntitle = \"Population\"\ntext = \"See {county}\"\n[term.county]\ntitle = \"County\"\ntext = \"Land\"\n",
    );
    for _ in 0..82 {
        readout.update(
            800,
            600,
            Some(pointer_packet("term_root", 32.0, Vec::new())),
        );
    }
    let first_spans: Vec<_> = current_hits(&readout.entries(), "tooltip_span_")
        .into_keys()
        .collect();
    let pop = first_spans[0].clone();
    for _ in 0..82 {
        readout.update(800, 600, Some(pointer_packet(&pop, 52.0, Vec::new())));
    }
    assert!(
        readout
            .tints()
            .iter()
            .any(|entry| entry.ends_with("#92ddea")),
        "term spans use the theme's blue"
    );
    let county = current_hits(&readout.entries(), "tooltip_span_")
        .into_keys()
        .find(|key| !first_spans.contains(key))
        .expect("the explanation contains a linked county term");
    for _ in 0..82 {
        readout.update(800, 600, Some(pointer_packet(&county, 72.0, Vec::new())));
    }
    assert!(current_hits(&readout.entries(), "tooltip_panel_").contains_key("tooltip_panel_3"));
}

#[test]
fn unrelated_timer_locks_can_coexist_and_the_newest_closes_first() {
    let mut readout = Readout::script_with_tooltips(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
for _, key in ipairs({"first", "second"}) do
  pointer.register(key, {on_event = function() end, on_hover = function() end, on_overflow = function() end})
  render.set_hit(key, {{x = 20, y = 20, width = 80, height = 24}})
  tooltip.attach(key, function() return {{{text = key, tooltip = function() return {"child"} end}}} end)
end
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  tooltip.update(update)
  if update.pointer.over == "close_top" then window.record("closed " .. tostring(tooltip.close_top())) end
end)
"#,
        TooltipsConfig {
            delay: 0.3,
            lock: "timer",
            lock_timer: 1.0,
        },
    );
    for _ in 0..82 {
        readout.update(800, 600, Some(pointer_packet("first", 32.0, Vec::new())));
    }
    for _ in 0..82 {
        readout.update(800, 600, Some(pointer_packet("second", 32.0, Vec::new())));
    }
    assert_eq!(current_hits(&readout.entries(), "tooltip_panel_").len(), 2);
    let span_keys = current_hits(&readout.entries(), "tooltip_span_");
    assert_eq!(
        span_keys.len(),
        2,
        "both locked tooltips keep their linked spans"
    );
    assert_eq!(
        span_keys
            .keys()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        2
    );
    readout.update(
        800,
        600,
        Some(pointer_packet("close_top", 400.0, Vec::new())),
    );
    assert_eq!(current_hits(&readout.entries(), "tooltip_panel_").len(), 1);
    assert!(current_hits(&readout.entries(), "tooltip_panel_").contains_key("tooltip_panel_1"));
    assert!(
        readout
            .entries()
            .iter()
            .any(|entry| entry == "record closed true")
    );
}

#[test]
fn twelve_rows_have_no_scrollbar_and_mixed_fonts_keep_the_tallest_line_height() {
    let mut readout = Readout::script(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
pointer.register("mixed", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("mixed", {{x = 20, y = 20, width = 80, height = 24}})
local lines = {{"small", {text = "tiny", font = "tiny"}}}
for index = 2, 12 do lines[index] = "row " .. index end
tooltip.attach("mixed", function() return lines end)
frame.on_update(function(update) tooltip.update(update) end)
"#,
    );
    for _ in 0..82 {
        readout.update(800, 600, Some(pointer_packet("mixed", 32.0, Vec::new())));
    }
    let entries = readout.entries();
    assert!(
        entries
            .iter()
            .any(|entry| entry.starts_with("set_hit tooltip_panel_1 ") && entry.ends_with(" 224")),
        "twelve 9-pixel rows plus four pixels produce a 112-pixel panel"
    );
    assert!(
        !readout
            .tints()
            .iter()
            .any(|entry| entry.ends_with("#9a927e")),
        "exactly twelve rows have no scrollbar"
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry.contains("ui/font/tiny/") && entry.ends_with(" 16"))
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry.contains("ui/font/small/") && entry.ends_with(" 18"))
    );
}

#[test]
fn timer_lock_progress_and_leaving_before_lock_are_exact_and_locked_spans_have_hits() {
    let mut readout = Readout::script_with_tooltips(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
pointer.register("timer_target", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("timer_target", {{x = 20, y = 20, width = 80, height = 24}})
tooltip.attach("timer_target", function() return {{ {text = "link", tooltip = function() return {"child"} end} }} end)
frame.on_update(function(update) tooltip.update(update) end)
"#,
        TooltipsConfig {
            delay: 0.3,
            lock: "timer",
            lock_timer: 1.0,
        },
    );
    for _ in 0..19 {
        readout.update(
            800,
            600,
            Some(pointer_packet("timer_target", 32.0, Vec::new())),
        );
    }
    assert!(
        readout
            .entries()
            .iter()
            .any(|entry| entry.contains("ui/theme/cut3_tl_fill.png"))
    );
    assert!(
        !readout
            .tints()
            .iter()
            .any(|entry| entry.ends_with("#f0a830")),
        "the bar is empty when the panel opens"
    );
    for _ in 0..31 {
        readout.update(
            800,
            600,
            Some(pointer_packet("timer_target", 32.0, Vec::new())),
        );
    }
    let tints = readout.tints();
    let half_bar = tints
        .iter()
        .rev()
        .find(|entry| entry.ends_with("#f0a830"))
        .expect("the half-filled bar");
    let bar_id = half_bar.split_whitespace().nth(1).unwrap();
    let entries = readout.entries();
    let geometry = entries
        .iter()
        .rev()
        .find(|entry| {
            entry.starts_with(&format!("create {bar_id} "))
                || entry.starts_with(&format!("set_rect {bar_id} "))
        })
        .expect("bar geometry");
    let half_width = geometry
        .split_whitespace()
        .nth(if geometry.starts_with("create ") {
            5
        } else {
            4
        })
        .unwrap()
        .parse::<i64>()
        .unwrap();
    let panel = tooltip_panel_rect(&readout).expect("the unlocked tooltip panel");
    let panel_width = panel.2 / 2;
    assert_eq!(
        half_width,
        ((panel_width - 1) / 2) * 2,
        "at 0.5 s the fill is exactly half the inner width: {half_bar}, {geometry}, panel={panel:?}"
    );
    for _ in 0..25 {
        readout.update(
            800,
            600,
            Some(pointer_packet("timer_target", 32.0, Vec::new())),
        );
    }
    let before_leave = readout.entries().len();
    readout.update(800, 600, Some(pointer_packet("outside", 32.0, Vec::new())));
    assert!(
        readout.entries()[before_leave..]
            .iter()
            .any(|entry| entry.starts_with("destroy q")),
        "leaving at 0.9 s closes"
    );
}

#[test]
fn span_hit_keys_are_unique_for_multiple_spans_and_ambiguous_old_slots() {
    let mut readout = Readout::script_with_tooltips(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
pointer.register("target", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("target", {{x = 20, y = 20, width = 80, height = 24}})
local function span(text) return {text = text, tooltip = function() return {"child"} end} end
local lines = {
  {span("a"), span("b")},
  {span("c"), span("d")},
}
tooltip.attach("target", function() return lines end)
frame.on_update(function(update) tooltip.update(update) end)
"#,
        TooltipsConfig {
            delay: 0.0,
            lock: "timer",
            lock_timer: 1.0,
        },
    );
    for _ in 0..64 {
        readout.update(800, 600, Some(pointer_packet("target", 32.0, Vec::new())));
    }
    let keys = current_hits(&readout.entries(), "tooltip_span_");
    assert_eq!(
        keys.len(),
        4,
        "two lines with two spans publish four keys: {keys:?}"
    );
    assert_eq!(
        keys.keys().collect::<std::collections::BTreeSet<_>>().len(),
        4
    );
}

#[test]
fn span_keys_do_not_alias_line_one_span_twelve_and_line_eleven_span_two() {
    let mut readout = Readout::script_with_tooltips(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
pointer.register("target", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("target", {{x = 20, y = 20, width = 80, height = 24}})
local function span(text) return {text = text, tooltip = function() return {"child"} end} end
local lines = {}
lines[1] = {}
for index = 1, 12 do lines[1][index] = span("first " .. index) end
for index = 2, 10 do lines[index] = "plain " .. index end
lines[11] = {span("eleven one"), span("eleven two")}
lines[12] = "plain twelve"
tooltip.attach("target", function() return lines end)
frame.on_update(function(update) tooltip.update(update) end)
"#,
        TooltipsConfig {
            delay: 0.0,
            lock: "timer",
            lock_timer: 1.0,
        },
    );
    for _ in 0..64 {
        readout.update(800, 600, Some(pointer_packet("target", 32.0, Vec::new())));
    }
    let ordered: Vec<_> = readout
        .entries()
        .iter()
        .filter_map(|entry| entry.strip_prefix("set_hit "))
        .filter_map(|entry| entry.split_whitespace().next())
        .filter(|key| key.starts_with("tooltip_span_"))
        .fold(Vec::<String>::new(), |mut keys, key| {
            if !keys.iter().any(|existing| existing == key) {
                keys.push(key.to_owned());
            }
            keys
        });
    assert_eq!(
        ordered.len(),
        14,
        "twelve spans on line 1 and two on line 11"
    );
    assert_ne!(
        ordered[11], ordered[13],
        "line 1 span 12 differs from line 11 span 2"
    );
}

#[test]
fn span_hit_ids_stay_bounded_after_a_large_panel_serial_and_many_rows_and_spans() {
    let mut readout = Readout::script_with_tooltips_and_initial_serial(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
pointer.register("target", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("target", {{x = 20, y = 20, width = 80, height = 24}})
local function span(text) return {text = text, tooltip = function() return {"child"} end} end
local lines = {}
lines[1], lines[100] = {}, {}
for index = 1, 20 do
  lines[1][index] = span("first " .. index)
  lines[100][index] = span("last " .. index)
end
for index = 2, 99 do lines[index] = "row " .. index end
tooltip.attach("target", function() return lines end)
frame.on_update(function(update) tooltip.update(update) end)
"#,
        TooltipsConfig {
            delay: 0.0,
            lock: "timer",
            lock_timer: 1.0,
        },
        1_000_000_000_000_001,
    );
    for _ in 0..64 {
        readout.update(800, 600, Some(pointer_packet("target", 32.0, Vec::new())));
    }
    let panel = "tooltip_panel_1000000000000002";
    assert!(current_hits(&readout.entries(), "tooltip_panel_").contains_key(panel));
    let first = current_hits(&readout.entries(), "tooltip_span_");
    assert_eq!(first.len(), 20);
    assert!(first.keys().all(|key| ck_render_2d::valid_key(key)));
    readout.update(
        800,
        600,
        Some(pointer_packet(
            panel,
            32.0,
            vec![long_tooltip_pointer_event(
                "scroll",
                panel,
                Some(-100.0),
                Some("lines"),
            )],
        )),
    );
    let last = current_hits(&readout.entries(), "tooltip_span_");
    assert_eq!(last.len(), 20);
    assert!(last.keys().all(|key| ck_render_2d::valid_key(key)));
    assert!(
        first.keys().all(|key| !last.contains_key(key)),
        "retired keys are not reused"
    );
}

#[test]
fn a_timer_locked_tooltip_keeps_panel_and_span_hits() {
    let mut locked = Readout::script_with_tooltips(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
pointer.register("timer_target", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("timer_target", {{x = 20, y = 20, width = 80, height = 24}})
tooltip.attach("timer_target", function() return {{{text = "link", tooltip = function() return {"child"} end}}} end)
frame.on_update(function(update) tooltip.update(update) end)
"#,
        TooltipsConfig {
            delay: 0.3,
            lock: "timer",
            lock_timer: 1.0,
        },
    );
    for _ in 0..82 {
        locked.update(
            800,
            600,
            Some(pointer_packet("timer_target", 32.0, Vec::new())),
        );
    }
    assert_eq!(current_hits(&locked.entries(), "tooltip_panel_").len(), 1);
    assert_eq!(
        current_hits(&locked.entries(), "tooltip_span_").len(),
        1,
        "locked link publishes its own key"
    );
}
