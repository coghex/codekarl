//! Sort picker, hover/tooltip interaction, picker overflow sizing, and initial tick tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// The sort picker (rules 10, 12)
// ---------------------------------------------------------------------------------------------

#[test]
fn the_sort_picker_fills_the_chosen_row_marks_its_direction_and_turns_it_round_or_restores_the_default()
 {
    let mut rig = rig(
        r"new_window(120, 100) new_bar()",
        &[r#"
bar:view({row("a", "x", 1)})
bar.sort_button.on_click()
local picker = bar.picker
expect(picker ~= nil and picker.kind == "sort" and bar.filter_button.selected ~= true)
local ox, oy = content_origin()
local widest = math.max(font.layout("default").width, font.layout("name").width, font.layout("people").width)
eq(picker.content_width, (widest + 22) * P, "the content is 22 wider than the widest label")
local x, y, w, h = hit_rect(picker.panel_key)
eq(w, picker.content_width + 8 * P) eq(h, 3 * 13 * P + 6 * P, "three rows")
eq(x + w, ox + 120 * P) eq(y + h, oy + (100 - 17) * P - P)
local rx, ry = offset_of(picker.rows_group)
eq(rx, x + 4 * P) eq(ry, y + 3 * P)
local found = lines_in(picker.rows_group)
eq(#found, 3)
local labels_shown = {"default", "name", "people"}
for index, label in ipairs(labels_shown) do
  eq(line_text(found[index]), label)
  local lx, ly = line_at(found[index])
  eq(lx, rx + P) eq(ly, ry + (index - 1) * 13 * P + P)
end
local function fill()
  local qx, qy, qw, qh = quad_at(scene.quads[picker.chosen_quad])
  return qx, qy, qw, qh
end
local function ink(index) return found[index].test_runs[1].colour end
-- The default order: the "default" row is the chosen one, with no mark.
local fx, fy, fw, fh = fill()
eq(fx, x + P, "between the panel's side lines") eq(fw, w - 2 * P) eq(fy, ry) eq(fh, 13 * P)
eq(ink(1), picker.colours.pressed_text) eq(ink(2), picker.colours.text) eq(ink(3), picker.colours.text)
eq(#quads_in(picker.rows_group, "ui/theme/sort_up.png") + #quads_in(picker.rows_group, "ui/theme/sort_down.png"), 0, "default has no mark")
-- people, first descending: the third row, sort_down, 4 down and 6 left of the content's right edge.
bar:choose(2)
fx, fy = fill()
eq(fy, ry + 2 * 13 * P, "the chosen row is filled") eq(ink(3), picker.colours.pressed_text) eq(ink(1), picker.colours.text)
local down = quads_in(picker.rows_group, "ui/theme/sort_down.png")
eq(#down, 1) eq(#quads_in(picker.rows_group, "ui/theme/sort_up.png"), 0)
local mx, my, mw, mh = quad_at(down[1])
eq(mx, rx + picker.content_width - 6 * P) eq(my, ry + 2 * 13 * P + 4 * P) eq(mw, 5 * P) eq(mh, 5 * P)
eq(down[1].tint, picker.colours.pressed_text, "the mark is in the text's colour")
bar:choose(2)
eq(#quads_in(picker.rows_group, "ui/theme/sort_up.png"), 1, "turned round: ascending is sort_up")
eq(#quads_in(picker.rows_group, "ui/theme/sort_down.png"), 0)
bar:choose(1)
fx, fy = fill()
eq(fy, ry + 13 * P, "name, in its first direction: ascending")
eq(#quads_in(picker.rows_group, "ui/theme/sort_up.png"), 1)
bar:choose(nil)
fx, fy = fill()
eq(fy, ry, "default restores the first row")
eq(#quads_in(picker.rows_group, "ui/theme/sort_up.png") + #quads_in(picker.rows_group, "ui/theme/sort_down.png"), 0)
"#],
    );
    rig.opened();
}

#[test]
fn pressing_a_sort_row_chooses_it_and_the_chosen_row_again_turns_it_round_and_default_when_chosen_does_nothing()
 {
    let mut rig = rig(
        &format!(r"new_window(120, 100) new_bar() {MARKS}"),
        &[
            r#"
bar:view({row("b", "x", 1), row("a", "x", 2)})
bar.sort_button.on_click()
marks()
"#,
            r#"
eq(bar.sort_index, 2, "the people row: chosen in its first direction") eq(bar.direction, "descending") eq(changes, 1)
expect(bar.picker ~= nil, "the picker stays open after a functional press")
marks()
"#,
            r#"
eq(bar.sort_index, 2) eq(bar.direction, "ascending", "the chosen row again turns it round") eq(changes, 2)
marks()
"#,
            r#"
eq(bar.sort_index, nil, "default restores") eq(changes, 3)
marks()
"#,
            r#"eq(changes, 3, "default when chosen does nothing")"#,
        ],
    );
    rig.opened();
    click(&mut rig, "row3");
    rig.opened();
    click(&mut rig, "row3");
    rig.opened();
    click(&mut rig, "row1");
    rig.opened();
    click(&mut rig, "row1");
    rig.opened();
}

// ---------------------------------------------------------------------------------------------
// Hover, change and tooltips (rule 13)
// ---------------------------------------------------------------------------------------------

#[test]
fn a_real_hover_over_a_box_row_and_a_sort_row_fills_it_with_row_hover_and_leaving_removes_it() {
    let mut rig = rig(
        &format!(r"new_window(120, 100) new_bar() {MARKS}"),
        &[
            r#"
bar:view({row("a", "ringfort", 1), row("b", "crannog", 2)})
bar.filter_button.on_click()
marks()
"#,
            r#"
local picker = bar.picker
local qx, qy, qw, qh = quad_at(scene.quads[picker.hover_quad])
local rx, ry = offset_of(picker.rows_group)
eq(qy, ry + 13 * P, "the second box row (ringfort) is filled")
eq(qx, offset_of(picker.group) + P, "between the panel's side lines")
eq(qh, 13 * P)
eq(scene.quads[picker.hover_quad].tint, picker.colours.row_hover)
bar.sort_button.on_click()
marks()
"#,
            r#"
local picker = bar.picker
local qx, qy = quad_at(scene.quads[picker.hover_quad])
local rx, ry = offset_of(picker.rows_group)
eq(qy, ry + 2 * 13 * P, "the people row")
"#,
            r#"
local qx, qy = quad_at(scene.quads[bar.picker.hover_quad])
expect(qy < -1e6, "leaving removes the fill")
bar:choose(1)
marks()
"#,
            r#"
local qx, qy = quad_at(scene.quads[bar.picker.hover_quad])
expect(qy < -1e6, "the chosen row keeps its own fill, with no hover fill over it")
local cx, cy = quad_at(scene.quads[bar.picker.chosen_quad])
expect(cy > -1e6, "and the chosen fill is there")
"#,
        ],
    );
    rig.opened();
    let ringfort = point(&rig, "row2");
    hover(&mut rig, ringfort);
    rig.opened();
    let people = point(&rig, "row3");
    hover(&mut rig, people);
    rig.opened();
    hover(&mut rig, (700.0, 500.0));
    rig.opened();
    let name = point(&rig, "row2");
    hover(&mut rig, name);
    rig.opened();
}

#[test]
fn a_change_closes_an_open_locked_tooltip_and_opening_a_picker_does_not() {
    let mut rig = rig(
        &format!(r"new_window(120, 100) new_bar() {MARKS} {PROBE}"),
        &[
            r#"
bar:view({row("a", "ringfort", 1), row("b", "crannog", 2)})
marks()
mark("probe", 630, 420)
"#,
            r#"
eq(count_hits("tooltip_panel_"), 1, "the tooltip is open over the probe")
"#,
            r#"
eq(count_hits("tooltip_panel_"), 1, "it was locked, so moving off does not close it")
"#,
            r#"
eq(count_hits("tooltip_panel_"), 1, "opening a picker closes no tooltip")
expect(bar.picker ~= nil)
marks()
"#,
            r#"
eq(changes, 1)
eq(count_hits("tooltip_panel_"), 0, "a change closes every open tooltip")
expect(bar.picker ~= nil, "and the picker stays open")
"#,
        ],
    );
    rig.opened();
    let probe = point(&rig, "probe");
    hover(&mut rig, probe);
    for _ in 0..150 {
        frame(&mut rig);
    }
    rig.opened();
    hover(&mut rig, (700.0, 550.0));
    for _ in 0..5 {
        frame(&mut rig);
    }
    rig.opened();
    click(&mut rig, "filter_button");
    rig.opened();
    click(&mut rig, "row1");
    rig.opened();
}

// ---------------------------------------------------------------------------------------------
// Too tall (rule 13)
// ---------------------------------------------------------------------------------------------

#[test]
fn a_picker_whose_rows_do_not_fit_is_as_tall_as_the_content_leaves_and_its_rows_scroll_under_the_all_button()
 {
    let mut rig = rig(
        &format!(
            r#"
new_window(120, 100)
list = lists.new{{window = W, x = 0, y = 0, width = 120 * P, rows = 2, items = {{"1", "2", "3", "4", "5", "6", "7", "8", "9", "10"}}}}
new_bar()
{MARKS}
"#
        ),
        &[
            r#"
local rows = {}
for index = 1, 12 do rows[index] = row("r" .. index, string.format("k%02d", index), index) end
bar:view(rows)
bar.filter_button.on_click()
local picker = bar.picker
local ox, oy = content_origin()
local x, y, w, h = hit_rect(picker.panel_key)
eq(y, oy, "the panel's top is the content's top")
eq(h, (100 - 18) * P, "as tall as that leaves")
eq(y + h, oy + (100 - 17) * P - P, "its bottom is still a pixel above the buttons")
local all_x, all_y = quad_at({x = picker.all.x, y = picker.all.y, group = picker.group})
mark("all_at", all_x, all_y)
local rx, ry = offset_of(picker.rows_group)
mark("rows_at", rx, ry)
local clip = scene.groups[picker.rows_group].clip
eq(clip.y, y + 3 * P + 16 * P, "the rows are clipped under the all button")
eq(clip.height, h - 6 * P - 16 * P)
eq(clip.x, x + P) eq(clip.width, w - 2 * P)
eq(list:scroll_position(), 0)
marks()
"#,
            r#"
local picker = bar.picker
local ox, oy = content_origin()
local x, y, w, h = hit_rect(picker.panel_key)
local all_x, all_y = quad_at({x = picker.all.x, y = picker.all.y, group = picker.group})
local ax, ay = point_of("all_at")
eq(all_x, ax) eq(all_y, ay, "the all button does not move")
local rx, ry = offset_of(picker.rows_group)
local bx, by = point_of("rows_at")
eq(ry, by - 13 * P, "one wheel line moves the rows 13 pixels")
eq(list:scroll_position(), 0, "the list under the picker stays where it was")
-- The scroll is limited at the last row.
for _ = 1, 40 do picker:scroll({kind = "scroll", unit = "lines", amount = -1}) end
local _, last = offset_of(picker.rows_group)
eq(last, by - (12 * 13 - (82 - 6 - 16)) * P, "scrolled to the end and no further")
for _ = 1, 40 do picker:scroll({kind = "scroll", unit = "lines", amount = 1}) end
local _, first = offset_of(picker.rows_group)
eq(first, by, "and back to the start and no further")
"#,
        ],
    );
    rig.opened();
    let rows_group_row = point(&rig, "row1");
    // The wheel over a row of the picker, which is over the list.
    wheel(&mut rig, rows_group_row, -1);
    rig.opened();
}

// ---------------------------------------------------------------------------------------------
// A list may choose the ticks its filter starts with (CK-304)
// ---------------------------------------------------------------------------------------------

#[test]
fn a_bar_made_with_no_starting_ticks_or_an_empty_list_of_them_starts_with_nothing_ticked_as_before()
{
    let mut rig = rig(
        r"new_window(120, 100)",
        &[r#"
for _, extra in ipairs({{}, {ticked = {}}}) do
  new_bar(extra)
  eq(bar.ticks, 0, "nothing ticked")
  expect(bar.filter_button.selected ~= true, "the filter button is not lit")
  local rows = {row("a", "ringfort", 1), row("b", "crannog", 2)}
  eq(names(bar:view(rows)), "a,b", "everything shows")
  eq(line_text(bar.count), "", "no count")
  bar:destroy()
end
expect(not pcall(new_bar, {ticked = "none"}), "the argument is checked: it is a list or nothing")
"#],
    );
    rig.opened();
}

#[test]
fn a_bar_made_with_one_starting_tick_is_one_the_player_ticked_by_hand_and_all_clears_it() {
    let mut rig = rig(
        r#"new_window(120, 100) new_bar{ticked = {{group = "kind", value = "ringfort"}}}"#,
        &[r#"
eq(bar.ticks, 1, "one box ticked")
expect(bar.filter_button.selected == true, "the filter button is drawn selected at once")
eq(changes, 0, "making the bar is not a change: no callback")
local rows = {row("a", "ringfort", 1), row("b", "crannog", 2), row("c", "ringfort", 3)}
eq(names(bar:view(rows)), "a,c", "the rows are filtered by the ordinary rule")
eq(line_text(bar.count), "2 of 3", "the count shows")
-- The picker shows the box ticked and "all" not selected.
bar.filter_button.on_click()
local picker = bar.picker
local ticked = {}
for _, r in ipairs(picker.rows) do
  if r.entry.kind == "box" then ticked[r.entry.value] = r.tick ~= nil end
end
eq(ticked.ringfort, true) eq(ticked.crannog, false)
expect(picker.all.selected ~= true, "all is not the chosen look")
-- "all" clears it, as for a tick made by hand.
bar:clear()
eq(bar.ticks, 0)
expect(bar.filter_button.selected ~= true, "unlit")
eq(names(bar:view(rows)), "a,b,c")
eq(line_text(bar.count), "")
eq(changes, 1, "the clear is a change")
"#],
    );
    rig.opened();
}

#[test]
fn a_new_bar_for_the_same_list_starts_from_its_ticks_again_whatever_became_of_the_last() {
    let mut rig = rig(
        r"new_window(120, 100)",
        &[r#"
local start = {{group = "kind", value = "ringfort"}, {group = "kind", value = "crannog"}, {group = "kind", value = "ringfort"}}
new_bar{ticked = start}
eq(bar.ticks, 2, "a box given twice is one box")
bar:clear()
eq(bar.ticks, 0)
bar:destroy()
eq(#start, 3, "the caller's list is not changed") eq(start[1].value, "ringfort")
new_bar{ticked = start}
eq(bar.ticks, 2, "the next bar starts from them again")
expect(bar.filter_button.selected == true, "lit again")
bar:toggle(1, "crannog")
eq(bar.ticks, 1)
bar:destroy()
new_bar{ticked = start}
eq(bar.ticks, 2, "and again, after a tick by hand")
"#],
    );
    rig.opened();
}

#[test]
fn a_starting_tick_no_row_has_is_still_a_ticked_box_and_a_bad_ticked_list_is_refused_creating_nothing()
 {
    let mut rig = rig(
        r"new_window(120, 100)",
        &[r#"
new_bar{ticked = {{group = "kind", value = "monastery"}}}
local rows = {row("a", "ringfort", 1)}
eq(names(bar:view(rows)), "", "nothing matches the ticked value")
bar.filter_button.on_click()
local found = false
for _, r in ipairs(bar.picker.rows) do
  if r.entry.kind == "box" and r.entry.value == "monastery" then found = r.tick ~= nil end
end
expect(found, "the value is a box, ticked, as for one ticked by hand")
bar:destroy()
local before = #lines
for _, bad in ipairs({
  {ticked = 5}, {ticked = {{group = "nope", value = "x"}}}, {ticked = {{group = "kind"}}},
  {ticked = {{group = "kind", value = 3}}}, {ticked = {"kind"}},
}) do
  local ok = pcall(new_bar, bad)
  expect(not ok, "refused")
end
eq(#lines, before, "no line was made by a refused bar")
"#],
    );
    rig.opened();
}
