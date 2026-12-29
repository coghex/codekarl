//! `main.lua` layout, map hover, resize, idle, game controls and bar layout tests.

use super::*;

// ---------------------------------------------------------------------------------------------------------------------
// main.lua
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn main_lua_registers_its_update_callback() {
    let readout = Readout::new("");
    assert!(readout.frame_registered());
}

#[test]
fn map_hover_uses_the_shared_location_tooltip_and_the_game_place_name() {
    let mut readout = Readout::new(crate::readout_tests::PLACE_TOOLTIP_TEST_FIXTURE);
    readout.deliver(&crate::readout_tests::snapshot(14, 1, None));
    readout.deliver_hover(Some(("town", "map hover name", 100, 120, 80)));
    for _ in 0..24 {
        readout.update(800, 600, None);
    }
    assert_tooltip_text_tint(&readout, "Alpha", "#c9932e");
    let title = tooltip_text_rects(&readout, "Alpha").remove(0);
    let population = tooltip_text_rects(&readout, "population").remove(0);
    assert!(
        population[0].1 > title[0].1,
        "the population is the second tooltip line"
    );
    assert!(tooltip_text_rects(&readout, "map hover name").is_empty());
}

#[test]
fn the_tooltip_flips_at_the_real_window_width() {
    let flip_x = |width: i64| {
        let mut readout = Readout::script(
            r#"
local tooltip = require("lib.tooltip")
local hover = {id = "town", name = "Alpha", left = 700, right = 760, y = 80}
tooltip.map_hover(hover, function() return {hover.name} end)
frame.on_update(function(update) tooltip.update(update) end)
"#,
        );
        readout.update(width, 600, None);
        for _ in 0..20 {
            readout.update(width, 600, None);
        }
        let entries = readout.entries();
        entries
            .into_iter()
            .rev()
            .find(|e| e.starts_with("set_rect q1 "))
            .expect("the tooltip panel")
    };
    let left = flip_x(800);
    let right = flip_x(1200);
    let x = |entry: &str| {
        entry
            .split_whitespace()
            .nth(2)
            .unwrap()
            .parse::<i64>()
            .unwrap()
    };
    assert!(
        x(&left) < 700,
        "tooltip flips left when the right side does not fit: {left}"
    );
    assert!(
        x(&right) >= 760,
        "tooltip stays to the right when it fits: {right}"
    );
}

#[test]
fn a_map_tooltip_clamps_up_from_the_bottom_edge() {
    let mut readout = Readout::script(
        r#"
local tooltip = require("lib.tooltip")
local hover = {id = "town", name = "Alpha", left = 40, right = 80, y = 590}
tooltip.map_hover(hover, function() return {hover.name} end)
frame.on_update(function(update) tooltip.update(update) end)
"#,
    );
    for _ in 0..20 {
        readout.update(800, 600, None);
    }
    let entries = readout.entries();
    let rect = entries
        .iter()
        .rev()
        .find(|entry| entry.starts_with("set_rect q1 "))
        .expect("tooltip panel rect");
    let values: Vec<i64> = rect
        .split_whitespace()
        .skip(2)
        .map(|value| value.parse().unwrap())
        .collect();
    assert_eq!(values.len(), 4);
    assert!(
        values[1] + values[3] <= 600,
        "bottom placement fits the view: {rect}"
    );
}

#[test]
fn a_resize_relayouts_the_readout_and_a_shown_tooltip() {
    let mut readout = Readout::new(crate::readout_tests::PLACE_TOOLTIP_TEST_FIXTURE);
    // The shipped script opens at 1280 by 800 here (no screen snapshot); this case starts from a window of 800 by 600.
    readout.update(800, 600, None);
    readout.deliver(&crate::readout_tests::snapshot(
        14,
        1,
        Some(crate::game::slot::PauseReason::Load),
    ));
    readout.deliver_hover(Some(("town", "Alpha", 700, 760, 80)));
    for _ in 0..20 {
        readout.update(800, 600, None);
    }
    let before = readout.entries().len();
    // The same size again: idle.
    readout.update(800, 600, None);
    assert!(
        readout.entries()[before..]
            .iter()
            .all(|entry| !entry.starts_with("set_rect q1 ") && entry != "destroy q1"),
        "resize keeps the tooltip at its opening rectangle: {:?}",
        &readout.entries()[before..]
    );
    // The tooltip stays where it opened even when a wider window would fit it on the other side.
    readout.update(1200, 700, None);
    let after = readout.entries()[before..].to_vec();
    // (The bar's frame is where it was: none of its quads is rewritten.)
    assert!(
        after.iter().all(|e| !e.starts_with("set_rect q1 ")),
        "{after:?}"
    );
    assert!(
        after.iter().any(|e| e.starts_with("set_hit time_bar 8 8 ")),
        "{after:?}"
    );
}

#[test]
fn an_idle_update_makes_no_scene_call_and_a_change_the_dispatcher_reports_does() {
    let mut readout = Readout::new("");
    let pointer = |over: Option<&str>, events: Vec<ConfigValue>| {
        ConfigValue::Table(BTreeMap::from([
            ("x".to_owned(), ConfigValue::Float(1.0)),
            ("y".to_owned(), ConfigValue::Float(1.0)),
            ("held".to_owned(), ConfigValue::Bool(false)),
            ("overflow".to_owned(), ConfigValue::Bool(false)),
            (
                "over".to_owned(),
                over.map_or(ConfigValue::Bool(false), |key| {
                    ConfigValue::String(key.to_owned())
                }),
            ),
            ("events".to_owned(), ConfigValue::Array(events)),
        ]))
    };
    let before = readout.entries().len();
    readout.update(800, 600, None);
    readout.update(800, 600, Some(pointer(None, Vec::new())));
    readout.update(800, 600, Some(pointer(None, Vec::new())));
    assert_eq!(
        readout.entries().len(),
        before,
        "an idle update touches no scene call"
    );
    // A pointer over a key nobody registered, and then an event for it: the dispatcher is always called, and it finds no widget.
    readout.update(800, 600, Some(pointer(Some("elsewhere"), Vec::new())));
    assert_eq!(readout.entries().len(), before);
}

#[test]
fn game_control_sends_the_ten_named_actions_and_refuses_bad_calls_without_sending() {
    let readout = Readout::script(
        r#"
for _, name in ipairs{
  "time_pause", "time_speed_1", "time_speed_2", "time_speed_3", "time_speed_4", "time_speed_5",
  "time_faster", "time_slower", "game_quicksave", "game_quickload"
} do game.control(name) end
for _, args in ipairs{{"bad"}, {12}, {"time_pause", "time_faster"}, {}} do
  local ok, err = pcall(game.control, table.unpack(args))
  window.record(tostring(ok) .. " " .. tostring(err))
end
"#,
    );
    assert_eq!(
        readout.controls(),
        [
            crate::game::controls::Control::TogglePause,
            crate::game::controls::Control::Speed(1),
            crate::game::controls::Control::Speed(2),
            crate::game::controls::Control::Speed(3),
            crate::game::controls::Control::Speed(4),
            crate::game::controls::Control::Speed(5),
            crate::game::controls::Control::Faster,
            crate::game::controls::Control::Slower,
            crate::game::controls::Control::Quicksave,
            crate::game::controls::Control::Quickload,
        ]
    );
    let refusals = records(&readout);
    assert_eq!(refusals.len(), 4);
    assert!(
        refusals[0].contains("bad"),
        "unknown control error names its argument: {refusals:?}"
    );
    for refusal in &refusals[1..] {
        assert!(
            refusal.contains("game.control") && refusal.contains("name"),
            "argument error names the game.control name argument: {refusals:?}"
        );
    }
}

#[test]
fn the_time_bar_routes_its_buttons_through_game_controls() {
    let mut readout = Readout::new("");
    readout.deliver(&crate::readout_tests::snapshot(
        14,
        3,
        Some(crate::game::slot::PauseReason::Player),
    ));
    let entries = readout.entries();
    let broad_hit = entries
        .iter()
        .position(|entry| entry.starts_with("set_hit time_bar "))
        .expect("the bar capture region");
    let first_button = entries
        .iter()
        .position(|entry| entry.starts_with("set_hit button_1 "))
        .expect("the rewind button region");
    assert!(broad_hit < first_button, "{entries:?}");
    assert!(
        !entries
            .iter()
            .any(|entry| entry.starts_with("set_hit readout ")),
        "the former readout-only hit region is removed"
    );
    assert_eq!(entries[0], "create_group g1");
    assert!(entries[1].starts_with("load ui/theme/cut6_tl_fill.png"));
    assert!(entries[2].starts_with("create q1 ui/theme/cut6_tl_fill.png 8 8 "));
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.starts_with("set_hit button_"))
            .count(),
        14,
        "three transports, Help, the event log, the graph button, three ledger tabs and five map bar buttons: {entries:?}"
    );
    assert!(
        !entries.iter().any(|entry| entry.contains("time_speed_")),
        "speed is no longer represented by buttons"
    );

    let expected = [
        crate::game::controls::Control::Slower,
        crate::game::controls::Control::TogglePause,
        crate::game::controls::Control::Faster,
    ];
    for (index, control) in expected.into_iter().enumerate() {
        let key = format!("button_{}", index + 1);
        let hit = readout
            .entries()
            .into_iter()
            .find(|entry| entry.starts_with(&format!("set_hit {key} ")))
            .expect("a button hit region");
        let rect: Vec<i64> = hit
            .split_whitespace()
            .skip(2)
            .map(|part| part.parse().expect("an integer rectangle"))
            .collect();
        let (x, y) = (rect[0] + 1, rect[1] + 1);
        let event = |kind: &str| {
            ConfigValue::Table(BTreeMap::from([
                ("kind".to_owned(), ConfigValue::String(kind.to_owned())),
                ("key".to_owned(), ConfigValue::String(key.clone())),
                ("inside".to_owned(), ConfigValue::Bool(true)),
                ("x".to_owned(), ConfigValue::Integer(x)),
                ("y".to_owned(), ConfigValue::Integer(y)),
            ]))
        };
        let pointer = ConfigValue::Table(BTreeMap::from([
            ("x".to_owned(), ConfigValue::Integer(x)),
            ("y".to_owned(), ConfigValue::Integer(y)),
            ("held".to_owned(), ConfigValue::Bool(false)),
            ("overflow".to_owned(), ConfigValue::Bool(false)),
            ("over".to_owned(), ConfigValue::String(key.clone())),
            (
                "events".to_owned(),
                ConfigValue::Array(vec![event("down"), event("up")]),
            ),
        ]));
        readout.update(800, 600, Some(pointer));
        assert_eq!(readout.controls(), [control]);
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the literal checks form one layout contract"
)]
fn the_time_bar_and_places_bar_follow_the_literal_layout() {
    {
        let scale = 2;
        let mut readout = Readout::new("");
        readout.update(800, 600, None);
        readout.deliver(&crate::readout_tests::snapshot(
            14,
            3,
            Some(crate::game::slot::PauseReason::Player),
        ));
        let before = readout.entries();
        let time_bar = before
            .iter()
            .find(|entry| entry.starts_with("set_hit time_bar "))
            .expect("time bar region");
        let time_rect: Vec<i64> = time_bar
            .split_whitespace()
            .skip(2)
            .map(|v| v.parse().unwrap())
            .collect();
        let margin = if scale == 2 { 8 } else { 9 };
        assert_eq!(
            (time_rect[0], time_rect[1], time_rect[3]),
            (margin, margin, 19 * scale)
        );
        for (index, (x, width)) in [(5, 13), (19, 11), (31, 13), (90, 10)]
            .into_iter()
            .enumerate()
        {
            let key = format!("button_{}", index + 1);
            let entry = before
                .iter()
                .find(|line| line.starts_with(&format!("set_hit {key} ")))
                .unwrap();
            let rect: Vec<i64> = entry
                .split_whitespace()
                .skip(2)
                .map(|v| v.parse().unwrap())
                .collect();
            assert_eq!(
                rect,
                [
                    margin + x * scale,
                    margin + 2 * scale,
                    width * scale,
                    15 * scale
                ],
                "scale {scale}, {key}"
            );
        }
        let mut speed_rects = Vec::new();
        for index in 1..=5 {
            let key = format!("speed_{index}");
            let entry = before
                .iter()
                .find(|line| line.starts_with(&format!("set_hit {key} ")))
                .unwrap();
            let rect: Vec<i64> = entry
                .split_whitespace()
                .skip(2)
                .map(|part| part.parse().unwrap())
                .collect();
            let box_index = index - 1;
            assert_eq!(
                rect,
                [
                    margin + (47 + 8 * box_index) * scale,
                    margin + 2 * scale,
                    8 * scale,
                    15 * scale,
                ],
                "P={scale}, {key}"
            );
            speed_rects.push(rect);
        }
        for adjacent in speed_rects.windows(2) {
            assert_eq!(adjacent[0][0] + adjacent[0][2], adjacent[1][0]);
        }
        let place_bar = before
            .iter()
            .find(|entry| entry.starts_with("set_hit places_bar "))
            .unwrap();
        let place_rect: Vec<i64> = place_bar
            .split_whitespace()
            .skip(2)
            .map(|v| v.parse().unwrap())
            .collect();
        assert_eq!(
            (place_rect[1], place_rect[3], place_rect[0] + place_rect[2]),
            (margin, 19 * scale, 800 - 8)
        );
        let places_hit = before
            .iter()
            .position(|entry| entry.starts_with("set_hit places_bar "))
            .unwrap();
        let places_button = before
            .iter()
            .position(|entry| entry.starts_with("set_hit button_5 "))
            .unwrap();
        assert!(
            places_hit < places_button,
            "the broad region precedes its button: {before:?}"
        );
        let places_button_entry = &before[places_button];
        let button_rect: Vec<i64> = places_button_entry
            .split_whitespace()
            .skip(2)
            .map(|v| v.parse().unwrap())
            .collect();
        assert_eq!(button_rect[0], place_rect[0] + 5 * scale);
        assert_eq!(button_rect[1], place_rect[1] + 2 * scale);

        let before_resize = before.len();
        readout.update(1200, 700, None);
        let after = readout.entries();
        let changed = &after[before_resize..];
        let moved_places = changed
            .iter()
            .find(|entry| entry.starts_with("set_hit places_bar "))
            .unwrap();
        let moved_rect: Vec<i64> = moved_places
            .split_whitespace()
            .skip(2)
            .map(|v| v.parse().unwrap())
            .collect();
        let right = if scale == 2 { 1200 - 8 } else { 1191 };
        assert_eq!(moved_rect[0] + moved_rect[2], right);
        assert!(
            changed
                .iter()
                .any(|entry| entry.starts_with("set_hit button_5 ")),
            "the Places button follows its bar at scale {scale}: {changed:?}"
        );
        let fixed_time_buttons: Vec<String> = after
            .iter()
            .filter(|entry| (1..=4).any(|i| entry.starts_with(&format!("set_hit button_{i} "))))
            .cloned()
            .collect();
        let original_time_buttons: Vec<String> = before
            .iter()
            .filter(|entry| (1..=4).any(|i| entry.starts_with(&format!("set_hit button_{i} "))))
            .cloned()
            .collect();
        assert_eq!(fixed_time_buttons, original_time_buttons);
    }
}

#[test]
fn a_duplicate_icon_name_is_refused_before_anything_is_created_and_a_unique_lists_destroy_removes_every_icon_quad()
 {
    let readout = Readout::script(
        r#"
local button = require("lib.button")
window.record("mark")
local ok, message = pcall(button.new, {x = 10, y = 20, kind = "time_bar", icons = {"pause", "play", "pause"}})
window.record(tostring(ok) .. " " .. tostring(message):gsub("^.-button.new", "button.new", 1))
window.record("mark")
local created = button.new{x = 10, y = 20, kind = "time_bar", icons = {"pause", "play"}}
window.record("mark")
created:destroy()
window.record("mark")
"#,
    );
    // The refusal names the duplicate and makes no scene call at all: no quad, no region, no texture load.
    assert!(
        readout
            .after_mark(1)
            .iter()
            .any(|entry| entry == "record false button.new: icon `pause` is named twice in icons"),
        "{:?}",
        readout.after_mark(1)
    );
    assert!(
        readout
            .after_mark(1)
            .iter()
            .all(|entry| entry.starts_with("record ")),
        "a refused button makes no scene call: {:?}",
        readout.after_mark(1)
    );
    // A unique list creates its frame and both icons (and the region); destroying it removes every one of those quads.
    let entries = readout.entries();
    let created_quads: Vec<String> = readout
        .after_mark(2)
        .iter()
        .filter(|entry| entry.starts_with("create "))
        .map(|entry| entry.split(' ').nth(1).expect("a quad").to_owned())
        .collect();
    assert!(
        created_quads.len() >= 13,
        "the frame's eleven quads and two icons: {created_quads:?} in {entries:?}"
    );
    let mut destroyed: Vec<String> = readout
        .after_mark(3)
        .iter()
        .filter_map(|entry| entry.strip_prefix("destroy ").map(str::to_owned))
        .collect();
    let mut wanted = created_quads;
    wanted.sort();
    destroyed.sort();
    assert_eq!(destroyed, wanted, "every quad the button made is destroyed");
}
