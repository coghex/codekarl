//! Settings window scroll wheel accumulation, tabs, general/map sliders, and button flow tests.

use super::*;

fn settings_input_wheel_case(target: &str) {
    let setup = match target {
        "name" => {
            r#"
local s = require("lib.settings_window").current()
expect(s.selected == "input")
mark_settings()
local pause
for _, line in ipairs(lines_in(s.page.rows_group)) do
  if line_text(line) == "pause" then pause = line end
end
expect(pause ~= nil, "the pause action name is present")
local x, y = line_at(pause)
mark("wheel_target", x + 2, y + 2)
"#
        }
        "slot" => {
            r#"
local s = require("lib.settings_window").current()
expect(s.selected == "input")
mark_settings()
local x, y, w, h = hit_rect(s.controls.key_slots.time_pause[1].key)
mark("wheel_target", x + w / 2, y + h / 2)
"#
        }
        "menu" => {
            r#"
local s = require("lib.settings_window").current()
expect(s.selected == "input")
s.page:set_scroll(s.controls.key_slots.close[1].y - 80 * P)
mark_settings()
local x, y, w, h = hit_rect(s.controls.key_slots.close[1].key)
mark("wheel_target", x + w / 2, y + h / 2)
"#
        }
        _ => panic!("unknown settings wheel target {target}"),
    };
    let steps = [
        r"mark_settings()",
        r"mark_settings()",
        setup,
        r#"
local s = require("lib.settings_window").current()
expect(s.page.scroll > 0, "a real wheel event scrolls the input rows")
"#,
    ];
    let mut rig = settings_rig(&steps);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    let at = point(&rig, "wheel_target");
    let hit = key_at(&rig, at);
    let expected = if target == "name" {
        "settings_input_area_"
    } else {
        "settings_key_slot_"
    };
    assert!(
        hit.starts_with(expected),
        "wheel target {target} should hit {expected}, got {hit} at {at:?}"
    );
    rig.feed(&[PointerEvent::Scroll {
        position: points(at.0, at.1),
        amount: -256,
        unit: ScrollUnit::Lines,
    }]);
    frame(&mut rig);
    // The queued assertion runs in the next opened callback.
    rig.opened();
}

/// The input tab scrolled to the Lua expression `start`, the list area marked as `wheel_target`, and `probe` queued for after the wheel steps.
fn settings_input_scroll_rig(start: &str, probe: &str) -> (Rig, (f64, f64)) {
    let setup = format!(
        r#"
local s = require("lib.settings_window").current()
expect(s.selected == "input")
s.page:set_scroll({start})
mark_settings()
local x, y, w, h = hit_rect(s.page.area_key)
mark("wheel_target", x + w / 2, y + h / 2)
"#
    );
    let mut rig = settings_rig(&[r"mark_settings()", r"mark_settings()", &setup, probe]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    let at = point(&rig, "wheel_target");
    (rig, at)
}

/// Feeds one pointer wheel event per amount (fixed point, 256 per point) and runs the queued probe.
fn settings_input_wheel_points(rig: &mut Rig, at: (f64, f64), amounts: &[i32]) {
    for &amount in amounts {
        rig.feed(&[PointerEvent::Scroll {
            position: points(at.0, at.1),
            amount,
            unit: ScrollUnit::Points,
        }]);
    }
    frame(rig);
    rig.opened();
}

#[test]
fn settings_input_small_wheel_steps_up_add_up() {
    let (mut rig, at) = settings_input_scroll_rig(
        "20",
        r#"eq(require("lib.settings_window").current().page.scroll, 18, "two one-point steps up move two points")"#,
    );
    settings_input_wheel_points(&mut rig, at, &[256, 256]);
}

#[test]
fn settings_input_small_wheel_steps_down_add_up() {
    let (mut rig, at) = settings_input_scroll_rig(
        "20",
        r#"eq(require("lib.settings_window").current().page.scroll, 22, "two one-point steps down move two points")"#,
    );
    settings_input_wheel_points(&mut rig, at, &[-256, -256]);
}

#[test]
fn settings_input_wheel_fractions_accumulate_and_only_the_drawing_snaps() {
    let (mut rig, at) = settings_input_scroll_rig(
        "20",
        r#"
local s = require("lib.settings_window").current()
local ui = require("lib.ui")
eq(s.page.scroll, 18.5, "three half-point steps keep their sum")
eq(s.page.bar.owner.scroll(), ui.snap(18.5), "the bar reads the snapped position")
local _, y = hit_rect(s.controls.key_slots.time_pause[1].key)
local top = s.page.bar.top
s.page:set_scroll(ui.snap(18.5))
local _, snapped_y = hit_rect(s.controls.key_slots.time_pause[1].key)
eq(y, snapped_y, "the hit regions are where the snapped position puts them")
eq(s.page.bar.top, top, "the thumb is where the snapped position puts it")
"#,
    );
    settings_input_wheel_points(&mut rig, at, &[128, 128, 128]);
}

#[test]
fn settings_input_wheel_opposite_fractions_cancel() {
    let (mut rig, at) = settings_input_scroll_rig(
        "20",
        r#"eq(require("lib.settings_window").current().page.scroll, 20, "equal steps in both directions return to the start")"#,
    );
    settings_input_wheel_points(&mut rig, at, &[64, -64, 192, -192]);
}

#[test]
fn settings_input_wheel_clamps_at_the_top_and_keeps_no_overshoot() {
    let (mut rig, at) = settings_input_scroll_rig(
        "0",
        r#"eq(require("lib.settings_window").current().page.scroll, 1, "steps past the top are not remembered")"#,
    );
    settings_input_wheel_points(&mut rig, at, &[256 * 3, -256]);
}

#[test]
fn settings_input_wheel_clamps_at_the_bottom_and_keeps_no_overshoot() {
    let (mut rig, at) = settings_input_scroll_rig(
        "require('lib.settings_window').current().page.row_height",
        r#"
local page = require("lib.settings_window").current().page
eq(page.scroll, page.row_height - page.row_view_height - 1, "steps past the bottom are not remembered")
"#,
    );
    settings_input_wheel_points(&mut rig, at, &[-256 * 3, 256]);
}

#[test]
fn settings_input_content_shrink_clamps_the_kept_position() {
    let (mut rig, at) = settings_input_scroll_rig(
        "require('lib.settings_window').current().page.row_height",
        r#"
local page = require("lib.settings_window").current().page
local greatest = page.row_height - page.row_view_height
eq(page.scroll, greatest, "the list is at its end")
page.row_height = page.row_height - 7.5
page:set_scroll(page.scroll)
eq(page.scroll, greatest - 7.5, "a shorter list clamps the kept position to its new end")
"#,
    );
    settings_input_wheel_points(&mut rig, at, &[-256]);
}

#[test]
fn settings_input_binding_change_keeps_a_fractional_scroll_position() {
    let mut rig = settings_rig(&[
        r"mark_settings()",
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
local slot = s.controls.key_slots.map_pan_down[2]
local greatest = s.page.row_height - s.page.row_view_height
s.page:set_scroll(math.min(math.max(0, slot.y - 80 * P) + 0.5, greatest - 0.5))
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil, "the lower slot is waiting for a key")
s.kept_scroll = s.page.scroll
expect(s.kept_scroll % 1 == 0.5, "the position is fractional")
finish_capture("Control+KeyK")
eq(s.page.scroll, s.kept_scroll, "applying a binding keeps the exact scroll position")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_slot_map_pan_down_2");
    rig.opened();
}

#[test]
fn settings_opens_from_the_menu_as_a_centred_resizable_window_with_six_side_tabs() {
    let mut rig = settings_rig(&[
        r#"
expect(not menu_button("settings").inactive, "settings is a live menu action")
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s ~= nil, "the menu's settings button opens the settings window")
local win = s.window
eq(win.title, "Settings")
eq(win.kind, "window")
expect(not win.fixed and not win.draggable and win.close_button ~= nil, "a close x, not draggable")
eq(s.selected, "general", "opens on general")
eq(#s.tab_order, 6)
eq(s.tab_order[1], "general") eq(s.tab_order[2], "graphics")
eq(s.tab_order[3], "colours") eq(s.tab_order[4], "map") eq(s.tab_order[5], "input") eq(s.tab_order[6], "development")
expect(s.tabs.graphics ~= nil and s.tabs.gameplay == nil, "graphics is present and gameplay is not")
local widest = math.max(font.layout("general").width, font.layout("graphics").width,
  font.layout("map").width, font.layout("input").width, font.layout("development").width)
eq(s.tab_width, (widest + 12) * P, "the reserved column includes development, the longest name")
eq(s.tabs.general.width, s.tab_width - 3 * P, "the tab fill stops three UI pixels before the divider")
eq(s.tabs.graphics.y - s.tabs.general.y, 13 * P, "tab rows are thirteen UI pixels tall")
eq(s.tabs.colours.y - s.tabs.graphics.y, 13 * P, "the colours row follows graphics")
eq(s.tabs.map.y - s.tabs.colours.y, 13 * P, "the map row follows colours")
expect(s.tabs.general.selected and s.tabs.general.frame.fill == theme_lib.kind("window").hot)
local x, y = win:position()
local w, h = win:size()
expect(math.abs(x + w / 2 - 400) <= P and math.abs(y + h / 2 - 300) <= P, "centred")
local _, _, _, divider_height = quad_at(scene.quads[s.divider])
eq(divider_height, s.content_height - 6 * P, "the divider ends six UI pixels above the content bottom")
local original = win
menu_button("settings").on_click()
eq(require("lib.settings_window").current().window, original, "a second opening raises the same window")
eq(count_hits("window_frame_"), 2, "there is one settings window beside the menu")
mark_settings()
"#,
        r#"
expect(menu.is_open(), "the menu stays open behind settings")
local s = require("lib.settings_window").current()
expect(s ~= nil and s.selected == "general")
"#,
        r#"
local s = require("lib.settings_window").current()
local a, b = s.window:position()
local w, h = s.window:size()
expect(math.abs(a + w / 2 - 500) <= P and math.abs(b + h / 2 - 350) <= P, "settings recentres after resize")
"#,
    ]);
    rig.opened();
    let settings = point(&rig, "settings");
    click_at(&mut rig, settings);
    rig.opened();
    let center_key = key_at(&rig, (400.0, 300.0));
    assert!(
        center_key.starts_with("window_frame_"),
        "settings is above the menu"
    );
    let _ = point(&rig, "settings_content_origin");
    rig.deliver_fixture_frame_at(1000, 700, 2);
    rig.opened();
}

#[test]
fn settings_general_sliders_choices_and_defaults_use_the_settings_calls() {
    let mut rig = settings_rig(&[
        r#"expect(not menu_button("settings").inactive)"#,
        r#"
local s = require("lib.settings_window").current()
expect(s ~= nil and s.selected == "general")
expect(not s.controls["lock timer"].enabled, "lock timer starts disabled")
eq(s.controls["show delay"].minimum, 0) eq(s.controls["show delay"].maximum, 2) eq(s.controls["show delay"].step, 0.1)
eq(s.controls["lock timer"].minimum, 0.3) eq(s.controls["lock timer"].maximum, 3) eq(s.controls["lock timer"].step, 0.1)
eq(#s.controls.lock, 3)
eq(s.controls.lock[3].y - s.controls.lock[1].y, 18 * P, "the choice row wraps to a second line")
expect(s.controls.lock[3].x == s.controls.lock[1].x, "wrapped rows start at the same left edge")
expect(s.controls.lock[2].selected, "the effective lock choice is selected")
eq(s.controls["lock timer"].value_label.line.colour, theme_lib.colour("dim"), "disabled timer value is dim")
eq(scene.quads[s.controls["lock timer"].track].tint, theme_lib.colour("dim"), "disabled timer track is dim")
for _, line in ipairs(lines_in(s.page.group)) do
  expect(line.x + line.width * P <= s.page.room + P, "general row stays within the content right edge")
end
mark_settings()
"#,
        r#"
eq(#fixture.calls, 0, "a disabled slider does not respond")
expect(fixture.tooltips.lock == "middle_mouse")
"#,
        r#"
expect(fixture.tooltips.lock == "timer", "choice writes through settings.set")
local s = require("lib.settings_window").current()
expect(s.controls["lock timer"].enabled, "timer choice enables its slider")
eq(fixture.calls[#fixture.calls][1], "set")
eq(fixture.calls[#fixture.calls][2], "ui.tooltips.lock")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
eq(s.controls["lock timer"].value, 3, "dragging the knob reaches the upper bound")
eq(fixture.calls[#fixture.calls][2], "ui.tooltips.lock_timer")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
local value = s.controls["show delay"].value
expect(value >= 0 and value <= 2 and math.abs(value * 10 - math.floor(value * 10 + 0.5)) < 1e-8,
  "show delay is snapped to a tenth")
eq(fixture.calls[#fixture.calls][2], "ui.tooltips.delay")
eq(line_text(s.controls["show delay"].value_label.line), string.format("%.1f s", value))
mark_settings()
"#,
        r#"
expect(#fixture.calls >= 3)
-- The general tab's defaults reset the tooltips and, with them, the place names (CK-423).
eq(fixture.calls[#fixture.calls][1], "reset")
eq(fixture.calls[#fixture.calls][2], "places")
eq(fixture.calls[#fixture.calls - 1][1], "reset")
eq(fixture.calls[#fixture.calls - 1][2], "tooltips")
eq(fixture.tooltips.delay, 0.3) eq(fixture.tooltips.lock, "middle_mouse") eq(fixture.tooltips.lock_timer, 1.5)
eq(fixture.map.pan_pixels_per_frame, 4, "reset affects only the current tab")
eq(require("lib.settings_window").current().selected, "general", "defaults keeps its tab selected")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_control_lock timer");
    rig.opened();
    click_marked(&mut rig, "settings_control_lock_3");
    rig.opened();
    drag_marked(
        &mut rig,
        "settings_slider_knob_lock timer",
        "settings_slider_right_lock timer",
    );
    rig.opened();
    click_marked(&mut rig, "settings_control_show delay");
    rig.opened();
    click_marked(&mut rig, "settings_control_defaults");
    rig.opened();
}

#[test]
fn settings_input_wheels_scroll_on_first_show_over_names_slots_and_the_menu_row() {
    for target in ["name", "slot", "menu"] {
        settings_input_wheel_case(target);
    }
}

#[test]
fn settings_input_defaults_keep_the_input_tab_marked_and_reset_scroll() {
    let mut rig = settings_rig(&[
        r"mark_settings()",
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
expect(s.selected == "input")
s.page:set_scroll(s.page.row_height)
expect(s.page.scroll > 0, "the input rows are scrolled before defaults")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "input", "defaults leaves the input tab marked")
eq(s.page.scroll, 0, "defaults starts the rows at the top")
eq(fixture.calls[#fixture.calls][1], "reset")
eq(fixture.calls[#fixture.calls][2], "bindings")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_control_defaults");
    rig.opened();
}

#[test]
fn settings_input_binding_changes_preserve_scroll_and_defaults_returns_to_top() {
    let mut rig = settings_rig(&[
        r"mark_settings()",
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
expect(s.selected == "input")
local slot = s.controls.key_slots.map_pan_down[2]
s.page:set_scroll(math.max(0, slot.y - 80 * P))
expect(s.page.scroll > 0, "the lower binding row is scrolled into view")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil, "the lower slot is waiting for a key")
local before = s.page.scroll
finish_capture("Control+KeyK")
eq(s.page.scroll, before, "applying a binding keeps the current scroll position")
expect(s.page.scroll > 0, "the changed list remains scrolled")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
eq(s.page.scroll, 0, "defaults starts at the top")
eq(s.selected, "input")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_slot_map_pan_down_2");
    rig.opened();
    click_marked(&mut rig, "settings_control_defaults");
    rig.opened();
}

#[test]
fn settings_general_slider_stays_live_during_a_drag_across_frame_updates() {
    let mut rig = settings_rig(&[
        r#"expect(not menu_button("settings").inactive)"#,
        r#"
mark_settings()
dragged_control = require("lib.settings_window").current().controls["show delay"]
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.controls["show delay"] == dragged_control, "the slider remains registered after the press frame")
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.controls["show delay"] == dragged_control, "the slider remains registered after the middle move")
eq(s.controls["show delay"].value, 1.0, "the middle move updates the value")
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.controls["show delay"] == dragged_control, "the slider remains registered after the final move")
eq(s.controls["show delay"].value, 2.0)
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.controls["show delay"] == dragged_control, "the slider remains registered through release")
eq(s.controls["show delay"].value, 2.0)
eq(line_text(s.controls["show delay"].value_label.line), "2.0 s", "the live value is shown")
eq(fixture.calls[#fixture.calls][1], "set")
eq(fixture.calls[#fixture.calls][2], "ui.tooltips.delay")
eq(fixture.calls[#fixture.calls][3], 2.0, "the last snapped value reaches settings.set")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    let from = point(&rig, "settings_slider_knob_show delay");
    let middle = point(&rig, "settings_slider_mid_show delay");
    let right = point(&rig, "settings_slider_right_show delay");
    rig.feed(&[PointerEvent::Down(points(from.0, from.1))]);
    frame(&mut rig);
    rig.opened();
    rig.feed(&[PointerEvent::Move(points(middle.0, middle.1))]);
    frame(&mut rig);
    rig.opened();
    rig.feed(&[PointerEvent::Move(points(right.0, right.1))]);
    frame(&mut rig);
    rig.opened();
    rig.feed(&[PointerEvent::Up(points(right.0, right.1))]);
    frame(&mut rig);
    rig.opened();
}

#[test]
fn settings_map_slider_stays_live_during_a_drag_across_frame_updates() {
    let mut rig = settings_rig(&[
        r#"expect(not menu_button("settings").inactive)"#,
        r"mark_settings()",
        r#"
mark_settings()
dragged_control = require("lib.settings_window").current().controls["pan speed"]
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.controls["pan speed"] == dragged_control, "the slider remains registered after the press frame")
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.controls["pan speed"] == dragged_control, "the slider remains registered after the middle move")
expect(s.controls["pan speed"].value > 4 and s.controls["pan speed"].value < 32)
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.controls["pan speed"] == dragged_control, "the slider remains registered after the final move")
eq(s.controls["pan speed"].value, 32)
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.controls["pan speed"] == dragged_control, "the slider remains registered through release")
eq(s.controls["pan speed"].value, 32)
eq(line_text(s.controls["pan speed"].value_label.line), "32", "the live value is shown")
eq(fixture.calls[#fixture.calls][1], "set")
eq(fixture.calls[#fixture.calls][2], "map.pan_pixels_per_frame")
eq(fixture.calls[#fixture.calls][3], 32, "the last snapped value reaches settings.set")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_map");
    rig.opened();
    let from = point(&rig, "settings_slider_knob_pan speed");
    let middle = point(&rig, "settings_slider_mid_pan speed");
    let right = point(&rig, "settings_slider_right_pan speed");
    rig.feed(&[PointerEvent::Down(points(from.0, from.1))]);
    frame(&mut rig);
    rig.opened();
    rig.feed(&[PointerEvent::Move(points(middle.0, middle.1))]);
    frame(&mut rig);
    rig.opened();
    rig.feed(&[PointerEvent::Move(points(right.0, right.1))]);
    frame(&mut rig);
    rig.opened();
    rig.feed(&[PointerEvent::Up(points(right.0, right.1))]);
    frame(&mut rig);
    rig.opened();
}

#[test]
fn shared_button_flow_keeps_fitting_rows_on_one_line_and_wraps_with_exact_gaps() {
    let mut rig = settings_rig(&[r#"
local button = require("lib.button")
local group = render.create_group()
local width = button.measure("same")
local fitted, fitted_height = button.flow{
  x = 20 * P, y = 10 * P, room = 3 * width + 2 * 3 * P,
  items = {"same", "same", "same"}, group = group,
}
eq(#fitted, 3)
eq(fitted_height, 15 * P, "one line has the measured button height")
for index = 2, #fitted do
  eq(fitted[index].y, fitted[1].y, "a row that fits stays on one line")
  eq(fitted[index].x - fitted[index - 1].x - fitted[index - 1].width, 3 * P, "buttons have a three pixel gap")
end
local wrapped, wrapped_height = button.flow{
  x = 20 * P, y = 80 * P, room = 2 * width + 3 * P,
  items = {"same", "same", "same", "same", "same"}, group = group,
}
eq(#wrapped, 5)
eq(wrapped_height, 51 * P, "three lines report their full height")
for index = 2, #wrapped do
  if index == 3 or index == 5 then
    eq(wrapped[index].x, wrapped[1].x, "every wrapped line begins at the same left edge")
    eq(wrapped[index].y - wrapped[index - 1].y, 18 * P, "wrapped lines are eighteen pixels apart")
  else
    eq(wrapped[index].y, wrapped[index - 1].y)
    eq(wrapped[index].x - wrapped[index - 1].x - wrapped[index - 1].width, 3 * P, "wrapped buttons retain the three pixel gap")
  end
end
"#]);
    rig.opened();
}

#[test]
fn settings_map_sliders_show_effective_values_and_reset_only_map() {
    let mut rig = settings_rig(&[
        r#"expect(not menu_button("settings").inactive)"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "map")
eq(s.controls["pan speed"].minimum, 1) eq(s.controls["pan speed"].maximum, 32)
eq(s.controls["zoom speed"].minimum, 1) eq(s.controls["zoom speed"].maximum, 60)
eq(s.controls["scroll step"].minimum, 1) eq(s.controls["scroll step"].maximum, 256)
eq(s.controls["pan speed"].step, 1) eq(s.controls["zoom speed"].step, 1) eq(s.controls["scroll step"].step, 1)
eq(line_text(s.controls["pan speed"].value_label.line), "4")
eq(line_text(s.controls["zoom speed"].value_label.line), "20")
eq(line_text(s.controls["scroll step"].value_label.line), "24 points")
for _, line in ipairs(lines_in(s.page.group)) do
  expect(line.x + line.width * P <= s.page.room + P, "map row stays within the content right edge")
end
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "map")
local value = s.controls["pan speed"].value
expect(value >= 1 and value <= 32 and value == math.floor(value), "pan speed snaps to an integer")
eq(fixture.calls[#fixture.calls][1], "set")
eq(fixture.calls[#fixture.calls][2], "map.pan_pixels_per_frame")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
eq(s.controls["zoom speed"].value, 60, "dragging the knob reaches the zoom upper bound")
eq(fixture.calls[#fixture.calls][2], "map.zoom_steps_per_second")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
eq(s.controls["scroll step"].value, 256, "dragging the knob reaches the scroll upper bound")
eq(fixture.calls[#fixture.calls][2], "map.scroll_points_per_step")
mark_settings()
"#,
        r#"
eq(fixture.calls[#fixture.calls][1], "reset")
eq(fixture.calls[#fixture.calls][2], "map")
local s = require("lib.settings_window").current()
eq(s.controls["pan speed"].value, 4)
eq(s.controls["zoom speed"].value, 20)
eq(s.controls["scroll step"].value, 24)
eq(fixture.tooltips.delay, 0.3, "map reset leaves general values alone")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_map");
    rig.opened();
    click_marked(&mut rig, "settings_control_pan speed");
    rig.opened();
    drag_marked(
        &mut rig,
        "settings_slider_knob_zoom speed",
        "settings_slider_right_zoom speed",
    );
    rig.opened();
    drag_marked(
        &mut rig,
        "settings_slider_knob_scroll step",
        "settings_slider_right_scroll step",
    );
    rig.opened();
    click_marked(&mut rig, "settings_control_defaults");
    rig.opened();
}
