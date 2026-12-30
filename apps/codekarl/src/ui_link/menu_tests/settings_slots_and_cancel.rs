//! Settings input empty-slot handling, backspace/right-click clearing, and capture cancellation tests.

use super::*;

#[test]
fn settings_input_backspace_right_click_and_lifecycle_cancel_only_change_the_target_slot() {
    let mut rig = settings_rig(&[
        r#"
fixture_action("time_pause").bindings = {"Space", "F5"}
"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "input")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
finish_capture("Backspace")
eq(#fixture_action("time_pause").bindings, 1)
eq(fixture_action("time_pause").bindings[1], "F5", "clearing the first slot compacts the second")
eq(fixture.calls[#fixture.calls][1], "set_bindings")
s.page:set_scroll(s.controls.key_slots.game_quicksave[1].y)
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
eq(#fixture_action("game_quicksave").bindings, 0, "right click clears only the clicked action")
eq(fixture_action("time_pause").bindings[1], "F5")
s.page:set_scroll(s.controls.key_slots.time_pause[2].y)
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
previous_waiting_id = s.waiting.id
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil and s.waiting.id ~= previous_waiting_id,
  "clicking elsewhere abandons the old slot and arms the clicked slot")
eq(fixture.calls[#fixture.calls - 1][1], "cancel_capture")
eq(fixture.calls[#fixture.calls][1], "capture_key")
s:show("map")
eq(fixture.capture, nil, "changing tabs abandons the pending capture")
eq(fixture.calls[#fixture.calls][1], "cancel_capture")
s:show("input")
s.page:set_scroll(s.controls.key_slots.time_pause[1].y)
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
finish_capture("Escape")
expect(s.waiting == nil and s.prompt == nil, "Escape cancels capture without changing a binding")
eq(fixture_action("time_pause").bindings[1], "F5")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
local id = s.waiting.id
require("lib.settings_window").update({capture={id=id, kind="cancelled"}})
expect(s.waiting == nil, "focus loss cancels the wait")
eq(fixture_action("time_pause").bindings[1], "F5")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
menu.close()
expect(require("lib.settings_window").current() == nil, "closing the menu closes settings")
eq(fixture.capture, nil, "closing the menu cancels capture")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_1");
    rig.opened();
    let quicksave = point(&rig, "settings_slot_game_quicksave_1");
    rig.feed(&[
        PointerEvent::ButtonDown {
            position: points(quicksave.0, quicksave.1),
            button: ck_window::PointerButton::Right,
        },
        PointerEvent::ButtonUp {
            position: points(quicksave.0, quicksave.1),
            button: ck_window::PointerButton::Right,
        },
    ]);
    frame(&mut rig);
    click_marked(&mut rig, "settings_slot_time_pause_2");
    rig.opened();
    click_marked(&mut rig, "settings_slot_game_quicksave_1");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_1");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_1");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_1");
    rig.opened();
}

#[test]
fn settings_input_right_click_on_an_empty_second_slot_is_a_noop() {
    let mut rig = settings_rig(&[
        r#"fixture_action("time_pause").bindings = {}"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "input")
eq(line_text(s.controls.key_slots.time_pause[2].line), "-")
mark_settings()
"#,
        r#"
eq(fixture_binding_writes(), 0, "the empty slot causes no binding write")
eq(#fixture_action("time_pause").bindings, 0)
mark_settings()
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    let slot = point(&rig, "settings_slot_time_pause_2");
    rig.feed(&[
        PointerEvent::ButtonDown {
            position: points(slot.0, slot.1),
            button: ck_window::PointerButton::Right,
        },
        PointerEvent::ButtonUp {
            position: points(slot.0, slot.1),
            button: ck_window::PointerButton::Right,
        },
    ]);
    frame(&mut rig);
    rig.opened();
}

#[test]
fn settings_input_backspace_on_an_empty_second_slot_is_a_noop() {
    let mut rig = settings_rig(&[
        r#"fixture_action("time_pause").bindings = {}"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "input")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
finish_capture("Backspace")
eq(#fixture_action("time_pause").bindings, 0)
eq(fixture_binding_writes(), 0, "Backspace on an empty slot causes no binding write")
mark_settings()
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_2");
    rig.opened();
}

#[test]
fn settings_input_clear_on_an_empty_second_slot_closes_the_prompt_without_a_write() {
    let mut rig = settings_rig(&[
        r#"fixture_action("time_pause").bindings = {}"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "input")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
finish_capture("F5")
expect(s.prompt ~= nil and s.prompt.window.title == "Key in use")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.prompt == nil, "clear closes the prompt")
eq(#fixture_action("time_pause").bindings, 0)
eq(fixture_action("game_quicksave").bindings[1], "F5", "clear leaves its owner alone")
eq(fixture_binding_writes(), 0, "clearing an empty slot causes no binding write")
mark_settings()
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_2");
    rig.opened();
    click_marked(&mut rig, "settings_prompt_clear");
    rig.opened();
}

#[test]
fn settings_input_free_key_in_an_empty_second_slot_becomes_the_actions_first_key() {
    let mut rig = settings_rig(&[
        r#"fixture_action("time_pause").bindings = {}"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "input")
mark_settings()
"#,
        r#"
expect(require("lib.settings_window").current().waiting ~= nil)
finish_capture("Control+KeyP")
local bindings = fixture_action("time_pause").bindings
eq(bindings[1], "Control+KeyP", "the key is kept as the first list entry")
eq(bindings[2], nil)
local s = require("lib.settings_window").current()
eq(line_text(s.controls.key_slots.time_pause[1].line), "Ctrl+P", "redraw shows the canonical first slot")
eq(line_text(s.controls.key_slots.time_pause[2].line), "-")
eq(fixture.calls[#fixture.calls][1], "set_bindings")
eq(fixture.calls[#fixture.calls][2].time_pause[1], "Control+KeyP")
mark_settings()
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_2");
    rig.opened();
}

#[test]
fn settings_input_replace_from_an_empty_second_slot_keeps_the_key_with_the_target() {
    let mut rig = settings_rig(&[
        r#"fixture_action("time_pause").bindings = {}"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "input")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
finish_capture("F5")
expect(s.prompt ~= nil and s.prompt.window.title == "Key in use")
eq(#s.prompt.buttons, 3, "an empty target has no old key to swap")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.prompt == nil)
eq(fixture_action("time_pause").bindings[1], "F5", "replace assigns the key to the target")
eq(fixture_action("time_pause").bindings[2], nil)
eq(#fixture_action("game_quicksave").bindings, 0, "replace clears the former owner")
eq(fixture.calls[#fixture.calls][1], "set_bindings")
local changes = fixture.calls[#fixture.calls][2]
eq(changes.time_pause[1], "F5")
eq(#changes.game_quicksave, 0)
mark_settings()
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_2");
    rig.opened();
    click_marked(&mut rig, "settings_prompt_replace");
    rig.opened();
}

#[test]
fn settings_input_swap_keeps_the_filled_first_slot_and_moves_the_second_slot_key() {
    let mut rig = settings_rig(&[
        r#"
fixture_action("time_pause").bindings = {"Space", "F9"}
fixture_action("game_quicksave").bindings = {"F5"}
"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "input")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
finish_capture("F5")
expect(s.prompt ~= nil)
eq(#s.prompt.buttons, 4, "swap remains available for the existing second key")
local choices = {}
for _, item in ipairs(s.prompt.buttons) do choices[line_text(item.line)] = true end
expect(choices.replace and choices.swap and choices.clear and choices.cancel, "the existing prompt choices remain")
mark_settings()
"#,
        r#"
expect(require("lib.settings_window").current().prompt == nil)
local target = fixture_action("time_pause").bindings
eq(target[1], "Space", "swap leaves the filled first slot unchanged")
eq(target[2], "F5")
local owner = fixture_action("game_quicksave").bindings
eq(owner[1], "F9", "swap moves the replaced second-slot key to its owner")
eq(owner[2], nil)
mark_settings()
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_2");
    rig.opened();
    click_marked(&mut rig, "settings_prompt_swap");
    rig.opened();
}

#[test]
fn settings_input_clear_and_escape_close_only_the_top_prompt_first() {
    let mut rig = settings_rig(&[
        r#"
fixture_action("time_pause").bindings = {"Space", "Tab"}
"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "input")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
finish_capture("F5")
expect(s.prompt ~= nil)
eq(#s.prompt.buttons, 4)
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.prompt == nil)
eq(fixture.calls[#fixture.calls][1], "set_bindings")
eq(fixture.calls[#fixture.calls][2].time_pause[1], "Space")
eq(#fixture.calls[#fixture.calls][2].time_pause, 1, "clear drops the target's old key")
eq(fixture_action("game_quicksave").bindings[1], "F5", "clear leaves the owner alone")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
finish_capture("F5")
expect(s.prompt ~= nil)
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.prompt == nil and s.window.closed == false, "first Escape cancels only the prompt")
expect(require("lib.settings_window").current() == s, "Settings remains open")
eq(fixture_action("time_pause").bindings[1], "Space")
mark_settings()
"#,
        r#"
expect(require("lib.settings_window").current() == nil, "the next Escape closes Settings")
expect(menu.is_open(), "the pause menu remains open")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_2");
    rig.opened();
    click_marked(&mut rig, "settings_prompt_clear");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_2");
    rig.opened();
    assert!(rig.escape(), "Escape closes the prompt first");
    rig.opened();
    assert!(rig.escape(), "the next Escape closes Settings");
    rig.opened();
}

#[test]
fn closing_the_settings_window_cancels_a_waiting_capture() {
    let mut rig = settings_rig(&[
        r"mark_settings()",
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
expect(s.selected == "input" and s.waiting == nil)
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
local id = s.waiting.id
expect(fixture.capture == id)
mark_settings()
"#,
        r#"
expect(require("lib.settings_window").current() == nil)
eq(fixture.capture, nil, "the X cancels the mapper capture")
eq(fixture.calls[#fixture.calls][1], "cancel_capture")
local typing = require("lib.typing")
eq(typing.start({on_typed=function() end}), true, "closing settings releases the typing guard")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_2");
    rig.opened();
    click_marked(&mut rig, "settings_close");
    rig.opened();
}

#[test]
fn changing_tabs_cancels_the_typing_capture_guard() {
    let mut rig = settings_rig(&[
        r"mark_settings()",
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
local typing = require("lib.typing")
local slot = s.controls.key_slots.time_pause[1]
slot:on_event({kind="up", inside=true}, true)
expect(s.waiting ~= nil)
local widget = {on_typed=function() end}
eq(typing.start(widget), false, "an armed capture holds the typing guard")
s:show("map")
expect(s.waiting == nil)
eq(fixture.capture, nil, "tab change cancels the host capture")
eq(typing.start(widget), true, "cancelling the capture releases the typing guard")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
}

#[test]
fn closing_the_menu_discards_an_open_key_prompt_and_its_capture_result() {
    let mut rig = settings_rig(&[
        r"mark_settings()",
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
expect(s.selected == "input")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
finish_capture("F5")
expect(s.prompt ~= nil)
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.prompt ~= nil)
menu.close()
expect(require("lib.settings_window").current() == nil)
expect(not menu.is_open())
eq(fixture_action("time_pause").bindings[1], "Space", "closing the parent discards the prompt result")
eq(fixture_action("game_quicksave").bindings[1], "F5")
for _, call in ipairs(fixture.calls) do expect(call[1] ~= "set_bindings") end
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_2");
    rig.opened();
    rig.opened();
}
