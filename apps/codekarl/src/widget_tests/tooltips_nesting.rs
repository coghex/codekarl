//! Middle-mouse locking, nested tooltips, functional pointer classification and scrolled targets.

use super::*;

#[test]
fn middle_mouse_locks_with_a_false_key_but_disabled_and_timer_ignore_middle() {
    let script = r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
pointer.register("middle_target", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("middle_target", {{x = 20, y = 20, width = 80, height = 24}})
tooltip.attach("middle_target", function() return {"middle"} end)
frame.on_update(function(update) tooltip.update(update) end)
"#;
    let middle = ConfigValue::Table(BTreeMap::from([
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
    ]));
    let mut manual = Readout::script_with_tooltips(
        script,
        TooltipsConfig {
            delay: 0.3,
            lock: "middle_mouse",
            lock_timer: 1.0,
        },
    );
    for _ in 0..19 {
        manual.update(
            800,
            600,
            Some(pointer_packet("middle_target", 32.0, Vec::new())),
        );
    }
    assert!(
        !manual
            .tints()
            .iter()
            .any(|entry| entry.ends_with("#f0a830")),
        "middle_mouse has no unlocked bar"
    );
    manual.update(
        800,
        600,
        Some(pointer_packet("middle_target", 32.0, vec![middle.clone()])),
    );
    assert!(current_hits(&manual.entries(), "tooltip_panel_").len() == 1);
    assert!(
        manual
            .tints()
            .iter()
            .any(|entry| entry.ends_with("#f0a830")),
        "false-key middle press locks immediately"
    );

    for lock in ["timer", "disabled"] {
        let mut readout = Readout::script_with_tooltips(
            script,
            TooltipsConfig {
                delay: 0.3,
                lock,
                lock_timer: 1.0,
            },
        );
        for _ in 0..19 {
            readout.update(
                800,
                600,
                Some(pointer_packet("middle_target", 32.0, Vec::new())),
            );
        }
        readout.update(
            800,
            600,
            Some(pointer_packet("middle_target", 32.0, vec![middle.clone()])),
        );
        assert!(
            current_hits(&readout.entries(), "tooltip_panel_").is_empty(),
            "{lock} does not middle-lock"
        );
        if lock == "disabled" {
            for _ in 0..70 {
                readout.update(
                    800,
                    600,
                    Some(pointer_packet("middle_target", 32.0, Vec::new())),
                );
            }
            assert!(
                !readout
                    .tints()
                    .iter()
                    .any(|entry| entry.ends_with("#f0a830")),
                "disabled draws no bar"
            );
        }
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one nested scenario opens A/B/C then checks functional, descendant, map and Escape closing against that stack"
)]
fn nested_tooltips_reach_three_levels_and_click_rules_close_the_requested_depth() {
    let mut readout = Readout::script_with_tooltips(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
local windows = require("lib.window")
local key_window = windows.new{title = "Keep open", content_width = 100, content_height = 60}
window.record("frame_key " .. key_window.frame_key)
local button = require("lib.button")
local action_button = button.new{x = 200, y = 20, text = "OK", on_click = function() end}
window.record("action_button " .. action_button.key)
pointer.register("root", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("root", {{x = 20, y = 20, width = 80, height = 24}})
tooltip.define("A", function() return {{{text = "to B", class = "B", args = {}}}} end)
tooltip.define("B", function() return {{{text = "to C", class = "C", args = {}}}} end)
tooltip.define("C", function() return {"C body"} end)
tooltip.attach("root", {class = "A", args = {}})
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  tooltip.update(update)
  if update.pointer.over == "close_key" then
    window.record("key_close " .. tostring(windows.close_request("key")) .. " " .. tostring(key_window.closed))
  elseif update.pointer.over == "escape_top" then
    window.record("top " .. tostring(tooltip.close_top()))
  end
end)
"#,
        TooltipsConfig {
            delay: 0.3,
            lock: "timer",
            lock_timer: 1.0,
        },
    );
    for _ in 0..82 {
        readout.update(800, 600, Some(pointer_packet("root", 32.0, Vec::new())));
    }
    let root_spans = current_hits(&readout.entries(), "tooltip_span_");
    let a_span = root_spans.keys().next().unwrap().clone();
    for _ in 0..82 {
        readout.update(800, 600, Some(pointer_packet(&a_span, 52.0, Vec::new())));
    }
    let b_span = current_hits(&readout.entries(), "tooltip_span_")
        .keys()
        .find(|key| !root_spans.contains_key(*key))
        .unwrap()
        .clone();
    for _ in 0..82 {
        readout.update(800, 600, Some(pointer_packet(&b_span, 72.0, Vec::new())));
    }
    assert_eq!(
        current_hits(&readout.entries(), "tooltip_panel_").len(),
        3,
        "A, B, C are all locked"
    );

    let functional_key = records(&readout)
        .iter()
        .find_map(|record| record.strip_prefix("action_button "))
        .expect("the functional button key")
        .to_owned();
    let functional_down = pointer_event("down", Some(&functional_key), None);
    readout.update(
        800,
        600,
        Some(pointer_packet(
            &functional_key,
            202.0,
            vec![functional_down],
        )),
    );
    assert_eq!(
        current_hits(&readout.entries(), "tooltip_panel_").len(),
        3,
        "a functional press closes nothing"
    );

    let panel_down = pointer_event("down", Some("tooltip_panel_2"), None);
    readout.update(
        800,
        600,
        Some(pointer_packet("tooltip_panel_2", 45.0, vec![panel_down])),
    );
    let retained = current_hits(&readout.entries(), "tooltip_panel_");
    assert!(retained.contains_key("tooltip_panel_1") && retained.contains_key("tooltip_panel_2"));
    assert!(
        !retained.contains_key("tooltip_panel_3"),
        "a press on B closes only its child C"
    );

    let map_down = pointer_event("map_down", None, None);
    readout.update(
        800,
        600,
        Some(pointer_packet("outside", 400.0, vec![map_down])),
    );
    assert!(
        current_hits(&readout.entries(), "tooltip_panel_").is_empty(),
        "a map press closes all"
    );

    for _ in 0..82 {
        readout.update(800, 600, Some(pointer_packet("root", 32.0, Vec::new())));
    }
    readout.update(
        800,
        600,
        Some(pointer_packet("close_key", 400.0, Vec::new())),
    );
    assert!(
        readout
            .entries()
            .iter()
            .any(|entry| entry == "record key_close false false")
    );

    for _ in 0..82 {
        readout.update(800, 600, Some(pointer_packet("root", 32.0, Vec::new())));
    }
    let root_spans = current_hits(&readout.entries(), "tooltip_span_");
    let a_span = root_spans.keys().next().unwrap().clone();
    for _ in 0..82 {
        readout.update(800, 600, Some(pointer_packet(&a_span, 52.0, Vec::new())));
    }
    let b_span = current_hits(&readout.entries(), "tooltip_span_")
        .keys()
        .find(|key| !root_spans.contains_key(*key))
        .unwrap()
        .clone();
    for _ in 0..82 {
        readout.update(800, 600, Some(pointer_packet(&b_span, 72.0, Vec::new())));
    }
    assert_eq!(current_hits(&readout.entries(), "tooltip_panel_").len(), 3);
    for _ in 0..4 {
        readout.update(
            800,
            600,
            Some(pointer_packet("escape_top", 400.0, Vec::new())),
        );
    }
    let entries = readout.entries();
    let closes: Vec<_> = entries
        .iter()
        .filter(|entry| entry.starts_with("record top "))
        .map(String::as_str)
        .collect();
    assert_eq!(
        &closes[closes.len() - 4..],
        [
            "record top true",
            "record top true",
            "record top true",
            "record top false"
        ]
    );

    for _ in 0..82 {
        readout.update(800, 600, Some(pointer_packet("root", 32.0, Vec::new())));
    }
    let root_spans = current_hits(&readout.entries(), "tooltip_span_");
    let a_span = root_spans
        .keys()
        .next()
        .expect("the reopened A link")
        .clone();
    for _ in 0..82 {
        readout.update(800, 600, Some(pointer_packet(&a_span, 52.0, Vec::new())));
    }
    let b_span = current_hits(&readout.entries(), "tooltip_span_")
        .keys()
        .find(|key| !root_spans.contains_key(*key))
        .expect("the nested B link")
        .clone();
    for _ in 0..82 {
        readout.update(800, 600, Some(pointer_packet(&b_span, 72.0, Vec::new())));
    }
    assert_eq!(current_hits(&readout.entries(), "tooltip_panel_").len(), 3);
    let all_records = records(&readout);
    let frame_key = all_records
        .iter()
        .find_map(|record| record.strip_prefix("frame_key "))
        .expect("the window frame key")
        .to_owned();
    readout.update(
        800,
        600,
        Some(pointer_packet(
            &frame_key,
            400.0,
            vec![pointer_event("down", Some(&frame_key), None)],
        )),
    );
    assert!(
        current_hits(&readout.entries(), "tooltip_panel_").is_empty(),
        "a keyed non-functional frame press closes every open tooltip"
    );
}

#[test]
fn pointer_functional_matches_each_actionable_widget_and_rejects_passive_regions() {
    let readout = Readout::script(
        r#"
local pointer = require("lib.pointer")
local window_api = require("lib.window")
local button = require("lib.button")
local list = require("lib.list")
local cards = require("lib.cards")
local tabs = require("lib.tabs")
local down = {kind = "down", inside = true}
local w = window_api.new{title = "Test", content_width = 160, content_height = 120}
local fixed = window_api.new{title = "Fixed", fixed = true, draggable = false, content_width = 100, content_height = 60}
local fixed_action = window_api.new{title = "Action", fixed = true, draggable = false, on_title_click = function() end, content_width = 100, content_height = 60}
local b_yes = button.new{x = 300, y = 20, text = "yes", on_click = function() end}
local b_no = button.new{x = 300, y = 50, text = "no"}
local rows = list.new{window = w, x = 0, y = 0, width = 100, rows = 1, items = {"row"}, on_select = function() end}
local passive_rows = list.new{window = w, x = 0, y = 30, width = 100, rows = 1, items = {"row"}}
local cards_widget = cards.new{window = w, x = 0, y = 60, width = 100, height = 20, gap = 1, items = {
  {height = 10, draw = function() return {} end, on_click = function() end},
  {height = 10, draw = function() return {} end},
}}
local tabs_widget = tabs.new{window = w, items = {{key = "one", label = "One"}, {key = "two", label = "Two"}}}
assert(pointer.functional(b_yes.key, down))
assert(not pointer.functional(b_no.key, down))
assert(pointer.functional(rows.row_keys[1], down))
assert(not pointer.functional(passive_rows.area_key, down))
local card_click, card_passive = false, false
for key in pairs(cards_widget.item_keys) do
  if key:match("_1_1$") then card_click = pointer.functional(key, down) end
  if key:match("_1_2$") then card_passive = pointer.functional(key, down) end
end
assert(card_click and not card_passive)
assert(pointer.functional(tabs_widget.buttons[1].key, down))
assert(pointer.functional(w.title_key, down) and not pointer.functional(w.frame_key, down))
assert(not pointer.functional(fixed.title_key, down) and pointer.functional(fixed_action.title_key, down))
assert(pointer.functional(w.close_button.key, down))
window.record("functional contract passed")
"#,
    );
    assert!(
        readout
            .entries()
            .iter()
            .any(|entry| entry == "record functional contract passed")
    );
}

#[test]
fn a_text_tab_has_its_full_label_as_a_tooltip_only_while_it_shows_a_shorter_one() {
    let readout = Readout::script(
        r#"
local tooltip = require("lib.tooltip")
local tips = {}
local label, detach = tooltip.label, tooltip.detach
tooltip.label = function(key, words) tips[key] = words; return label(key, words) end
tooltip.detach = function(key) tips[key] = nil; return detach(key) end
local window_api = require("lib.window")
local tabs = require("lib.tabs")
local items = {
  {key = "one", label = "a long first label", short = "first", tiny = "f"},
  {key = "own", label = "another long label", short = "other", tiny = "o", label_tooltip = false},
  {key = "same", label = "same", tiny = "s"},
  {key = "icon", icon = "location", tooltip = "places"},
}
local function check(row, tier, one, same, step)
  local got = {row.tier, tips[row.buttons[1].key], tips[row.buttons[2].key], tips[row.buttons[3].key], tips[row.buttons[4].key]}
  local wanted = {tier, one, nil, same, "places"}
  for index = 1, 5 do
    if got[index] ~= wanted[index] then
      window.record(step .. " " .. index .. ": got " .. tostring(got[index]) .. ", wanted " .. tostring(wanted[index]))
    end
  end
end
local w = window_api.new{title = "", content_width = 800, content_height = 120}
local title = tabs.new{window = w, items = items}
local body = tabs.new{window = w, items = items, body = {x = 0, y = 0, width = 800}}
local full = "a long first label"
local tiny = tabs.reserved(items)
local short = tabs.reserved{{label = "first"}, {label = "other"}, {label = "same"}, {icon = "location"}}
check(title, 1, nil, nil, "title full")
w:set_content_size(tiny, 120)
check(title, 3, full, "same", "title tiny")
w:set_content_size(800, 120)
check(title, 1, nil, nil, "title full again")
body:place_in_body(0, 0, short)
check(body, 2, full, nil, "body short")
body:set_labels("one", "a new first label", "first")
check(body, 2, "a new first label", nil, "body relabelled short")
body:set_labels("one", "first")
check(body, 2, nil, nil, "body relabelled whole")
body:place_in_body(0, 0, 800)
body:set_labels("one", full, "first")
check(body, 1, nil, nil, "body relabelled full")
window.record("tabs checked")
"#,
    );
    let records: Vec<String> = readout
        .entries()
        .into_iter()
        .filter(|entry| entry.starts_with("record ") && entry != "record mark")
        .collect();
    assert_eq!(records, ["record tabs checked"]);
}

#[test]
fn pointer_dispatch_classifies_a_press_before_its_widget_retires() {
    let readout = Readout::script(
        r#"
local pointer = require("lib.pointer")
local function register(key, can_act)
  local widget = {
    on_event = function(self, event)
      if event.kind == "down" then
        window.record(key .. " " .. tostring(event.functional))
        pointer.unregister(key)
      end
    end,
    on_hover = function() end,
    on_overflow = function() end,
  }
  if can_act then widget.functional = function() return true end end
  pointer.register(key, widget)
end
register("active", true)
register("passive", false)
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  window.record("missing " .. tostring(update.pointer.events[3].functional))
end)
"#,
    );
    let event = |key: &str| {
        ConfigValue::Table(BTreeMap::from([
            ("kind".to_owned(), ConfigValue::String("down".to_owned())),
            ("key".to_owned(), ConfigValue::String(key.to_owned())),
            ("x".to_owned(), ConfigValue::Float(10.0)),
            ("y".to_owned(), ConfigValue::Float(10.0)),
            ("inside".to_owned(), ConfigValue::Bool(true)),
        ]))
    };
    let pointer = ConfigValue::Table(BTreeMap::from([
        ("x".to_owned(), ConfigValue::Float(10.0)),
        ("y".to_owned(), ConfigValue::Float(10.0)),
        ("held".to_owned(), ConfigValue::Bool(true)),
        ("overflow".to_owned(), ConfigValue::Bool(false)),
        ("over".to_owned(), ConfigValue::String("active".to_owned())),
        (
            "events".to_owned(),
            ConfigValue::Array(vec![event("active"), event("passive"), event("missing")]),
        ),
    ]));
    let mut readout = readout;
    readout.update(800, 600, Some(pointer));
    let entries = readout.entries();
    assert!(
        entries.iter().any(|entry| entry == "record active true"),
        "{entries:?}"
    );
    assert!(
        entries.iter().any(|entry| entry == "record passive false"),
        "{entries:?}"
    );
    assert!(
        entries.iter().any(|entry| entry == "record missing false"),
        "{entries:?}"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one long-tooltip scroll scenario checks retained span keys across overlapping viewport rows"
)]
fn a_locked_long_tooltip_keeps_visible_line_targets_when_scrolled() {
    let mut readout = Readout::script(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
local key = "scroll_target"
pointer.register(key, {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit(key, {{x = 20, y = 20, width = 80, height = 24}})
local lines = {}
for index = 1, 20 do
  lines[index] = {{text = "line " .. index, class = "line", args = {index = index}}}
end
tooltip.define("long", function() return lines end)
tooltip.define("line", function(args) return {tostring(args.index)} end)
tooltip.attach(key, {class = "long", args = {}})
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  tooltip.update(update)
end)
"#,
    );
    let pointer = |over: &str, events: Vec<ConfigValue>| {
        ConfigValue::Table(BTreeMap::from([
            ("x".to_owned(), ConfigValue::Float(32.0)),
            ("y".to_owned(), ConfigValue::Float(28.0)),
            ("held".to_owned(), ConfigValue::Bool(false)),
            ("overflow".to_owned(), ConfigValue::Bool(false)),
            ("over".to_owned(), ConfigValue::String(over.to_owned())),
            ("events".to_owned(), ConfigValue::Array(events)),
        ]))
    };
    for _ in 0..82 {
        readout.update(800, 600, Some(pointer("scroll_target", Vec::new())));
    }
    let first_hits = current_hits(&readout.entries(), "tooltip_span_");
    assert_eq!(
        first_hits.len(),
        12,
        "one key per visible line: {first_hits:?}"
    );
    let scroll = ConfigValue::Table(BTreeMap::from([
        ("kind".to_owned(), ConfigValue::String("scroll".to_owned())),
        (
            "key".to_owned(),
            ConfigValue::String("tooltip_panel_1".to_owned()),
        ),
        ("x".to_owned(), ConfigValue::Float(32.0)),
        ("y".to_owned(), ConfigValue::Float(28.0)),
        ("inside".to_owned(), ConfigValue::Bool(true)),
        ("amount".to_owned(), ConfigValue::Integer(-3)),
        ("unit".to_owned(), ConfigValue::String("lines".to_owned())),
    ]));
    readout.update(800, 600, Some(pointer("tooltip_panel_1", vec![scroll])));
    let scrolled = current_hits(&readout.entries(), "tooltip_span_");
    let overlap: Vec<_> = first_hits
        .keys()
        .filter(|key| scrolled.contains_key(*key))
        .collect();
    assert_eq!(
        overlap.len(),
        9,
        "the nine still-visible lines keep their keys: {scrolled:?}"
    );
    assert_eq!(scrolled.len(), 12);
    let line_fourteen = scrolled
        .keys()
        .find(|key| !first_hits.contains_key(*key))
        .expect("newly visible rows receive span keys")
        .clone();
    let before_y = scrolled[&line_fourteen]
        .split_whitespace()
        .nth(1)
        .unwrap()
        .to_owned();
    let second_scroll = ConfigValue::Table(BTreeMap::from([
        ("kind".to_owned(), ConfigValue::String("scroll".to_owned())),
        (
            "key".to_owned(),
            ConfigValue::String("tooltip_panel_1".to_owned()),
        ),
        ("x".to_owned(), ConfigValue::Float(32.0)),
        ("y".to_owned(), ConfigValue::Float(28.0)),
        ("inside".to_owned(), ConfigValue::Bool(true)),
        ("amount".to_owned(), ConfigValue::Integer(-3)),
        ("unit".to_owned(), ConfigValue::String("lines".to_owned())),
    ]));
    readout.update(
        800,
        600,
        Some(pointer("tooltip_panel_1", vec![second_scroll])),
    );
    let scrolled_again = current_hits(&readout.entries(), "tooltip_span_");
    assert!(
        scrolled_again.contains_key(&line_fourteen),
        "line 14 retains its key: {scrolled_again:?}"
    );
    let after_y = scrolled_again[&line_fourteen]
        .split_whitespace()
        .nth(1)
        .unwrap();
    assert_ne!(before_y, after_y, "the retained key moves with its line");

    let point_scroll = |amount: f64| {
        ConfigValue::Table(BTreeMap::from([
            ("kind".to_owned(), ConfigValue::String("scroll".to_owned())),
            (
                "key".to_owned(),
                ConfigValue::String("tooltip_panel_1".to_owned()),
            ),
            ("x".to_owned(), ConfigValue::Float(32.0)),
            ("y".to_owned(), ConfigValue::Float(28.0)),
            ("inside".to_owned(), ConfigValue::Bool(true)),
            ("amount".to_owned(), ConfigValue::Float(amount)),
            ("unit".to_owned(), ConfigValue::String("points".to_owned())),
        ]))
    };
    let before_fraction = current_hits(&readout.entries(), "tooltip_span_");
    for _ in 0..2 {
        readout.update(
            800,
            600,
            Some(pointer("tooltip_panel_1", vec![point_scroll(-1.5)])),
        );
    }
    assert_eq!(
        current_hits(&readout.entries(), "tooltip_span_"),
        before_fraction,
        "two -1.5 point scrolls carry a fraction without moving a row"
    );
    for _ in 0..10 {
        readout.update(
            800,
            600,
            Some(pointer("tooltip_panel_1", vec![point_scroll(-1.5)])),
        );
    }
    let one_row = current_hits(&readout.entries(), "tooltip_span_");
    assert_eq!(
        one_row.len(),
        12,
        "one-row scroll retains the visible span count"
    );
    readout.update(
        800,
        600,
        Some(pointer(
            "tooltip_panel_1",
            vec![ConfigValue::Table(BTreeMap::from([
                ("kind".to_owned(), ConfigValue::String("scroll".to_owned())),
                (
                    "key".to_owned(),
                    ConfigValue::String("tooltip_panel_1".to_owned()),
                ),
                ("x".to_owned(), ConfigValue::Float(32.0)),
                ("y".to_owned(), ConfigValue::Float(28.0)),
                ("inside".to_owned(), ConfigValue::Bool(true)),
                ("amount".to_owned(), ConfigValue::Integer(-500)),
                ("unit".to_owned(), ConfigValue::String("lines".to_owned())),
            ]))],
        )),
    );
    assert_eq!(current_hits(&readout.entries(), "tooltip_span_").len(), 12);
}
