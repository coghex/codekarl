//! List bar view filtering, sorting, buttons, and filter picker tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// The bar's choices (rules 5 to 7)
// ---------------------------------------------------------------------------------------------

#[test]
fn with_nothing_ticked_and_the_default_order_view_returns_the_callers_own_rows_in_their_order() {
    let mut rig = rig(
        r"new_window(120, 100) new_bar()",
        &[r#"
local rows = {row("Rath", "ringfort", 30), row("Nas", "royal_site", 10), row("Cruach", "crannog", 20)}
local shown = bar:view(rows)
expect(shown ~= rows, "a new array")
eq(#shown, 3)
for index = 1, 3 do expect(shown[index] == rows[index], "the caller's own table " .. index) end
eq(names(shown), "Rath,Nas,Cruach")
eq(changes, 0, "view is not a change")
"#],
    );
    rig.opened();
}

#[test]
fn the_filter_ors_within_a_group_ands_across_groups_and_leaves_a_group_with_nothing_ticked_alone() {
    let mut rig = rig(
        r#"
new_window(120, 100)
local religion = {}
new_bar{groups = {{key = "kind", label = "kind"}, {key = "faith", label = "faith"}}}
"#,
        &[r#"
local function r(name, kind, faith) return {name = name, filter = {kind = kind, faith = faith}} end
local rows = {
  r("a", "ringfort", "christian"), r("b", "royal_site", "pagan"), r("c", "crannog", "christian"),
  r("d", {"ringfort", "crannog"}, "christian"), r("e", nil, "christian"), r("f", "ringfort", nil),
}
bar:view(rows)
bar:toggle(1, "ringfort")
eq(names(bar:view(rows)), "a,d,f", "one box")
bar:toggle(1, "royal_site")
eq(names(bar:view(rows)), "a,b,d,f", "two boxes of one group show either value; an array passes on any of its values")
bar:toggle(1, "royal_site")
bar:toggle(2, "christian")
eq(names(bar:view(rows)), "a,d", "a box in each of two groups: both must match; a row with no value for a ticked group does not pass")
bar:clear()
eq(names(bar:view(rows)), "a,b,c,d,e,f", "nothing ticked excludes nothing")
bar:toggle(2, "pagan")
eq(names(bar:view(rows)), "b", "the second group alone")
"#],
    );
    rig.opened();
}

#[test]
fn a_number_sort_is_in_its_first_direction_then_the_other_with_stable_ties_and_missing_values_last()
{
    let mut rig = rig(
        r"new_window(120, 100) new_bar()",
        &[r#"
local rows = {
  row("a", "x", 5), row("b", "x", nil), row("c", "x", 30), row("d", "x", 5), row("e", "x", 100), row("f", "x", nil), row("g", "x", 9),
}
bar:view(rows)
bar:choose(2) -- people, descending first
eq(names(bar:view(rows)), "e,c,g,a,d,b,f", "most first; equal values in the given order; no value last, in the given order")
bar:choose(2)
eq(names(bar:view(rows)), "a,d,g,c,e,b,f", "pressed again: fewest first; ties still in the given order; no value still last")
bar:choose(nil)
eq(names(bar:view(rows)), "a,b,c,d,e,f,g", "default restores the given order")
bar:choose(nil)
eq(changes, 3, "default when chosen does nothing")
-- Numbers compare as numbers, not as text: 9 before 100.
bar:choose(2) bar:choose(2)
local ordered = bar:view(rows)
eq(ordered[3].name .. ordered[4].name .. ordered[5].name, "gce", "9, 30, 100: as numbers, not as text")
"#],
    );
    rig.opened();
}

#[test]
fn a_text_sort_ignores_case_and_counts_the_acute_vowels_as_plain_ones() {
    let mut rig = rig(
        r"new_window(120, 100) new_bar()",
        &[r#"
local rows = {row("\u{C1}th Cliath", "x", 1), row("an N\u{E1}s", "x", 1), row("Eamhain", "x", 1), row("Ard Macha", "x", 1)}
bar:view(rows)
bar:choose(1)
eq(names(bar:view(rows)), "an N\u{E1}s,Ard Macha,\u{C1}th Cliath,Eamhain")
bar:choose(1)
eq(names(bar:view(rows)), "Eamhain,\u{C1}th Cliath,Ard Macha,an N\u{E1}s", "descending is the same order reversed")
bar.direction = "ascending"
local english = {row("Zell", "x", 1), row("\u{DE}ored", "x", 1), row("Tilbury", "x", 1), row("\u{C6}thelred", "x", 1), row("Alhmund", "x", 1)}
eq(names(bar:view(english)), "\u{C6}thelred,Alhmund,\u{DE}ored,Tilbury,Zell", "ash sorts as ae and thorn as th")
"#],
    );
    rig.opened();
}

// ---------------------------------------------------------------------------------------------
// The buttons and the count (rules 8 and 9)
// ---------------------------------------------------------------------------------------------

#[test]
fn the_two_buttons_sit_under_the_list_at_the_content_edge_with_their_labels_and_are_lit_by_the_choices()
 {
    let mut rig = rig(
        r"new_window(120, 100) new_bar()",
        &[r#"
local ox, oy = content_origin()
local filter, sort = bar.filter_button, bar.sort_button
local fw, fh = filter:size()
local sw, sh = sort:size()
eq(fw, 13 * P) eq(fh, 15 * P) eq(sw, 13 * P) eq(sh, 15 * P)
-- The content is 120 by 100 UI pixels: the sort button's right edge is the content's, the filter button is 16 pixels left of it, and
-- both tops are 17 pixels above the content's bottom edge.
eq(sort.x + sw, 120 * P, "sort right edge")
eq(filter.x, sort.x - 16 * P, "filter 16 pixels left")
eq(sort.y, (100 - 17) * P, "top 17 above the bottom")
eq(filter.y, sort.y)
local x, y, w, h = hit_rect(sort.key)
eq(x, ox + sort.x) eq(y, oy + sort.y) eq(w, 13 * P) eq(h, 15 * P)
eq(labels[filter.key], "filter") eq(labels[sort.key], "sort")
expect(filter.selected ~= true and sort.selected ~= true, "neither lit at the start")
local rows = {row("a", "ringfort", 1), row("b", "crannog", 2)}
bar:view(rows)
bar:toggle(1, "ringfort")
expect(filter.selected == true and sort.selected ~= true, "a ticked box lights the filter button only")
bar:toggle(1, "ringfort")
expect(filter.selected ~= true, "unticked: unlit")
bar:choose(1)
expect(sort.selected == true and filter.selected ~= true, "a chosen sort lights the sort button")
bar:choose(1)
expect(sort.selected == true, "the other direction is still not the default order")
bar:choose(nil)
expect(sort.selected ~= true, "the default order: unlit")
-- A window of another size moves them with it.
W:set_content_size(80 * P, 60 * P)
eq(bar.sort_button.x + sw, 80 * P) eq(bar.sort_button.y, 43 * P)
"#],
    );
    rig.opened();
}

#[test]
fn the_count_reads_n_of_m_beside_the_filter_button_only_while_a_box_is_ticked() {
    let mut rig = rig(
        r"new_window(120, 100) new_bar()",
        &[r#"
local rows = {row("a", "ringfort", 1), row("b", "crannog", 2), row("c", "ringfort", 3)}
bar:view(rows)
eq(line_text(bar.count), "", "nothing drawn with nothing ticked")
eq(#bar.count.glyphs, 0)
bar:toggle(1, "ringfort")
bar:view(rows)
eq(line_text(bar.count), "2 of 3")
local runs = bar.count.test_runs
eq(runs[1].text, "2") eq(runs[1].colour, theme_lib.colour("number"))
eq(runs[2].text, " of ") eq(runs[2].colour, theme_lib.colour("dim"))
eq(runs[3].text, "3") eq(runs[3].colour, theme_lib.colour("number"))
local x, y = line_at(bar.count)
local ox, oy = content_origin()
eq(x + bar.count.width * P, ox + bar.filter_button.x - 5 * P, "its right end is 5 pixels left of the filter button")
eq(y, oy + bar.filter_button.y + 2 * P, "its top is 2 pixels below the buttons' top")
bar:view({row("a", "ringfort", 1)})
eq(line_text(bar.count), "1 of 1", "the numbers of the last view")
bar:clear()
bar:view(rows)
eq(#bar.count.glyphs, 0, "unticked: nothing drawn")
"#],
    );
    rig.opened();
}

// ---------------------------------------------------------------------------------------------
// The filter picker (rules 10, 11, 13)
// ---------------------------------------------------------------------------------------------

#[test]
fn the_filter_picker_of_one_group_is_a_titleless_panel_with_an_all_button_and_the_boxes_in_label_order()
 {
    let mut rig = rig(
        &format!(r"new_window(120, 100) new_bar() {MARKS}"),
        &[r#"
bar:view({row("a", "royal_site", 1), row("b", "ringfort", 2), row("c", "crannog", 3), row("d", "monastery", 4), row("e", "ringfort", 5)})
bar.filter_button.on_click()
local picker = bar.picker
expect(picker ~= nil and picker.kind == "filter")
local ox, oy = content_origin()
local function px(font_text) return font.layout(font_text).width end
local widest = math.max(px("royal site") + 12, (button.measure("all")) // P)
eq(picker.content_width, (widest + 4) * P, "the content is 4 wider than the widest")
local width, height = picker.content_width + 8 * P, (16 + 4 * 13) * P + 6 * P
local x, y, w, h = hit_rect(picker.panel_key)
eq(w, width, "8 wider than its content") eq(h, height, "6 taller than its content")
eq(x + w, ox + 120 * P, "its right edge is the content's right edge")
eq(y + h, oy + (100 - 17) * P - P, "one clear pixel above the buttons' top")
-- The all button, at the content's top left (4 from the left, 3 from the top).
local gx, gy = offset_of(picker.group)
eq(gx, x) eq(gy, y)
eq(picker.all.x, 4 * P) eq(picker.all.y, 3 * P)
expect(picker.all.selected == true, "all is lit with nothing ticked")
-- Rows from 16 pixels below the content's top, 13 high.
local rx, ry = offset_of(picker.rows_group)
eq(rx, x + 4 * P) eq(ry, y + 3 * P + 16 * P)
local boxes = {"crannog", "monastery", "ringfort", "royal site"}
local found = lines_in(picker.rows_group)
eq(#found, 4, "no heading with one group")
for index, label in ipairs(boxes) do
  eq(line_text(found[index]), label, "box " .. index)
  local lx, ly = line_at(found[index])
  eq(lx, rx + 12 * P) eq(ly, ry + (index - 1) * 13 * P + P)
  eq(found[index].test_runs[1].colour, picker.colours.text)
end
-- The first box's outline: 7 by 7, one pixel thick, 1 in and 3 down.
local outline = quads_in(picker.rows_group, "ui/theme/white.png")
local seen = {}
for _, quad in ipairs(outline) do
  local qx, qy, qw, qh = quad_at(quad)
  if qy >= ry and qy < ry + 13 * P and qx >= rx and qx < rx + 8 * P and qw < 8 * P then
    seen[#seen + 1] = string.format("%g,%g,%g,%g", qx - rx, qy - ry, qw, qh)
  end
end
table.sort(seen)
local wanted = {"2,6,14,2", "2,18,14,2", "14,8,2,10", "2,8,2,10"}
table.sort(wanted)
eq(table.concat(seen, ";"), table.concat(wanted, ";"), "a 7 by 7 outline one pixel thick, 1 in and 3 down")
"#],
    );
    rig.opened();
}

#[test]
fn the_filter_picker_of_three_groups_has_a_heading_row_before_each_and_every_row_in_place() {
    let mut rig = rig(
        r#"
new_window(120, 200)
new_bar{groups = {{key = "kind", label = "type"}, {key = "faith", label = "religion"}, {key = "tribe", label = "culture"}}}
"#,
        &[r#"
local function r(name, kind, faith, tribe) return {name = name, filter = {kind = kind, faith = faith, tribe = tribe}} end
bar:view({r("a", "clergy", "christian", "laigin"), r("b", "peasant", "pagan", "ulaid"), r("c", "peasant", "christian", "laigin")})
bar.filter_button.on_click()
local picker = bar.picker
local rx, ry = offset_of(picker.rows_group)
local found = lines_in(picker.rows_group)
local expected = {"type", "clergy", "peasant", "religion", "christian", "pagan", "culture", "laigin", "ulaid"}
eq(#found, #expected)
for index, label in ipairs(expected) do
  eq(line_text(found[index]), label, "row " .. index)
  local x, y = line_at(found[index])
  eq(y, ry + (index - 1) * 13 * P + P, "one pixel below the row's top: " .. label)
  local heading = label == "type" or label == "religion" or label == "culture"
  eq(x, rx + (heading and P or 12 * P), label)
  eq(found[index].test_runs[1].colour, heading and theme_lib.colour("dim") or picker.colours.text, label .. " colour")
end
-- 16 pixels for the all button, then nine rows.
local _, _, _, h = hit_rect(picker.panel_key)
eq(h, (16 + 9 * 13) * P + 6 * P)
"#],
    );
    rig.opened();
}

#[test]
fn a_ticked_box_draws_its_centre_square_and_all_is_lit_only_with_nothing_ticked() {
    let mut rig = rig(
        r"new_window(120, 100) new_bar()",
        &[r#"
local rows = {row("a", "ringfort", 1), row("b", "crannog", 2)}
bar:view(rows)
bar.filter_button.on_click()
local picker = bar.picker
local function squares()
  local found = {}
  for _, quad in ipairs(quads_in(picker.rows_group, "ui/theme/white.png")) do
    if quad.w == 3 * P and quad.h == 3 * P then found[#found + 1] = quad end
  end
  return found
end
eq(#squares(), 0, "no centre square with nothing ticked")
expect(picker.all.selected == true)
bar:toggle(1, "ringfort") -- the second box (crannog, ringfort)
local found = squares()
eq(#found, 1, "one centre square")
local rx, ry = offset_of(picker.rows_group)
local qx, qy = quad_at(found[1])
eq(qx, rx + 3 * P) eq(qy, ry + 13 * P + 5 * P, "the 3 by 3 centre of the second box's 7 by 7 outline")
eq(found[1].tint, picker.colours.text, "in the text colour")
expect(picker.all.selected ~= true, "all is not lit with a box ticked")
bar:toggle(1, "ringfort")
eq(#squares(), 0, "unticked: the square goes")
expect(picker.all.selected == true)
"#],
    );
    rig.opened();
}

#[test]
fn all_unticks_every_box_and_calls_on_change_once_and_only_when_a_box_was_ticked() {
    let mut rig = rig(
        &format!(r"new_window(120, 100) new_bar() {MARKS}"),
        &[
            r#"
local rows = {row("a", "ringfort", 1), row("b", "crannog", 2)}
bar:view(rows)
bar.filter_button.on_click()
bar:toggle(1, "ringfort")
bar:toggle(1, "crannog")
eq(changes, 2)
local x, y, w, h = hit_rect(bar.picker.all.key)
mark("all", x + w / 2, y + h / 2)
"#,
            r#"
eq(bar.ticks, 0, "every box unticked")
eq(changes, 3, "on_change once for the press")
expect(bar.picker ~= nil, "the picker stays open")
expect(bar.picker.all.selected == true)
expect(bar.filter_button.selected ~= true)
"#,
            r#"
-- Pressing it with nothing ticked changes nothing.
local x, y, w, h = hit_rect(bar.picker.all.key)
mark("all", x + w / 2, y + h / 2)
"#,
            r#"eq(changes, 3, "nothing ticked: no change")"#,
        ],
    );
    rig.opened();
    click(&mut rig, "all");
    rig.opened();
    rig.opened();
    click(&mut rig, "all");
    rig.opened();
}

#[test]
fn a_value_that_leaves_the_rows_stays_a_box_while_ticked_and_a_new_value_appears_in_an_open_picker()
{
    let mut rig = rig(
        r"new_window(120, 100) new_bar()",
        &[r#"
local function boxes()
  local out = {}
  for _, entry in ipairs(bar.picker.entries) do out[#out + 1] = entry.label end
  return table.concat(out, ",")
end
bar:view({row("a", "ringfort", 1), row("b", "crannog", 2)})
bar.filter_button.on_click()
eq(boxes(), "crannog,ringfort")
bar:toggle(1, "crannog")
-- The crannog leaves the rows: its box stays while it is ticked.
bar:view({row("a", "ringfort", 1)})
eq(boxes(), "crannog,ringfort", "ticked, so it stays")
bar:toggle(1, "crannog")
bar:view({row("a", "ringfort", 1)})
eq(boxes(), "ringfort", "unticked, so it goes")
-- A value new to the rows appears in the open picker after the next view.
local before = bar.picker
bar:view({row("a", "ringfort", 1), row("c", "royal_site", 3)})
eq(boxes(), "ringfort,royal site")
expect(bar.picker ~= before and bar.picker.kind == "filter" and not bar.picker.closed, "the picker is made again, and is open")
expect(before.closed, "the old one is gone")
eq(count_hits("listbar_box"), 2, "the old picker keys are gone")
-- With the boxes the same the picker is kept.
local kept = bar.picker
bar:view({row("a", "ringfort", 1), row("c", "royal_site", 3)})
expect(bar.picker == kept, "the same boxes keep the same picker")
"#],
    );
    rig.opened();
}

/// A group's `fixed` values (CK-463) are always boxes, before the values the rows add and in their own order, whether or not any row
/// has them; unticking one never removes it.
#[test]
fn a_groups_fixed_values_are_always_boxes_first_and_in_their_order() {
    let mut rig = rig(
        r"new_window(120, 100) new_bar{groups = {{key = 'kind', label = 'kind', fixed = {'royal_site', 'ringfort'}}}}",
        &[r#"
local function values()
  local out = {}
  for _, box in ipairs(bar.boxes[1]) do out[#out + 1] = box.value end
  return table.concat(out, ",")
end
bar:view({row("a", "crannog", 1)})
eq(values(), "royal_site,ringfort,crannog", "the fixed values first, then what the rows add")
eq(bar.boxes[1][1].label, "royal site")
bar:toggle(1, "royal_site")
bar:view({row("a", "crannog", 1)})
eq(values(), "royal_site,ringfort,crannog", "ticked and no row has it: still a box")
eq(#bar:view({row("a", "crannog", 1)}), 0, "a ticked value no row has lets no row through")
bar:toggle(1, "royal_site")
bar:view({row("a", "crannog", 1)})
eq(values(), "royal_site,ringfort,crannog", "unticked: it stays")
bar:view({})
eq(values(), "royal_site,ringfort", "with no rows at all the fixed values are the boxes")
expect(not pcall(lb.new, {window = W, groups = {{key = "k", label = "k", fixed = 3}}}), "fixed must be a list")
expect(not pcall(lb.new, {window = W, groups = {{key = "k", label = "k", fixed = {1}}}}), "fixed values are strings")
"#],
    );
    rig.opened();
}
