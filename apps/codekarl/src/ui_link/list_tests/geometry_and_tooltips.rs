//! List geometry, bar fills, column alignment, and tooltip row-key lifecycle tests.

use super::*;

// ---------------------------------------------------------------------------------------------------------------------
// Geometry
// ---------------------------------------------------------------------------------------------------------------------

/// A window at (100, 50) with a 100-point-wide list of 5 rows over 20 items, without `on_select`.
fn geometry_script(width: u32, content: u32) -> String {
    format!(
        r#"{HEADER}
w = windows.new{{title = "Places", x = 100, y = 50, content_width = {content}, content_height = {content}}}
lst = lists.new{{window = w, x = 0, y = 0, width = {width}, rows = 5, items = names(20)}}
window.on_opened(function()
  note("base=" .. lst.base)
  note("max_s=" .. lst.max_s)
  note("view=" .. lst.view_height)
  note("row=" .. H)
end)
"#
    )
}

#[test]
fn the_geometry_of_a_list_is_literal_at_two_points_per_pixel() {
    let mut rig = Rig::new_fixture_body(&geometry_script(100, 200));
    rig.opened();
    // A row is (11 + 2) * 2 = 26 points; 5 rows are 130; 20 items are 520 and scroll by at most 15 rows = 390.
    assert_eq!(note_of(&rig, "row"), "26");
    assert_eq!(note_of(&rig, "view"), "130");
    assert_eq!(note_of(&rig, "max_s"), "390");
    // The window at (100, 50): title 30 high and 6 of padding put the content origin at (106, 86). The rows group sits there, and its
    // clip is the list's visible rectangle (the content area is larger).
    let rows = quads_clipped_to(&rig, (106.0, 86.0, 100.0, 130.0));
    assert!(
        !rows.is_empty(),
        "the rows group is clipped to the visible rectangle"
    );
    // Row 1's glyph is one UI pixel in and one down: local (2, 2) plus the offset (106, 86).
    assert!(
        rows.iter().any(|rect| (rect.0, rect.1) == (108.0, 88.0)),
        "{rows:?}"
    );
    // The viewport hit covers the visible rectangle in the content group and nothing around it.
    let base = note_of(&rig, "base");
    let area = format!("{base}_area");
    assert_eq!(rig.key_at(106.5, 86.5).as_deref(), Some(area.as_str()));
    // 20 items overflow 5 rows (CK-299): the scroll bar's track is the view's right 3 UI pixels (x 200..206) and the 2 pixels left of it
    // (196..200) are the bar's gap, still the viewport's. The bottom right corner was the viewport's; it is the track's now.
    assert_eq!(rig.key_at(199.5, 215.5).as_deref(), Some(area.as_str()));
    assert!(
        rig.key_at(205.5, 215.5)
            .is_some_and(|key| key.starts_with("scroll_track_")),
        "{:?}",
        rig.key_at(205.5, 215.5)
    );
    assert_ne!(rig.key_at(206.5, 100.0).as_deref(), Some(area.as_str()));
    assert_ne!(rig.key_at(150.0, 216.5).as_deref(), Some(area.as_str()));
}

/// The taste and progress bars (CK-463): the taste bar runs the whole track with its tick at a fraction of the width and fills from
/// the tick to the value on whichever side it lies; the progress bar fills from the left, at least one pixel once it is above 0.
#[test]
fn a_taste_bar_fills_from_its_tick_and_a_progress_bar_from_the_left() {
    let script = format!(
        r##"{HEADER}
local made = {{}}
local real_create = render.create_quad
render.create_quad = function(spec)
  made[#made + 1] = {{x = spec.x, y = spec.y, w = spec.width, h = spec.height, tint = spec.tint}}
  return real_create(spec)
end
local function fills()
  local out = {{}}
  for _, quad in ipairs(made) do
    if quad.h == 3 * P and quad.tint == "#5fb35a" or quad.tint == "#f66155" or quad.tint == "#92ddea" then
      out[#out + 1] = string.format("%g,%g,%s", quad.x, quad.w, quad.tint)
    end
  end
  return table.concat(out, " ")
end
local function ticks()
  local out = {{}}
  for _, quad in ipairs(made) do
    if quad.w == P and quad.h == 5 * P then out[#out + 1] = tostring(quad.x) end
  end
  return table.concat(out, ",")
end
w = windows.new{{title = "Bars", x = 100, y = 50, content_width = 200, content_height = 130}}
local function bar(mode, value, colour)
  return {{cells = {{{{text = "x", x = 1, align = "left"}}}}, bar = {{mode = mode, x = 10, width = 60, tick = 0.5, value = value, colour = colour}}}}
end
lst = lists.new{{window = w, x = 0, y = 0, width = 200, rows = 5, items = {{
  bar("taste", 0.8, "#5fb35a"), bar("taste", 0.2, "#f66155"), bar("taste", 0.5, "#5fb35a"), bar("progress", 0.3, "#92ddea"),
  bar("progress", 0.001, "#92ddea"), bar("progress", 0, "#92ddea"),
}}}}
note("fills=" .. fills())
note("ticks=" .. ticks())
for _, bad in ipairs({{{{"taste", nil}}, {{"taste", -0.1}}, {{"progress", nil}}, {{"progress", -1}}}}) do
  local item = bar(bad[1], bad[2], "#92ddea")
  note("refused=" .. tostring(not pcall(lists.new, {{window = w, x = 0, y = 0, width = 200, rows = 5, items = {{item}}}})))
end
local untick = bar("taste", 0.5, "#92ddea"); untick.bar.tick = 1.5
note("tick_refused=" .. tostring(not pcall(lists.new, {{window = w, x = 0, y = 0, width = 200, rows = 5, items = {{untick}}}})))
-- A value equal to the tick fills nothing, whatever pixel the fraction falls on: the shipped bounds put 1.0 at 3/7 of the track.
made = {{}}
local equal = lists.new{{window = w, x = 0, y = 0, width = 200, rows = 5, items = {{
  {{cells = {{{{text = "x", x = 1, align = "left"}}}}, bar = {{mode = "taste", x = 10, width = 62, tick = 3 / 7, value = 3 / 7, colour = "#5fb35a"}}}}}}}}
note("equal_fills=" .. fills())
-- The rules allow a bound at 1.0, which puts the tick at either end of the track: both are drawn, the tick on the end pixel.
made = {{}}
local function at(tick, value) local item = bar("taste", value, "#5fb35a"); item.bar.tick = tick; return item end
local ends = lists.new{{window = w, x = 0, y = 0, width = 200, rows = 5, items = {{at(1, 1), at(0, 1), at(1, 0), at(0, 0)}}}}
note("end_fills=" .. fills())
window.on_opened(function() end)
"##
    );
    let rig = Rig::new(&script);
    // Window x 100 plus content origin is not in the group's own coordinates: the quads are made in the rows group, at (20, ..) for a
    // bar at x = 10 UI pixels (2 points a pixel). The tick of 0.5 over 60 pixels is at pixel 30: x = 20 + 60 = 80.
    // A value of 0.8 is pixel 48, 18 past the tick: 36 points from 82. A value of 0.2 is pixel 12, 18 before it: 36 points from 44.
    // Progress 0.3 is 18 pixels from 20; 0.001 is the one pixel minimum; 0 has no fill.
    assert_eq!(
        note_of(&rig, "fills").trim(),
        "82,36,#5fb35a 44,36,#f66155 20,36,#92ddea 20,2,#92ddea"
    );
    assert_eq!(note_of(&rig, "ticks").trim_start_matches(','), "80,80,80");
    assert_eq!(note_of(&rig, "equal_fills").trim(), "");
    // Tick at the end with the fill at the end: nothing to fill; tick at the start, fill to the end: 59 pixels from 1; tick at the end,
    // fill nothing: 59 pixels up to it; tick and fill at the start: nothing. The tick is drawn on the track at either end without an error.
    assert_eq!(
        note_of(&rig, "end_fills").trim(),
        "22,118,#5fb35a 20,118,#5fb35a"
    );
    for name in ["refused", "tick_refused"] {
        assert!(
            notes(&rig)
                .iter()
                .any(|line| line.starts_with(&format!("{name}=true"))),
            "{name}: {:?}",
            notes(&rig)
        );
    }
    assert_eq!(
        notes(&rig)
            .iter()
            .filter(|line| line.as_str() == "refused=true")
            .count(),
        4
    );
}

/// A row's `on_select` is told where in the row the release was, in UI pixels from its top-left (CK-463), for a row with several places
/// to press.
#[test]
fn on_select_is_told_where_in_the_row_the_release_was() {
    let script = format!(
        r#"{HEADER}
w = windows.new{{title = "Places", x = 100, y = 50, content_width = 100, content_height = 130}}
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 5, items = names(5),
  on_select = function(index, at_x, at_y) note(string.format("selected=%d %s %s", index, tostring(at_x), tostring(at_y))) end}}
window.on_opened(function()
  local key = lst.row_keys[2]
  -- The window's content origin is at (106, 86) at two points a pixel; row 2 starts 26 points down.
  dispatch({{ev("down", key, 130, 86 + 26 + 6), ev("up", key, 130, 86 + 26 + 6)}}, key)
end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    rig.opened();
    let noted = notes(&rig);
    assert!(
        noted.iter().any(|line| line == "selected=2 12.0 3.0"),
        "the release at 24 points right and 6 points down of row 2 is at (12, 3) UI pixels: {noted:?}"
    );
}

#[test]
fn column_rows_align_right_cells_and_keep_string_rows_unchanged() {
    let script = format!(
        r#"{HEADER}
w = windows.new{{title = "Columns", x = 100, y = 50, content_width = 100, content_height = 130}}
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 5, items = {{
  {{cells = {{{{text = "left", x = 5, align = "left"}}, {{text = "42", x = 30, align = "right"}}}}}},
  "plain",
}}}}
local right = lst.lines[1].lines[2]
note(string.format("right-end %g", right.x + right.width * P))
window.on_opened(function() end)
"#
    );
    let rig = Rig::new(&script);
    let text_quads = quads_clipped_to(&rig, (106.0, 86.0, 100.0, 130.0));
    assert!(
        text_quads
            .iter()
            .any(|quad| (quad.0 - 116.0).abs() < 0.001 && (quad.1 - 88.0).abs() < 0.001),
        "left text starts at the requested five UI pixels: {text_quads:?}"
    );
    assert!(
        notes(&rig).contains(&"right-end 60".to_owned()),
        "right cell ends at x=30 UI pixels in the window-local coordinate space: {:?}",
        notes(&rig)
    );
    assert!(
        text_quads
            .iter()
            .any(|quad| (quad.0 - 108.0).abs() < 0.001 && (quad.1 - 114.0).abs() < 0.001),
        "string rows keep the existing one-pixel inset on row 2: {text_quads:?}"
    );
}

#[test]
fn tooltip_only_lists_register_passive_row_keys_without_selection_look() {
    let script = format!(
        r#"{HEADER}
w = windows.new{{title = "Tooltips", x = 100, y = 50, content_width = 100, content_height = 240}}
local tooltip = require("lib.tooltip")
local text = require("lib.text")
local real_set = text.set
text.set = function(line, value) real_set(line, value); note("tip=" .. value) end
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 2, tooltips = true, items = {{
  {{cells = {{{{text = "one", x = 1, align = "left"}}}}, tooltip = function() return {{"first tip"}} end}},
  {{cells = {{{{text = "two", x = 1, align = "left"}}}}, tooltip = function() return {{"second tip"}} end}},
  "third", "fourth",
}}}}
plain = lists.new{{window = w, x = 0, y = 40, width = 100, rows = 2, items = names(2)}}
string_list = lists.new{{window = w, x = 0, y = 80, width = 100, rows = 1, tooltips = true, items = {{"plain"}}}}
local bad, bad_error = pcall(function()
  lists.new{{window = w, x = 0, y = 120, width = 100, rows = 1, tooltips = true,
    items = {{{{cells = {{{{text = "bad", x = 1, align = "left"}}}}, tooltip = 12}}}}}}
end)
window.on_opened(function()
  note("key1=" .. tostring(lst.row_keys[1]))
  note("key2=" .. tostring(lst.row_keys[2]))
  note("key3=" .. tostring(lst.row_keys[3]))
  note("key4=" .. tostring(lst.row_keys[4]))
  note("functional=" .. tostring(pointer.functional(lst.row_keys[1])))
  note("functional_member_missing=" .. tostring(pointer.widget(lst.row_keys[1]).functional == nil))
  note("passive_noop_methods=" .. tostring(type(pointer.widget(lst.row_keys[1]).on_hover) == "function"
    and type(pointer.widget(lst.row_keys[1]).on_overflow) == "function"))
  note("plain_key=" .. tostring(plain.row_keys[1]))
  note("string_key=" .. tostring(string_list.row_keys[1]))
  note("bad_error=" .. tostring(not bad and bad_error:find("item 1", 1, true) ~= nil))
end)
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  tooltip.update(update)
  note("row_state=" .. tostring(lst.hover_row) .. "/" .. tostring(lst.pressed_row))
  note("position=" .. tostring(lst.pos))
end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    rig.opened();

    let first = note_of(&rig, "key1");
    assert!(first.ends_with("_row_1"), "{first}");
    assert!(note_of(&rig, "key2").ends_with("_row_2"));
    assert!(note_of(&rig, "key3") == "nil" || note_of(&rig, "key3").ends_with("_row_3"));
    assert_eq!(note_of(&rig, "key4"), "nil");
    assert_eq!(note_of(&rig, "functional"), "false");
    assert_eq!(note_of(&rig, "functional_member_missing"), "true");
    assert_eq!(note_of(&rig, "passive_noop_methods"), "true");
    assert_eq!(note_of(&rig, "plain_key"), "nil");
    let string_key = note_of(&rig, "string_key");
    assert!(string_key.ends_with("_row_1"));
    assert_eq!(note_of(&rig, "bad_error"), "true");
    assert_eq!(rig.key_at(107.0, 89.0).as_deref(), Some(first.as_str()));
    rig.feed(&[PointerEvent::Move(points(107.0, 89.0))]);
    for _ in 0..22 {
        rig.deliver_fixture_frame();
    }
    assert!(notes(&rig).iter().any(|line| line == "tip=first tip"));
    assert_eq!(note_of(&rig, "row_state"), "nil/nil");
    rig.feed(&[
        PointerEvent::Down(points(107.0, 89.0)),
        PointerEvent::Up(points(107.0, 89.0)),
    ]);
    rig.deliver_fixture_frame();
    assert_eq!(note_of(&rig, "row_state"), "nil/nil");
    assert!(!notes(&rig).iter().any(|line| line == "selected"));
    rig.feed(&[scroll_lines(107.0, 89.0, -1)]);
    rig.deliver_fixture_frame();
    assert_ne!(note_of(&rig, "position"), "0");
    let string_point = (50..350)
        .find_map(|y| {
            (rig.key_at(107.0, f64::from(y)).as_deref() == Some(string_key.as_str()))
                .then_some((107.0, f64::from(y)))
        })
        .expect("the string row has a hit rectangle");
    let before_string = notes(&rig).len();
    rig.feed(&[PointerEvent::Move(points(string_point.0, string_point.1))]);
    for _ in 0..22 {
        rig.deliver_fixture_frame();
    }
    assert!(
        !notes(&rig)[before_string..]
            .iter()
            .any(|line| line.starts_with("tip=")),
        "a string item has no tooltip"
    );
}

#[test]
fn tooltip_sources_follow_changed_items_and_removed_rows_retire_their_keys() {
    let script = format!(
        r#"{HEADER}
local tooltip = require("lib.tooltip")
local text = require("lib.text")
local real_set = text.set
text.set = function(line, value) real_set(line, value); note("text=" .. value) end
local attached, attach_count, detach_count = {{}}, 0, 0
local real_attach, real_detach = tooltip.attach, tooltip.detach
tooltip.attach = function(key, source) attached[key] = source; attach_count = attach_count + 1; return real_attach(key, source) end
tooltip.detach = function(key) attached[key] = nil; detach_count = detach_count + 1; return real_detach(key) end
w = windows.new{{title = "Tips", x = 100, y = 50, content_width = 140, content_height = 240}}
local function item(label)
  return {{cells = {{{{text = label, x = 1, align = "left"}}}}, tooltip = function() return {{label}} end}}
end
lst = lists.new{{window = w, x = 0, y = 0, width = 140, rows = 3, tooltips = true,
  items = {{item("first"), item("second"), item("old"), item("fourth"), item("fifth"), item("sixth")}}}}
local selectable = lists.new{{window = w, x = 0, y = 80, width = 140, rows = 1, tooltips = true, items = {{item("selected")}}, on_select = function() note("selected") end}}
local third_key, frames, replaced = lst.row_keys[3], 0, false
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  frames = frames + 1
  tooltip.update(update)
  if frames == 70 and not replaced then
    lst:set_items({{item("first"), item("second"), item("new"), item("fourth"), item("fifth"), item("sixth")}})
    tooltip.refresh()
    replaced = true
    note("same_key=" .. tostring(third_key == lst.row_keys[3]))
    note("attachment_counts=" .. attach_count .. "/" .. detach_count)
  end
  if frames == 71 then
    pointer.widget(third_key):on_event({{kind = "scroll", amount = -3, unit = "lines"}})
    pointer.dispatch({{x = 0, y = 0, held = false, over = false, overflow = false, events = {{}}}})
  end
  note("old_widget=" .. tostring(pointer.widget(third_key) ~= nil))
  note("row_state=" .. tostring(lst.hover_row) .. "/" .. tostring(lst.pressed_row))
  note("position=" .. tostring(lst.pos))
end)
window.on_opened(function() note("key3=" .. lst.row_keys[3]); note("selectable_key=" .. selectable.row_keys[1]) end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    rig.opened();
    let third = note_of(&rig, "key3");
    assert!(
        (50..250).any(|y| rig.key_at(107.0, f64::from(y)).as_deref() == Some(third.as_str())),
        "the third row is a hit target"
    );
    let third_point = (50..250)
        .find_map(|y| {
            (rig.key_at(107.0, f64::from(y)).as_deref() == Some(third.as_str()))
                .then_some((107.0, f64::from(y)))
        })
        .unwrap();
    rig.feed(&[PointerEvent::Move(points(third_point.0, third_point.1))]);
    for _ in 0..69 {
        rig.deliver_fixture_frame();
    }
    rig.feed(&[PointerEvent::ButtonDown {
        position: points(third_point.0, third_point.1),
        button: ck_window::PointerButton::Middle,
    }]);
    rig.deliver_fixture_frame();
    let updated = notes(&rig);
    assert!(updated.iter().any(|line| line == "text=old"));
    assert!(updated.iter().any(|line| line == "text=new"));
    assert!(updated.iter().any(|line| line == "same_key=true"));
    assert!(
        updated.iter().any(|line| line == "attachment_counts=4/0"),
        "{updated:?}"
    );
    assert!(updated.iter().any(|line| line == "row_state=nil/nil"));
    rig.deliver_fixture_frame();
    let retired = notes(&rig);
    assert!(
        retired.iter().any(|line| line == "position=78"),
        "{retired:?}"
    );
    assert!(retired.iter().any(|line| line == "old_widget=false"));
    assert_ne!(
        rig.key_at(third_point.0, third_point.1).as_deref(),
        Some(third.as_str())
    );
    let next_row = rig
        .key_at(107.0, 89.0)
        .expect("the next item occupies the old row position");
    assert!(next_row.ends_with("_row_4"));
    let before_next = notes(&rig).len();
    rig.feed(&[PointerEvent::Move(points(107.0, 89.0))]);
    for _ in 0..22 {
        rig.deliver_fixture_frame();
    }
    assert!(
        notes(&rig)[before_next..]
            .iter()
            .any(|line| line == "text=fourth"),
        "the row now under the pointer owns its tooltip"
    );
}

#[test]
fn tooltip_row_sources_receive_row_local_position_and_the_drawn_cell() {
    let script = format!(
        r##"{HEADER}
local tooltip = require("lib.tooltip")
w = windows.new{{title = "Cell tips", x = 100, y = 50, content_width = 280, content_height = 240}}
local last
local function source(lx, ly, cell)
  local value = string.format("%g,%g,%s", lx, ly, tostring(cell))
  if value ~= last then note("tip=" .. value); last = value end
  return {{"row"}}, tostring(cell)
end
lst = lists.new{{window = w, x = 0, y = 0, width = 280, rows = 5, tooltips = true, items = {{
  {{cells = {{{{text = "first", x = 16, align = "left"}}, {{text = "right", x = 120, align = "right"}}}},
    icon = {{name = "pops", colour = "#ffffff"}}, tooltip = source}},
  "second plain", "third plain",
  {{cells = {{{{text = "fourth", x = 16, align = "left"}}}}, tooltip = function(lx, ly, cell)
    note("row4=" .. string.format("%g,%g,%s", lx, ly, tostring(cell))); return {{"fourth"}}, tostring(cell)
  end}},
  "fifth plain", "sixth plain",
}}}}
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  tooltip.update(update)
end)
local opened = 0
window.on_opened(function()
  opened = opened + 1
  note("row=" .. H); note("key=" .. tostring(lst.row_keys[1]))
  if opened == 2 then w:move_to(130, 60) end
end)
"##
    );
    let mut rig = Rig::new_fixture_body(&script);
    rig.opened();
    let row = note_of(&rig, "key");
    let point = (139.0, 90.0); // row 1, 33 points from its left edge and 4 from its top
    assert_eq!(rig.key_at(point.0, point.1).as_deref(), Some(row.as_str()));
    rig.feed(&[PointerEvent::Move(points(point.0, point.1))]);
    for _ in 0..100 {
        rig.deliver_fixture_frame();
    }
    let first = notes(&rig);
    assert!(first.iter().any(|line| line == "tip=33,4,1"), "{first:?}");

    // The icon occupies x=8..26 UI points; moving inside it changes the part without changing the row.
    let icon_point = (126.0, 90.0);
    rig.feed(&[PointerEvent::Move(points(icon_point.0, icon_point.1))]);
    for _ in 0..100 {
        rig.deliver_fixture_frame();
    }
    let icon = notes(&rig);
    assert!(icon.iter().any(|line| line == "tip=20,4,icon"), "{icon:?}");

    for (x, expected) in [
        (316.0, "tip=210,4,2"),
        (347.0, "tip=241,4,nil"), // one point beyond the right-aligned text's end at local x=240
        (206.0, "tip=100,4,nil"),
    ] {
        rig.feed(&[PointerEvent::Move(points(x, 90.0))]);
        rig.deliver_fixture_frame();
        let captured = notes(&rig);
        assert!(captured.iter().any(|line| line == expected), "{captured:?}");
    }

    // A scroll by one row changes which item is asked at this fixed pointer position, while its row-local offset is unchanged.
    let scroll_point = (139.0, 142.0);
    rig.feed(&[scroll_lines(scroll_point.0, scroll_point.1, -1)]);
    rig.deliver_fixture_frame();
    rig.deliver_fixture_frame();
    rig.feed(&[PointerEvent::Move(points(scroll_point.0, scroll_point.1))]);
    rig.deliver_fixture_frame();
    let scrolled = notes(&rig);
    assert!(
        scrolled.iter().any(|line| line == "row4=33,4,1"),
        "{scrolled:?}"
    );

    // The row's callback uses its live window origin. Carry the pointer with the moved window and keep the same local cell.
    let before_move = notes(&rig).len();
    rig.opened();
    rig.deliver_fixture_frame();
    let moved_point = (scroll_point.0 + 30.0, scroll_point.1 + 10.0);
    assert!(rig.key_at(moved_point.0, moved_point.1).is_some());
    if let Some(key) = rig.key_at(scroll_point.0, scroll_point.1) {
        assert!(
            key.contains("_row_"),
            "the old point resolves to the row now beneath it: {key}"
        );
    }
    rig.feed(&[PointerEvent::Move(points(moved_point.0, moved_point.1))]);
    for _ in 0..22 {
        rig.deliver_fixture_frame();
    }
    let moved = notes(&rig);
    assert!(
        moved[before_move..]
            .iter()
            .any(|line| line == "row4=33,4,1"),
        "{moved:?}"
    );
}

#[test]
fn tooltip_delay_tracks_the_drawn_list_cell() {
    let script = format!(
        r#"{HEADER}
local tooltip = require("lib.tooltip")
w = windows.new{{title = "Cell delay", x = 100, y = 50, content_width = 280, content_height = 240}}
lst = lists.new{{window = w, x = 0, y = 0, width = 280, rows = 5, tooltips = true, items = {{
  {{cells = {{{{text = "first", x = 16, align = "left"}}, {{text = "right", x = 120, align = "right"}}}},
    tooltip = function(_, _, cell) return {{"cell " .. tostring(cell)}}, tostring(cell) end}},
}}}}
frame.on_update(function(update)
  tooltip.update(update)
  note("pending=" .. (tooltip.pending and string.format("%.3f", tooltip.pending.elapsed) or "none"))
end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    rig.opened();

    rig.feed(&[PointerEvent::Move(points(139.0, 90.0))]);
    for _ in 0..12 {
        rig.deliver_fixture_frame();
    }
    assert_ne!(note_of(&rig, "pending"), "none");
    rig.feed(&[PointerEvent::Move(points(150.0, 90.0))]);
    for _ in 0..6 {
        rig.deliver_fixture_frame();
    }
    assert_ne!(
        note_of(&rig, "pending"),
        "none",
        "the original delay is still running"
    );
    rig.deliver_fixture_frame();
    assert_eq!(
        note_of(&rig, "pending"),
        "none",
        "movement within cell 1 does not restart the delay"
    );

    rig.feed(&[PointerEvent::Move(points(316.0, 90.0))]);
    for _ in 0..12 {
        rig.deliver_fixture_frame();
    }
    let elapsed = note_of(&rig, "pending")
        .parse::<f32>()
        .expect("changing to cell 2 starts a new pending delay");
    assert!(
        elapsed > 0.0 && elapsed < 0.3,
        "cell 2 restarted the delay: {elapsed}"
    );
    for _ in 0..7 {
        rig.deliver_fixture_frame();
    }
    assert_eq!(
        note_of(&rig, "pending"),
        "none",
        "cell 2 opens after its restarted delay"
    );
}

#[test]
fn selectable_tooltip_rows_keep_their_hover_press_and_click_behavior() {
    let script = format!(
        r#"{HEADER}
local tooltip = require("lib.tooltip")
local text = require("lib.text")
local real_set = text.set
text.set = function(line, value) real_set(line, value); note("tip=" .. value) end
w = windows.new{{title = "Selectable", x = 100, y = 50, content_width = 140, content_height = 80}}
local item = {{cells = {{{{text = "chosen", x = 1, align = "left"}}}}, tooltip = function() return {{"selected tip"}} end}}
lst = lists.new{{window = w, x = 0, y = 0, width = 140, rows = 1, tooltips = true, items = {{item}}, on_select = function() note("selected") end}}
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  tooltip.update(update)
  note("selectable_state=" .. tostring(lst.hover_row) .. "/" .. tostring(lst.pressed_row))
end)
window.on_opened(function() note("selectable_key=" .. lst.row_keys[1]); note("selectable_functional=" .. tostring(pointer.functional(lst.row_keys[1]))) end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    rig.opened();
    let key = note_of(&rig, "selectable_key");
    assert_eq!(note_of(&rig, "selectable_functional"), "true");
    let point = (50..250)
        .find_map(|y| {
            (rig.key_at(107.0, f64::from(y)).as_deref() == Some(key.as_str()))
                .then_some((107.0, f64::from(y)))
        })
        .expect("the selectable row has a hit rectangle");
    rig.feed(&[PointerEvent::Move(points(point.0, point.1))]);
    for _ in 0..22 {
        rig.deliver_fixture_frame();
    }
    assert!(notes(&rig).iter().any(|line| line == "tip=selected tip"));
    assert_eq!(note_of(&rig, "selectable_state"), "1/nil");
    rig.feed(&[PointerEvent::Down(points(point.0, point.1))]);
    rig.deliver_fixture_frame();
    assert_eq!(note_of(&rig, "selectable_state"), "1/1");
    rig.feed(&[PointerEvent::Up(points(point.0, point.1))]);
    rig.deliver_fixture_frame();
    assert!(notes(&rig).iter().any(|line| line == "selected"));
    assert_eq!(note_of(&rig, "selectable_state"), "1/nil");
}

#[test]
fn destroying_a_tooltip_list_detaches_live_and_retired_row_keys() {
    let script = format!(
        r#"{HEADER}
local tooltip = require("lib.tooltip")
local attached, detaches = {{}}, 0
local real_attach, real_detach = tooltip.attach, tooltip.detach
tooltip.attach = function(key, source) attached[key] = source; return real_attach(key, source) end
tooltip.detach = function(key) attached[key] = nil; detaches = detaches + 1; return real_detach(key) end
w = windows.new{{title = "Destroy", x = 100, y = 50, content_width = 140, content_height = 100}}
local function item(label)
  return {{cells = {{{{text = label, x = 1, align = "left"}}}}, tooltip = function() return {{label}} end}}
end
lst = lists.new{{window = w, x = 0, y = 0, width = 140, rows = 2, tooltips = true,
  items = {{item("one"), item("two"), item("three"), item("four")}}}}
local keys = {{lst.base .. "_row_1", lst.base .. "_row_2", lst.base .. "_row_3", lst.base .. "_row_4"}}
local destroyed = false
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  tooltip.update(update)
  local middle = false
  for _, event in ipairs(update.pointer and update.pointer.events or {{}}) do
    if event.kind == "button_down" and event.button == "middle" then middle = true end
  end
  if middle and not destroyed then
    lst:set_pos(26)
    note("retired_before_destroy=" .. tostring(pointer.widget(keys[1]) ~= nil))
    note("detached_on_scroll=" .. tostring(attached[keys[1]] == nil))
    lst:destroy()
    tooltip.refresh()
    destroyed = true
  local registered = 0
    for _, key in ipairs(keys) do
    if pointer.widget(key) ~= nil then registered = registered + 1 end
  end
  local sources = 0
  for _ in pairs(attached) do sources = sources + 1 end
  note("registered_after_destroy=" .. registered)
  note("sources_after_destroy=" .. sources)
  note("detach_count=" .. detaches)
    note("panel_after_refresh=" .. tostring(pointer.widget("tooltip_panel_1") ~= nil))
  end
end)
window.on_opened(function() note("key=" .. lst.row_keys[1]) end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    rig.opened();
    let key = note_of(&rig, "key");
    rig.feed(&[PointerEvent::Move(points(107.0, 89.0))]);
    for _ in 0..22 {
        rig.deliver_fixture_frame();
    }
    rig.feed(&[PointerEvent::ButtonDown {
        button: ck_window::PointerButton::Middle,
        position: points(107.0, 89.0),
    }]);
    rig.deliver_fixture_frame();
    assert!(key.ends_with("_row_1"));
    assert_eq!(note_of(&rig, "retired_before_destroy"), "true");
    assert_eq!(note_of(&rig, "detached_on_scroll"), "true");
    assert_eq!(note_of(&rig, "registered_after_destroy"), "0");
    assert_eq!(note_of(&rig, "sources_after_destroy"), "0");
    assert_eq!(note_of(&rig, "detach_count"), "4");
    assert_eq!(note_of(&rig, "panel_after_refresh"), "false");
}
