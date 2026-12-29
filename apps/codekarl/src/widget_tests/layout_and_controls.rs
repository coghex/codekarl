//! Anchors, snapping, keys, labels, panels and button quad/frame widget tests.

use super::*;

// ---------------------------------------------------------------------------------------------------------------------
// `ui`: anchors, units and snapping, keys
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn the_nine_anchors_at_two_window_sizes_are_literals() {
    let readout = Readout::script(
        r#"
local ui = require("lib.ui")
for _, size in ipairs{{800, 600}, {1280, 720}} do
  for _, name in ipairs{"top_left", "top", "top_right", "left", "centre", "right", "bottom_left", "bottom", "bottom_right"} do
    local x, y = ui.anchor(name, 100, 40, 8, 8, size[1], size[2])
    window.record(size[1] .. "x" .. size[2] .. " " .. name .. " " .. x .. " " .. y)
  end
end
"#,
    );
    assert_eq!(
        records(&readout),
        [
            "800x600 top_left 8 8",
            "800x600 top 358 8",
            "800x600 top_right 708 8",
            "800x600 left 8 288",
            "800x600 centre 358 288",
            "800x600 right 708 288",
            "800x600 bottom_left 8 568",
            "800x600 bottom 358 568",
            "800x600 bottom_right 708 568",
            "1280x720 top_left 8 8",
            "1280x720 top 598 8",
            "1280x720 top_right 1188 8",
            "1280x720 left 8 348",
            "1280x720 centre 598 348",
            "1280x720 right 1188 348",
            "1280x720 bottom_left 8 688",
            "1280x720 bottom 598 688",
            "1280x720 bottom_right 1188 688",
        ]
    );
}

#[test]
fn an_unknown_anchor_is_an_error() {
    let readout = Readout::script(
        r#"
local ui = require("lib.ui")
local ok, err = pcall(ui.anchor, "middle", 1, 1, 0, 0, 10, 10)
window.record(tostring(ok) .. " " .. tostring(err))
"#,
    );
    let record = &records(&readout)[0];
    assert!(
        record.starts_with("false ") && record.contains("`middle` is not an anchor"),
        "{record}"
    );
}

#[test]
fn snapping_is_to_the_nearest_ui_pixel_halves_up_and_a_size_is_at_least_one() {
    let readout = Readout::script(
        r#"
local ui = require("lib.ui")
window.record("P " .. ui.P)
for _, v in ipairs{0, 0.9, 1, 1.5, 2.49, 2.5, 3, -1, -1.5, 389.5} do
  window.record(v .. " -> " .. ui.snap(v) .. " size " .. ui.snap_size(v))
end
"#,
    );
    assert_eq!(
        records(&readout),
        [
            "P 2",
            "0 -> 0 size 2",
            "0.9 -> 0 size 2",
            "1 -> 2 size 2",
            "1.5 -> 2 size 2",
            "2.49 -> 2 size 2",
            "2.5 -> 2 size 2",
            "3 -> 4 size 4",
            "-1 -> 0 size 2",
            "-1.5 -> -2 size 2",
            "389.5 -> 390 size 390",
        ]
    );
}

#[test]
fn keys_are_unique_and_within_the_hosts_pattern() {
    let readout = Readout::script(
        r#"
local ui = require("lib.ui")
window.record(ui.key("button") .. " " .. ui.key("button") .. " " .. ui.key("a1_b"))
for _, prefix in ipairs{"", "Bad", "has space", "x-y", string.rep("a", 48)} do
  local ok, err = pcall(ui.key, prefix)
  window.record(tostring(ok))
end
"#,
    );
    assert_eq!(
        records(&readout),
        [
            "button_1 button_2 a1_b_3",
            "false",
            "false",
            "false",
            "false",
            "false"
        ]
    );
}

// ---------------------------------------------------------------------------------------------------------------------
// label, panel, button: the quads
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn a_label_and_a_panel_snap_what_they_are_given_and_measure_in_points() {
    let readout = Readout::script(
        r#"
local label = require("lib.label")
local panel = require("lib.panel")
local p = panel.new{x = 5, y = 7, width = 31, height = 17}
window.record("panel " .. p.x .. " " .. p.y .. " " .. p.width .. " " .. p.height)
local l = label.new{x = 8, y = 8, text = "Go"}
window.record("size " .. table.concat({l:size()}, " "))
l:set_text("G")
window.record("size " .. table.concat({l:size()}, " "))
l:move(9, 9)
l:destroy()
"#,
    );
    assert_eq!(
        records(&readout),
        ["panel 6 8 32 18", "size 24 22", "size 12 22"]
    );
    // The panel is a frame (11 quads, q1 to q11); the label's glyphs follow.
    let entries = readout.entries();
    assert_eq!(entries[1], "create q1 ui/theme/cut3_tl_fill.png 6 8 8 8");
    assert_eq!(
        without_frames(entries)[..8],
        [
            "record panel 6 8 32 18",
            "load ui/font/glyphs/U+0047.png",
            "create q12 ui/font/glyphs/U+0047.png 8 8 10 22",
            "load ui/font/glyphs/U+006F.png",
            "create q13 ui/font/glyphs/U+006F.png 20 8 10 22",
            "record size 24 22",
            "destroy q13",
            "record size 12 22",
        ]
    );
    // `move` to 9, 9 snaps to 10, 10 and repositions the one glyph; `destroy` removes it.
    assert_eq!(
        without_frames(readout.entries())[8..],
        ["set_position q12 10 10", "destroy q12"]
    );
}

#[test]
fn a_buttons_quads_are_literal_rectangles_at_two_points_per_pixel() {
    let readout = Readout::script(&format!(
        "{GO_BUTTON}window.record('size ' .. table.concat({{b:size()}}, ' '))"
    ));
    // 16 by 15 UI pixels: a cut-3 frame at (10, 20) under the text "Go" (12 wide, centred: its left edge is 2 pixels in).
    assert_eq!(
        readout.entries(),
        [
            "load ui/theme/cut3_tl_fill.png",
            "create q1 ui/theme/cut3_tl_fill.png 10 20 8 8",
            "load ui/theme/cut3_br_fill.png",
            "create q2 ui/theme/cut3_br_fill.png 34 42 8 8",
            "load ui/theme/white.png",
            "create q3 ui/theme/white.png 18 22 22 6",
            "create q4 ui/theme/white.png 12 28 28 14",
            "create q5 ui/theme/white.png 12 42 22 6",
            "load ui/theme/cut3_tl_line.png",
            "create q6 ui/theme/cut3_tl_line.png 10 20 8 8",
            "load ui/theme/cut3_br_line.png",
            "create q7 ui/theme/cut3_br_line.png 34 42 8 8",
            "create q8 ui/theme/white.png 18 20 24 2",
            "create q9 ui/theme/white.png 40 22 2 20",
            "create q10 ui/theme/white.png 12 48 22 2",
            "create q11 ui/theme/white.png 10 28 2 22",
            "load ui/font/glyphs/U+0047.png",
            "create q12 ui/font/glyphs/U+0047.png 14 24 10 22",
            "load ui/font/glyphs/U+006F.png",
            "create q13 ui/font/glyphs/U+006F.png 26 24 10 22",
            "set_hit button_1 10 20 32 30",
            "record size 32 30",
        ]
    );
    // The tints: the panel look (body fill, red outline), and the glyphs in the text colour.
    let mut tints: Vec<String> = (1..=5)
        .map(|quad| format!("create q{quad} #15110a"))
        .collect();
    tints.extend((6..=11).map(|quad| format!("create q{quad} #6e130f")));
    tints.extend((12..=13).map(|quad| format!("create q{quad} #ece3cb")));
    tints.push("record size 32 30".to_owned());
    assert_eq!(readout.tints(), tints);
}

#[test]
fn every_quad_and_hit_edge_is_a_multiple_of_the_pixel_scale() {
    // A UI pixel is two units: every coordinate the library creates, moves, resizes or publishes as a hit region is a multiple of 2, off-grid
    // inputs included.
    let scale = 2;
    {
        let readout = Readout::script(
            r#"
local button = require("lib.button")
local label = require("lib.label")
local panel = require("lib.panel")
local ui = require("lib.ui")
local b = button.new{x = 13, y = 17, text = "Hi", on_click = function() end}
b:move(31, 29)
b:set_text("Hello")
panel.new{x = 7, y = 9, width = 55, height = 55}:set_rect(11, 13, 47, 49)
local l = label.new{x = 1, y = 2, text = "ab"}
l:move(23, 41)
local x, y = ui.anchor("bottom_right", 47, 45, -8, -8, 801, 601)
panel.new{x = x, y = y, width = 47, height = 45}
"#,
        );
        let mut seen = 0;
        for entry in readout.entries() {
            let parts: Vec<&str> = entry.split(' ').collect();
            let from = match parts[0] {
                "create" => 3,
                "set_position" | "set_rect" | "set_hit" => 2,
                _ => continue,
            };
            for part in &parts[from..] {
                let value: i64 = part.parse().expect("a number");
                assert_eq!(value % scale, 0, "P={scale}: {entry}");
                seen += 1;
            }
        }
        assert!(seen > 40, "P={scale}: checked {seen} edges");
    }
}

#[test]
fn a_buttons_frame_is_eleven_quads_below_its_glyphs_and_its_looks_are_tints_only() {
    let readout = Readout::script(&format!(
        "{GO_BUTTON}mark()\nsend(packet(key, {{}}), true)\nmark()\nsend(packet(key, {{ev('down', 12, 22)}}, false, true), true)\nmark()\nsend(packet(false, {{ev('up', 500, 500)}}), true)\nmark()\nb:set_text('Hello')\nmark()"
    ));
    let entries = readout.entries();
    let first = entries
        .iter()
        .position(|e| e == "record mark")
        .expect("a mark");
    // Painter order is creation order: the frame's eleven quads precede every glyph.
    let creates: Vec<&String> = entries[..first]
        .iter()
        .filter(|e| e.starts_with("create"))
        .collect();
    assert_eq!(creates.len(), 13);
    assert!(
        creates[..11].iter().all(|e| e.contains("ui/theme/")),
        "{creates:?}"
    );
    assert!(
        creates[11..].iter().all(|e| e.contains("glyphs")),
        "{creates:?}"
    );
    // No look moves a quad: the states differ in tints alone (every `after_mark` here is free of position calls).
    for mark in 1..=3 {
        assert!(
            readout
                .after_mark(mark)
                .iter()
                .all(|entry| !entry.starts_with("set_position")),
            "mark {mark}"
        );
    }
    for (mark, fill, line) in [
        (1, "#15110a", "#6e130f"), // normal
        (2, "#15110a", "#a71d17"), // hover
        (3, "#a71d17", "#a71d17"), // pressed
        (4, "#15110a", "#6e130f"), // the up outside ends the press, and the pointer is not over: normal again
    ] {
        assert_eq!(
            frame_colours(&readout, 1, Some(mark)),
            look(fill, line),
            "at mark {mark}"
        );
    }
    // `set_text` grows the frame (every quad of it) and resets the region: the button is 30 UI pixels wide.
    let after = readout.after_mark(4);
    assert!(
        after.contains(&"set_hit button_1 10 20 60 30".to_owned()),
        "{after:?}"
    );
    assert!(
        after.contains(&"set_rect q9 68 22 2 20".to_owned()),
        "{after:?}"
    );
}

#[test]
fn moving_a_button_moves_its_frame_its_glyphs_and_its_region() {
    let readout = Readout::script(&format!(
        "{GO_BUTTON}mark()\nb:move(30, 40)\nmark()\nb:move(30, 40)\nmark()"
    ));
    assert_eq!(
        readout.after_mark(1),
        [
            "set_rect q1 30 40 8 8",
            "set_rect q2 54 62 8 8",
            "set_rect q3 38 42 22 6",
            "set_rect q4 32 48 28 14",
            "set_rect q5 32 62 22 6",
            "set_rect q6 30 40 8 8",
            "set_rect q7 54 62 8 8",
            "set_rect q8 38 40 24 2",
            "set_rect q9 60 42 2 20",
            "set_rect q10 32 68 22 2",
            "set_rect q11 30 48 2 22",
            "set_position q12 34 44",
            "set_position q13 46 44",
            "set_hit button_1 30 40 32 30",
        ]
    );
    // The same position again moves no quad and no glyph, and rewrites the region.
    assert_eq!(readout.after_mark(2), ["set_hit button_1 30 40 32 30"]);
}

#[test]
fn destroying_a_button_removes_its_quads_and_its_region_and_it_stops_receiving_events() {
    let readout = Readout::script(&format!(
        "{GO_BUTTON}mark()\nb:destroy()\nmark()\nsend(packet(key, {{ev('down', 12, 22)}}), true)\nclicked()\nb:destroy()"
    ));
    let after = readout.after_mark(1);
    assert_eq!(
        after,
        [
            "set_hit button_1 nil",
            "destroy q1",
            "destroy q2",
            "destroy q3",
            "destroy q4",
            "destroy q5",
            "destroy q6",
            "destroy q7",
            "destroy q8",
            "destroy q9",
            "destroy q10",
            "destroy q11",
            "destroy q12",
            "destroy q13",
        ]
    );
    // After the destroy nothing is registered: the event is ignored (the packet still reports its event and its `over`), and a
    // second destroy does nothing.
    assert_eq!(records(&readout), ["clicks 0"]);
    assert_eq!(
        readout.entries().last().map(String::as_str),
        Some("record clicks 0")
    );
}
