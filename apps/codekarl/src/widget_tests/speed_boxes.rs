//! Icon buttons, speed boxes and time-bar date/theme widget tests.

use super::*;

#[test]
fn icon_buttons_precreate_all_icons_and_set_icon_only_retints_the_two_quads() {
    let readout = Readout::script(
        r#"
local button = require("lib.button")
local control = button.new{x = 10, y = 20, kind = "time_bar", icons = {"pause", "play"}}
window.record("mark")
control:set_icon("play")
window.record("mark")
control:set_icon("play")
window.record("mark")
local ok, message = pcall(control.set_icon, control, "rewind")
window.record(tostring(ok) .. " " .. tostring(message))
local ok2 = pcall(button.new, {x = 0, y = 0, kind = "time_bar", icons = {"pause", "rewind"}})
window.record(tostring(ok2))
"#,
    );
    let created: Vec<_> = readout
        .entries()
        .iter()
        .filter(|entry| entry.starts_with("create ") && entry.contains("ui/theme/icon_"))
        .cloned()
        .collect();
    assert_eq!(created.len(), 2, "{created:?}");
    assert!(created[0].contains("icon_pause.png"));
    assert!(created[1].contains("icon_play.png"));
    assert!(created[0].ends_with(" 14 24 14 22"), "{created:?}");
    assert!(created[1].ends_with(" 14 24 14 22"), "{created:?}");
    let ids: Vec<String> = created
        .iter()
        .map(|entry| entry.split_whitespace().nth(1).unwrap().to_owned())
        .collect();
    let tints = readout.tints();
    let first_mark = tints
        .iter()
        .position(|entry| entry == "record mark")
        .unwrap();
    let second_mark = tints
        .iter()
        .skip(first_mark + 1)
        .position(|entry| entry == "record mark")
        .unwrap()
        + first_mark
        + 1;
    let third_mark = tints
        .iter()
        .skip(second_mark + 1)
        .position(|entry| entry == "record mark")
        .unwrap()
        + second_mark
        + 1;
    assert_eq!(
        &tints[first_mark + 1..second_mark],
        [
            format!("set_tint {} #00000000", ids[0]),
            format!("set_tint {} #ece3cb", ids[1])
        ]
    );
    assert!(
        tints[second_mark + 1..third_mark].is_empty(),
        "same icon is a no-op"
    );
    assert!(
        readout
            .entries()
            .iter()
            .any(|entry| entry.contains("icon `rewind` is not in icons"))
    );
    assert!(
        readout
            .entries()
            .iter()
            .any(|entry| entry == "record false"),
        "unequal icon widths are refused before drawing"
    );
}

#[test]
fn speed_boxes_follow_simulation_state_and_only_changed_boxes_are_retinted() {
    {
        let scale = 2;
        for (speed, paused) in [
            (1, None),
            (3, None),
            (5, None),
            (3, Some(crate::game::slot::PauseReason::Player)),
        ] {
            let mut readout = Readout::new("");
            readout.deliver(&crate::readout_tests::snapshot(14, speed, paused));
            let expected: Vec<String> = (1..=5)
                .map(|index| {
                    if index <= speed {
                        "#a71d17"
                    } else {
                        "#00000000"
                    }
                    .to_owned()
                })
                .collect();
            assert_eq!(
                speed_inner_tints(&readout, scale),
                expected,
                "P={scale}, speed={speed}, paused={paused:?}"
            );
            let outlines: Vec<_> = readout
                .entries()
                .into_iter()
                .filter(|entry| {
                    entry.starts_with("create ") && entry.contains("ui/theme/speed_box.png")
                })
                .collect();
            assert_eq!(outlines.len(), 5, "{outlines:?}");
            assert!(outlines.iter().all(|entry| entry.ends_with(&format!(
                " {} {}",
                6 * scale,
                11 * scale
            ))));
            assert!(outlines.iter().all(|entry| {
                let quad = entry.split_whitespace().nth(1).unwrap();
                readout
                    .tints()
                    .iter()
                    .any(|tint| tint == &format!("create {quad} #ece3cb"))
            }));
        }
    }

    let mut readout = Readout::new("");
    readout.deliver(&crate::readout_tests::snapshot(14, 3, None));
    let before_pause = readout.tints().len();
    readout.deliver(&crate::readout_tests::snapshot(
        14,
        3,
        Some(crate::game::slot::PauseReason::Player),
    ));
    let pause_changes = &readout.tints()[before_pause..];
    assert_eq!(
        pause_changes.len(),
        2,
        "pause/play precreated icons are retinted: {pause_changes:?}"
    );
    assert_eq!(
        speed_inner_tints(&readout, 2),
        ["#a71d17", "#a71d17", "#a71d17", "#00000000", "#00000000"]
    );
    let before_speed = readout.tints().len();
    readout.deliver(&crate::readout_tests::snapshot(
        14,
        4,
        Some(crate::game::slot::PauseReason::Player),
    ));
    let changed = &readout.tints()[before_speed..];
    assert_eq!(
        changed.len(),
        1,
        "one newly filled box while paused: {changed:?}"
    );
    assert!(changed[0].ends_with(" #a71d17"), "{changed:?}");
    assert_eq!(
        speed_inner_tints(&readout, 2),
        ["#a71d17", "#a71d17", "#a71d17", "#a71d17", "#00000000"]
    );
}

fn speed_inner_tints(readout: &Readout, scale: i64) -> Vec<String> {
    let margin = if scale == 2 { 8 } else { 9 };
    let mut tints = BTreeMap::new();
    for entry in readout.tints() {
        let mut fields = entry.split_whitespace();
        if let Some("create" | "set_tint") = fields.next() {
            tints.insert(
                fields.next().unwrap().to_owned(),
                fields.next().unwrap().to_owned(),
            );
        }
    }
    let mut inner = vec![String::new(); 5];
    for entry in readout
        .entries()
        .iter()
        .filter(|entry| entry.contains("ui/theme/white.png"))
    {
        let fields: Vec<_> = entry.split_whitespace().collect();
        if fields.len() != 7
            || fields[5] != (2 * scale).to_string()
            || fields[6] != (7 * scale).to_string()
        {
            continue;
        }
        let x: i64 = fields[3].parse().unwrap();
        let y: i64 = fields[4].parse().unwrap();
        if let Some(index) = (0_usize..5).find(|index| {
            let index = i64::try_from(*index).unwrap();
            x == margin + (50 + index * 8) * scale && y == margin + 6 * scale
        }) {
            inner[index] = tints[fields[1]].clone();
        }
    }
    inner
}

#[test]
fn speed_boxes_click_their_named_speed_and_release_without_clicking_on_cancel_or_overflow() {
    use crate::game::controls::Control;

    for index in 1..=5 {
        let mut readout = Readout::new("");
        readout.deliver(&crate::readout_tests::snapshot(14, 3, None));
        let key = format!("speed_{index}");
        let hit = readout
            .entries()
            .into_iter()
            .find(|entry| entry.starts_with(&format!("set_hit {key} ")))
            .expect("the speed hit region");
        let rect: Vec<i64> = hit
            .split_whitespace()
            .skip(2)
            .map(|part| part.parse().expect("integer hit rectangle"))
            .collect();
        let (x, y) = (rect[0] + rect[2] / 2, rect[1] + rect[3] / 2);
        let event = |kind: &str, inside: bool| {
            ConfigValue::Table(BTreeMap::from([
                ("kind".to_owned(), ConfigValue::String(kind.to_owned())),
                ("key".to_owned(), ConfigValue::String(key.clone())),
                ("inside".to_owned(), ConfigValue::Bool(inside)),
                ("x".to_owned(), ConfigValue::Integer(x)),
                ("y".to_owned(), ConfigValue::Integer(y)),
            ]))
        };
        let packet = |events: Vec<ConfigValue>, overflow: bool| {
            ConfigValue::Table(BTreeMap::from([
                ("x".to_owned(), ConfigValue::Integer(x)),
                ("y".to_owned(), ConfigValue::Integer(y)),
                ("held".to_owned(), ConfigValue::Bool(false)),
                ("overflow".to_owned(), ConfigValue::Bool(overflow)),
                ("over".to_owned(), ConfigValue::String(key.clone())),
                ("events".to_owned(), ConfigValue::Array(events)),
            ]))
        };
        readout.update(
            800,
            600,
            Some(packet(vec![event("down", true), event("up", true)], false)),
        );
        assert_eq!(readout.controls(), [Control::Speed(index)]);
    }

    let mut readout = Readout::new("");
    readout.deliver(&crate::readout_tests::snapshot(14, 3, None));
    let key = "speed_4".to_owned();
    let event = |kind: &str, inside: bool| {
        ConfigValue::Table(BTreeMap::from([
            ("kind".to_owned(), ConfigValue::String(kind.to_owned())),
            ("key".to_owned(), ConfigValue::String(key.clone())),
            ("inside".to_owned(), ConfigValue::Bool(inside)),
            ("x".to_owned(), ConfigValue::Integer(120)),
            ("y".to_owned(), ConfigValue::Integer(20)),
        ]))
    };
    let packet = |events: Vec<ConfigValue>, overflow: bool| {
        ConfigValue::Table(BTreeMap::from([
            ("x".to_owned(), ConfigValue::Integer(120)),
            ("y".to_owned(), ConfigValue::Integer(20)),
            ("held".to_owned(), ConfigValue::Bool(false)),
            ("overflow".to_owned(), ConfigValue::Bool(overflow)),
            ("over".to_owned(), ConfigValue::String(key.clone())),
            ("events".to_owned(), ConfigValue::Array(events)),
        ]))
    };
    readout.update(
        800,
        600,
        Some(packet(vec![event("down", true), event("up", false)], false)),
    );
    assert!(
        readout.controls().is_empty(),
        "an up outside does not select a speed"
    );
    readout.update(
        800,
        600,
        Some(packet(
            vec![
                event("down", true),
                event("cancel", false),
                event("up", true),
            ],
            false,
        )),
    );
    assert!(readout.controls().is_empty(), "cancel ends the press");
    readout.update(
        800,
        600,
        Some(packet(vec![event("down", true), event("up", true)], true)),
    );
    assert!(
        readout.controls().is_empty(),
        "overflow makes every event ineligible"
    );
}

#[test]
fn speed_box_hover_recolors_its_outline_and_press_fills_its_inner_bar() {
    let mut readout = Readout::new("");
    readout.deliver(&crate::readout_tests::snapshot(14, 1, None));
    let key = "speed_2".to_owned();
    let outlines: Vec<_> = readout
        .entries()
        .into_iter()
        .filter(|entry| entry.contains("ui/theme/speed_box.png") && entry.starts_with("create "))
        .collect();
    assert_eq!(outlines.len(), 5);
    let outline_id = outlines[1].split_whitespace().nth(1).unwrap();
    let inner = readout
        .entries()
        .into_iter()
        .find(|entry| entry.ends_with("124 20 4 14") && entry.contains("ui/theme/white.png"))
        .expect("second speed's inner bar at scale two");
    let inner_id = inner.split_whitespace().nth(1).unwrap();
    let event = |kind: &str| {
        ConfigValue::Table(BTreeMap::from([
            ("kind".to_owned(), ConfigValue::String(kind.to_owned())),
            ("key".to_owned(), ConfigValue::String(key.clone())),
            ("inside".to_owned(), ConfigValue::Bool(true)),
            ("x".to_owned(), ConfigValue::Integer(126)),
            ("y".to_owned(), ConfigValue::Integer(27)),
        ]))
    };
    let packet = |events: Vec<ConfigValue>, held: bool| {
        ConfigValue::Table(BTreeMap::from([
            ("x".to_owned(), ConfigValue::Integer(126)),
            ("y".to_owned(), ConfigValue::Integer(27)),
            ("held".to_owned(), ConfigValue::Bool(held)),
            ("overflow".to_owned(), ConfigValue::Bool(false)),
            ("over".to_owned(), ConfigValue::String(key.clone())),
            ("events".to_owned(), ConfigValue::Array(events)),
        ]))
    };

    readout.update(800, 600, Some(packet(Vec::new(), false)));
    assert!(
        readout
            .tints()
            .contains(&format!("set_tint {outline_id} #a71d17")),
        "hover tints: {:?}",
        readout.tints()
    );
    readout.update(800, 600, Some(packet(vec![event("down")], true)));
    assert!(
        readout
            .tints()
            .contains(&format!("set_tint {inner_id} #a71d17"))
    );
}

#[test]
fn the_time_bar_date_has_no_transport_text_and_an_hour_change_replaces_only_its_glyph() {
    let formatted = Readout::script(
        r#"
local date = require("lib.time")
window.record(date.date({day = 9, month = 10, year = 768, hour = 14, speed = 3, paused = true}))
"#,
    );
    assert!(
        formatted
            .entries()
            .iter()
            .any(|entry| entry == "record 9 Oct 768 · 14:00")
    );

    let mut readout = Readout::new("");
    readout.deliver(&crate::readout_tests::snapshot(14, 3, None));
    let before = readout.entries().len();
    readout.deliver(&crate::readout_tests::snapshot(15, 3, None));
    let changed = &readout.entries()[before..];
    assert_eq!(changed.len(), 3, "one date glyph is replaced: {changed:?}");
    assert!(changed[0].starts_with("destroy "), "{changed:?}");
    assert!(
        changed[1] == "load ui/font/glyphs/U+0035.png",
        "{changed:?}"
    );
    assert!(
        changed[2].contains("ui/font/glyphs/U+0035.png"),
        "{changed:?}"
    );
}

#[test]
fn the_time_bar_theme_requires_both_speed_colours() {
    let readout = Readout::script(
        r##"
theme.kind = function() return {outline = "#000000", hot = "#ffffff"} end
local look = require("lib.theme")
local ok, message = pcall(look.kind, "time_bar")
window.record(tostring(ok) .. " " .. tostring(message))
theme.kind = function() return {outline = "#000000", hot = "#ffffff", speed_box = "#ece3cb"} end
local ok2, message2 = pcall(look.kind, "time_bar")
window.record(tostring(ok2) .. " " .. tostring(message2))
        "##,
    );
    let errors: Vec<_> = readout
        .entries()
        .into_iter()
        .filter(|entry| entry.starts_with("record false "))
        .collect();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(
        errors[0].contains("[kind.time_bar] missing `speed_box`"),
        "{errors:?}"
    );
    assert!(
        errors[1].contains("[kind.time_bar] missing `speed_fill`"),
        "{errors:?}"
    );
}
