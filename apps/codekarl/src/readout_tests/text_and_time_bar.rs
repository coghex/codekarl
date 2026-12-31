//! Readout window sizing, segmented text layout, UI group seam, and time bar stability tests.

use super::*;

#[test]
fn main_opens_at_the_kept_resolution_and_keeps_the_minimum_size() {
    let _readout = Readout::new_with_graphics(
        "assert(window.test_open_spec.width == 1920 and window.test_open_spec.height == 1200)\
         assert(window.test_open_spec.min_width == 1280 and window.test_open_spec.min_height == 800)",
        1920,
        1200,
    );
}

#[test]
fn setting_the_next_hour_replaces_one_quad_and_moves_none() {
    let readout = Readout::new(
        "local l = text.line(10, 20)\ntext.set(l, '14:00')\nwindow.record('mark')\ntext.set(l, '15:00')\nwindow.record('mark')",
    );
    // The first set: one quad for each of the five glyphs, at 2 points per font pixel (the colon is narrow, so the zeros come
    // at 14 and 20 font pixels).
    let first: Vec<String> = readout
        .entries()
        .into_iter()
        .take_while(|entry| entry != "record mark")
        .collect();
    assert_eq!(
        first
            .iter()
            .filter(|entry| entry.starts_with("create "))
            .count(),
        5,
        "{first:?}"
    );
    assert_eq!(first[0], "create_group g1");
    assert_eq!(first[1], "load ui/font/glyphs/U+0031.png");
    assert!(
        first.contains(&"create q1 ui/font/glyphs/U+0031.png 10 20 10 22".to_owned()),
        "{first:?}"
    );
    assert!(
        first.contains(&"create q4 ui/font/glyphs/U+0030.png 38 20 10 22".to_owned()),
        "{first:?}"
    );
    // The next hour changes one digit: that quad is replaced, and no other is touched.
    assert_eq!(
        readout.after_mark(1),
        [
            "destroy q2",
            "load ui/font/glyphs/U+0035.png",
            "create q6 ui/font/glyphs/U+0035.png 22 20 10 22",
        ]
    );
}

/// The live quads after replaying `entries`: quad name to (texture, x, y), in creation order of names.
fn replay_quads(entries: &[String]) -> BTreeMap<String, (String, i64, i64)> {
    let mut quads = BTreeMap::new();
    for entry in entries {
        let fields: Vec<&str> = entry.split_whitespace().collect();
        match fields.as_slice() {
            ["create", name, texture, x, y, ..] => {
                quads.insert(
                    (*name).to_owned(),
                    (
                        (*texture).to_owned(),
                        x.parse().expect("x"),
                        y.parse().expect("y"),
                    ),
                );
            }
            ["set_position", name, x, y] => {
                let quad = quads.get_mut(*name).expect("a live quad");
                quad.1 = x.parse().expect("x");
                quad.2 = y.parse().expect("y");
            }
            ["destroy", name] => {
                quads.remove(*name);
            }
            _ => {}
        }
    }
    quads
}

/// CK-324: the time bar's date is a segmented line (digits in one colour, the rest in another). A glyph created after the first
/// layout (a replaced digit, or a longer date) was placed at its fragment-local x, so it sat over the start of the readout and
/// stayed there. After every update the segmented line must be exactly the single-fragment layout of the same text: each glyph
/// once, at its cumulative place, digits in the number colour and the rest in the text colour.
#[test]
fn a_segmented_line_stays_laid_out_exactly_across_date_changes() {
    let dates = [
        "9 Oct 768 \u{b7} 14:00",
        "9 Oct 768 \u{b7} 15:00",
        "9 Oct 768 \u{b7} 23:00",
        "10 Oct 768 \u{b7} 00:00",
        "10 Oct 768 \u{b7} 01:00",
        "31 Dec 1768 \u{b7} 12:00",
        "9 Oct 768 \u{b7} 14:00",
    ];
    let mut script = String::from(
        "local theme = require('lib.theme')\n\
         local segmented = text.line(10, 20)\n\
         local reference = text.line(10, 60)\n\
         local function show(content)\n\
           text.set_segments(segmented, text.colour_numbers(content, theme.colour('text'), theme.colour('number')))\n\
           text.set(reference, content)\n\
           window.record('mark')\n\
         end\n",
    );
    for date in dates {
        script.push_str("show('");
        script.push_str(date);
        script.push_str("')\n");
    }
    let readout = Readout::new(&script);
    let entries = readout.entries();
    let tints = readout.tints();
    let marks: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.as_str() == "record mark")
        .map(|(index, _)| index)
        .collect();
    assert_eq!(marks.len(), dates.len(), "{entries:?}");
    let tint_marks: Vec<usize> = tints
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.as_str() == "record mark")
        .map(|(index, _)| index)
        .collect();
    assert_eq!(tint_marks.len(), dates.len(), "{tints:?}");
    for (step, date) in dates.iter().enumerate() {
        let quads = replay_quads(&entries[..marks[step]]);
        let line = |y: i64| -> Vec<(String, i64, String)> {
            let mut glyphs: Vec<(String, i64, String)> = quads
                .iter()
                .filter(|(_, quad)| quad.2 == y)
                .map(|(name, quad)| (quad.0.clone(), quad.1 - 10, name.clone()))
                .collect();
            glyphs.sort_by_key(|glyph| glyph.1);
            glyphs
        };
        let drawn = line(20);
        let wanted = line(60);
        let shape = |glyphs: &[(String, i64, String)]| -> Vec<(String, i64)> {
            glyphs.iter().map(|g| (g.0.clone(), g.1)).collect()
        };
        assert_eq!(
            shape(&drawn),
            shape(&wanted),
            "step {step} ({date}): the segmented line differs from the plain layout"
        );
        // Colours: replay the tints to this step.
        let mut colour = BTreeMap::new();
        for entry in &tints[..tint_marks[step]] {
            let fields: Vec<&str> = entry.split_whitespace().collect();
            if let ["create" | "set_tint", name, value] = fields.as_slice() {
                colour.insert((*name).to_owned(), (*value).to_owned());
            }
        }
        let mut digit_colours = BTreeSet::new();
        let mut other_colours = BTreeSet::new();
        for (texture, _, name) in &drawn {
            let is_digit = ('0'..='9')
                .any(|digit| texture.ends_with(&format!("U+{:04X}.png", u32::from(digit))));
            let value = colour.get(name).cloned().unwrap_or_default();
            if is_digit {
                digit_colours.insert(value);
            } else {
                other_colours.insert(value);
            }
        }
        assert_eq!(digit_colours.len(), 1, "step {step}: {digit_colours:?}");
        assert_eq!(other_colours.len(), 1, "step {step}: {other_colours:?}");
        assert_ne!(digit_colours, other_colours, "step {step}");
    }
}

#[test]
fn a_wider_glyph_moves_the_later_quads_and_replaces_nothing_else() {
    let readout = Readout::new(
        "local l = text.line(0, 0)\ntext.set(l, 'iab')\nwindow.record('mark')\ntext.set(l, 'mab')\nwindow.record('mark')",
    );
    assert_eq!(
        readout.after_mark(1),
        [
            "destroy q1",
            "load ui/font/glyphs/U+006D.png",
            "create q4 ui/font/glyphs/U+006D.png 0 0 10 22",
            "set_position q2 12 0",
            "set_position q3 24 0",
        ]
    );
}

#[test]
fn an_unchanged_string_makes_no_scene_call_and_a_shorter_one_destroys_the_tail() {
    let readout = Readout::new(
        "local l = text.line(0, 0)\ntext.set(l, 'abc')\nwindow.record('mark')\ntext.set(l, 'abc')\nwindow.record('mark')\ntext.set(l, 'a')\nwindow.record('mark')\ntext.set(l, 'a')\nwindow.record('mark')",
    );
    assert!(
        readout.after_mark(1).is_empty(),
        "{:?}",
        readout.after_mark(1)
    );
    assert_eq!(readout.after_mark(2), ["destroy q2", "destroy q3"]);
    assert!(readout.after_mark(3).is_empty());
}

#[test]
fn move_repositions_every_quad_once_and_the_same_position_makes_no_call() {
    let readout = Readout::new(
        "local l = text.line(0, 0)\ntext.set(l, 'ab')\nwindow.record('mark')\ntext.move(l, 6, 8)\nwindow.record('mark')\ntext.move(l, 6, 8)\nwindow.record('mark')\ntext.destroy(l)\nwindow.record('mark')",
    );
    assert_eq!(
        readout.after_mark(1),
        ["set_position q1 6 8", "set_position q2 18 8"]
    );
    assert!(readout.after_mark(2).is_empty());
    assert_eq!(readout.after_mark(3), ["destroy q1", "destroy q2"]);
}

#[test]
fn the_font_is_drawn_at_two_units_per_pixel() {
    let readout = Readout::new("local l = text.line(0, 0)\ntext.set(l, 'a')");
    assert!(
        readout
            .entries()
            .contains(&"create q1 ui/font/glyphs/U+0061.png 0 0 10 22".to_owned()),
        "{:?}",
        readout.entries()
    );
}

#[test]
fn ui_group_seam_keeps_the_registered_group_last_and_observes_exact_host_calls() {
    let readout = Readout::script(
        r#"
local ui = require("lib.ui")
local a = render.create_group()
local top = render.create_group()
local b = render.create_group()
ui.set_top_group(top)
ui.raise_groups({a, b})
ui.raise_groups({a, top, b})
ui.raise_groups({top, a})
ui.set_top_group(nil)
ui.raise_groups({a, b})
ui.set_top_group(top)
ui.create_group()
"#,
    );
    let calls = readout.observed_calls();
    let raises: Vec<Vec<String>> = calls
        .iter()
        .filter(|call| call.name == "render.raise_groups")
        .map(|call| {
            let [Some(ConfigValue::Array(groups))] = call.arguments.as_slice() else {
                panic!("raise_groups receives one group array: {call:?}");
            };
            groups
                .iter()
                .map(|group| match group {
                    ConfigValue::String(group) => group.clone(),
                    other => panic!("group alias: {other:?}"),
                })
                .collect()
        })
        .collect();
    assert_eq!(
        raises,
        vec![
            vec!["g1".to_owned(), "g3".to_owned(), "g2".to_owned()],
            vec!["g1".to_owned(), "g3".to_owned(), "g2".to_owned()],
            vec!["g1".to_owned(), "g2".to_owned()],
            vec!["g1".to_owned(), "g3".to_owned()],
            vec!["g2".to_owned()],
        ]
    );
    let create_positions: Vec<_> = calls
        .iter()
        .enumerate()
        .filter(|(_, call)| call.name == "render.create_group")
        .map(|(index, _)| index)
        .collect();
    let last_raise = calls
        .iter()
        .rposition(|call| call.name == "render.raise_groups")
        .expect("ui.create_group raises the registered overlay");
    assert_eq!(
        calls[last_raise].arguments,
        [Some(ConfigValue::Array(vec![ConfigValue::String(
            "g2".to_owned()
        ),]))]
    );
    assert_eq!(create_positions.len(), 4);
    assert!(create_positions[3] < last_raise);
    assert_eq!(calls[last_raise].name, "render.raise_groups");
}

#[test]
fn the_readout_format() {
    let readout = Readout::new(
        "local date = require('lib.time').date\n\
         window.record(date({year = 768, month = 10, day = 9, hour = 14}))\n\
         window.record(date({year = 768, month = 10, day = 9, hour = 14}))\n\
         window.record(date({year = 1, month = 1, day = 1, hour = 5}))\n\
         window.record(date({year = 9999, month = 12, day = 31, hour = 23}))",
    );
    let records: Vec<String> = readout
        .entries()
        .into_iter()
        .filter(|entry| entry.starts_with("record "))
        .collect();
    assert_eq!(
        records,
        [
            "record 9 Oct 768 · 14:00",
            "record 9 Oct 768 · 14:00",
            "record 1 Jan 1 · 05:00",
            "record 31 Dec 9999 · 23:00",
        ]
    );
}

fn snapshot_on(year: u16, month: u8, day: u8, hour: u8) -> SimSnapshot {
    let mut snapshot = snapshot(hour, 1, None);
    snapshot.date = ck_sim::Date {
        year,
        month,
        day,
        hour,
    };
    snapshot.tick = ck_sim::GameTime::from_date(snapshot.date).expect("a valid date");
    snapshot
}

/// The newest hit rectangle of `key`: x, y, width and height.
fn hit_rect(entries: &[String], key: &str) -> [i64; 4] {
    let line = entries
        .iter()
        .rev()
        .find(|entry| entry.starts_with(&format!("set_hit {key} ")))
        .unwrap_or_else(|| panic!("no hit area for {key}"));
    let numbers: Vec<i64> = line
        .split_whitespace()
        .skip(2)
        .map(|part| part.parse().expect("a number"))
        .collect();
    numbers.try_into().expect("one rectangle")
}

/// The x of each glyph drawn in the date's slot, from the left.
fn date_glyphs(entries: &[String]) -> Vec<i64> {
    let [x, y, width, _] = hit_rect(entries, "date_readout");
    let mut places: Vec<i64> = replay_quads(entries)
        .into_values()
        .filter(|(texture, left, top)| {
            texture.contains("ui/font/glyphs/") && *top == y && (x..x + width).contains(left)
        })
        .map(|(_, left, _)| left)
        .collect();
    places.sort_unstable();
    places
}

/// The glyphs of a three-digit year, the dot and the hour: `768·14:00`.
const YEAR_AND_HOUR: usize = 9;

/// CK-650: no area of the time bar is laid out again as the date changes, and only the day and month shift.
#[test]
fn nothing_in_the_time_bar_moves_through_a_year() {
    let mut readout = Readout::new("");
    readout.deliver(&snapshot_on(768, 1, 1, 14));
    let created = readout.entries();
    let glyphs = date_glyphs(&created);
    let fixed = glyphs[glyphs.len() - YEAR_AND_HOUR..].to_vec();
    for month in 1..=12 {
        let last = ck_sim::days_in_month(768, month).expect("a month");
        for day in [1, 9, 10, last] {
            readout.deliver(&snapshot_on(768, month, day, 14));
            let entries = readout.entries();
            let glyphs = date_glyphs(&entries);
            // The day, three letters of the month, then the year and hour.
            assert_eq!(
                glyphs.len(),
                if day < 10 { 1 } else { 2 } + 3 + YEAR_AND_HOUR,
                "{day}/{month}"
            );
            assert_eq!(
                glyphs[glyphs.len() - YEAR_AND_HOUR..],
                fixed,
                "the year and hour on {day}/{month}"
            );
        }
    }
    let later = &readout.entries()[created.len()..];
    assert!(
        !later
            .iter()
            .any(|entry| entry.starts_with("set_hit ") || entry.starts_with("set_rect ")),
        "an area was published again: {later:?}"
    );
}

/// CK-650: the bar widens by one digit at the year 1000, and the date still ends 3 UI pixels before the event log's button.
#[test]
fn the_time_bar_widens_by_one_digit_at_the_year_1000() {
    const P: i64 = 2;
    const DIGIT: i64 = 6 * P;
    let mut readout = Readout::new("");
    let mut widths = Vec::new();
    for snapshot in [snapshot_on(999, 12, 31, 23), snapshot_on(1000, 1, 1, 0)] {
        readout.deliver(&snapshot);
        let entries = readout.entries();
        let bar = hit_rect(&entries, "time_bar");
        let slot = hit_rect(&entries, "date_readout");
        let event = hit_rect(&entries, "button_13");
        let graph = hit_rect(&entries, "button_14");
        // The last digit takes the last six pixels of the slot.
        assert_eq!(
            date_glyphs(&entries).last().copied(),
            Some(event[0] - 3 * P - DIGIT)
        );
        assert_eq!(slot[0] + slot[2] + 3 * P, event[0]);
        assert_eq!(slot[0] + slot[2] + 19 * P, graph[0]);
        assert_eq!(
            graph[0] + graph[2] + 4 * P,
            bar[0] + bar[2],
            "the graph button is inside the bar"
        );
        widths.push((bar[2], slot[2]));
    }
    assert_eq!(widths[1], (widths[0].0 + DIGIT, widths[0].1 + DIGIT));
}

#[test]
fn the_time_bar_creates_its_panel_first_then_touches_only_what_changed() {
    let mut readout = Readout::new("");
    assert!(
        readout.registered.load(Ordering::SeqCst),
        "the script registered game.on_time"
    );
    readout.deliver(&snapshot(14, 1, Some(PauseReason::Load)));
    let first = readout.entries();
    // The cut-6 panel is at the snapped margin with fixed transport controls, boxes, Help and a date-only readout.
    assert_eq!(first[0], "create_group g1");
    assert_eq!(first[1], "load ui/theme/cut6_tl_fill.png");
    assert!(
        first[2].starts_with("create q1 ui/theme/cut6_tl_fill.png 8 8 "),
        "{first:?}"
    );
    // Three panels (the time bar, the ledger bar and the map modes' bar) and thirteen buttons use cut-6 frames; icons are precreated
    // (including both pause/play states, the three ledger tabs, and the four map modes'), and the five boxes have separate outline and fill quads.
    let text = "9 Oct 768 · 14:00";
    let glyphs = text.chars().filter(|c| *c != ' ').count();
    assert_eq!(
        first.iter().filter(|e| e.starts_with("create ")).count(),
        glyphs + 3 * 11 + 13 * 11 + 7 + 1 + 1 + 6 + 10 + 7 + 1 + 2 + 1,
        "{first:?}"
    );
    assert!(
        first
            .iter()
            .any(|entry| entry.starts_with("set_hit time_bar 8 8 ")),
        "{first:?}"
    );
    assert!(
        first
            .iter()
            .any(|entry| entry.starts_with("set_hit places_bar "))
    );

    // Only the hour changes: one digit is replaced, the panel keeps its size.
    let before = readout.entries().len();
    readout.deliver(&snapshot(15, 1, Some(PauseReason::Load)));
    let second = readout.entries()[before..].to_vec();
    assert_eq!(
        second.iter().filter(|e| e.starts_with("destroy")).count(),
        1,
        "{second:?}"
    );
    assert_eq!(
        second.iter().filter(|e| e.starts_with("create")).count(),
        1,
        "{second:?}"
    );
    assert!(
        !second.iter().any(|e| e.starts_with("set_rect")),
        "{second:?}"
    );

    // Speed changes only the two inner boxes whose fill state changes; the date and panel width are independent of speed.
    let before = readout.entries().len();
    let before_tints = readout.tints().len();
    readout.deliver(&snapshot(15, 3, None));
    let third = readout.entries()[before..].to_vec();
    let tint_calls = &readout.tints()[before_tints..];
    assert_eq!(tint_calls.len(), 4, "{tint_calls:?}");
    assert!(
        !third.iter().any(|entry| entry.starts_with("set_rect")),
        "{third:?}"
    );
}
