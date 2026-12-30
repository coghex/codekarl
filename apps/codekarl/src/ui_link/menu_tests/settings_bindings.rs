//! Settings input tab slots, capture swapping, replacing, and read-only owner tests.

use super::*;

#[test]
fn settings_input_slots_format_names_and_keep_the_fixed_menu_row_inert() {
    let mut rig = settings_rig(&[
        r#"
for _, action in ipairs(fixture.bindings) do
  if action.name == "game_quicksave" then action.bindings = {"Control+VeryLongPhysicalKeyName"} end
  if action.name == "game_quickload" then action.bindings = {} end
end
"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "input")
expect(s.controls.defaults ~= nil, "input has a defaults button")
local all = {}
for _, line in ipairs(lines_in(s.page.rows_group)) do
  local shown = line_text(line)
  all[#all + 1] = shown
end
expect(table.concat(all, " "):find("time", 1, true) < table.concat(all, " "):find("game", 1, true), "time group comes before game")
expect(table.concat(all, " "):find("game", 1, true) < table.concat(all, " "):find("map", 1, true), "game group comes before map")
expect(line_text(s.controls.key_slots.game_quicksave[1].line):find("Ctrl+", 1, true) == 1,
  "long physical names retain their modifier before clipping")
eq(line_text(s.controls.key_slots.game_quicksave[2].line), "-")
eq(line_text(s.controls.key_slots.game_quickload[1].line), "-")
eq(line_text(s.controls.key_slots.map_pan_left[1].line), "Left")
eq(line_text(s.controls.key_slots.map_zoom_in[1].line), "=")
eq(line_text(s.controls.key_slots.map_zoom_in[2].line), "Shift+=")
eq(line_text(s.controls.key_slots.close[1].line), "Escape")
expect(s.controls.key_slots.game_quickload[1].y < s.controls.key_slots.close[1].y,
  "the fixed menu row follows quickload in the game group")
expect(s.controls.key_slots.close[1].y < s.controls.key_slots.map_pan_left[1].y,
  "the fixed menu row appears before the map group")
eq(s.controls.key_slots.game_quicksave[2].line.colour, theme_lib.colour("dim"), "an empty slot is dim")
expect(line_text(s.controls.key_slots.game_quicksave[1].line):find("..", 1, true) ~= nil,
  "a physical key name that does not fit ends in two dots")
expect(s.controls.rows.close.read_only and s.controls.rows.close.slots[1].frame.line == theme_lib.colour("track"),
  "the fixed menu slot is dimmed and read-only")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
}

#[test]
fn settings_input_lists_fullscreen_in_the_game_group_after_quickload_with_its_default() {
    let mut rig = settings_rig(&[
        r#"
for index, action in ipairs(fixture.bindings) do
  if action.name == "game_quickload" then
    table.insert(fixture.bindings, index + 1, {name = "window_fullscreen", bindings = {"F11"}})
    break
  end
end
fixture.base_bindings.window_fullscreen = {"F11"}
"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
local rows = s.controls.key_slots
expect(rows.window_fullscreen ~= nil, "the input tab has a row for the fullscreen action")
eq(line_text(rows.window_fullscreen[1].line), "F11")
local all = {}
local fullscreen_y, game_y, map_y
for _, line in ipairs(lines_in(s.page.rows_group)) do
  local shown = line_text(line)
  all[#all + 1] = shown
  if shown == "fullscreen" then fullscreen_y = line.y end
  if shown == "game" then game_y = line.y end
  if shown == "map" then map_y = line.y end
end
expect(fullscreen_y ~= nil, "the row is labelled fullscreen: " .. table.concat(all, " "))
expect(game_y < rows.game_quickload[1].y and rows.game_quickload[1].y < rows.window_fullscreen[1].y,
  "fullscreen follows quickload in the game group")
expect(rows.window_fullscreen[1].y < rows.close[1].y and rows.window_fullscreen[1].y < map_y,
  "fullscreen comes before the fixed menu row and the map group")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
}

#[test]
fn settings_input_keeps_the_menu_under_game_when_no_game_actions_are_available() {
    let mut rig = settings_rig(&[
        r#"
for index = #fixture.bindings, 1, -1 do
  local name = fixture.bindings[index].name
  if name == "game_quicksave" or name == "game_quickload" then table.remove(fixture.bindings, index) end
end
"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
local lines = lines_in(s.page.rows_group)
local game_y, menu_y, map_y
for _, line in ipairs(lines) do
  local shown = line_text(line)
  if shown == "game" then game_y = line.y end
  if shown == "menu" then menu_y = line.y end
  if shown == "map" then map_y = line.y end
end
expect(game_y ~= nil and menu_y ~= nil and map_y ~= nil, "the menu keeps an otherwise empty game group visible")
expect(game_y < menu_y and menu_y < map_y, "the game group contains only menu before map")
expect(s.controls.rows.game_quicksave == nil and s.controls.rows.game_quickload == nil)
expect(s.controls.rows.close.read_only, "the menu remains fixed")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
}

#[test]
fn settings_input_tab_has_two_real_rebinding_slots_per_player_action() {
    let mut rig = settings_rig(&[
        r#"
expect(not menu_button("settings").inactive)
"#,
        r#"
expect(require("lib.settings_window").current() ~= nil)
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.selected == "input")
expect(s.controls.defaults ~= nil, "input restores the binding defaults")
local slots = s.controls.key_slots
expect(slots ~= nil, "input exposes interactive key slots")
eq(#slots.time_pause, 2)
eq(line_text(slots.time_pause[1].line), "Space")
eq(line_text(slots.time_pause[2].line), "-")
eq(line_text(slots.game_quicksave[1].line), "F5")
eq(line_text(slots.map_zoom_in[2].line), "Shift+=")
expect(slots.close[1].read_only and slots.close[2].read_only, "the menu row stays fixed")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
}

#[test]
fn settings_input_capture_swaps_exact_bindings_and_the_modal_prompt_blocks_settings() {
    let mut rig = settings_rig(&[
        r#"expect(not menu_button("settings").inactive)"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "input")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil and fixture.capture == s.waiting.id,
  "the slot arms capture through the settings call: waiting=" .. tostring(s.waiting) .. " capture=" .. tostring(fixture.capture))
expect(not require("lib.typing").start({on_typed = function() end}), "key capture keeps typing disabled")
eq(line_text(s.controls.key_slots.time_pause[2].line), "press a key")
expect(s.controls.escape_cancel ~= nil and line_text(s.controls.escape_cancel.line) == "Escape cancels")
local id = s.waiting.id
require("lib.settings_window").update({capture={id=id, kind="binding", value="Control+KeyP"}})
expect(s.waiting == nil and s.prompt == nil, "an unused key binds immediately")
eq(fixture.calls[#fixture.calls][1], "set_bindings")
eq(fixture.calls[#fixture.calls][2].time_pause[2], "Control+KeyP", "modifiers stay exact")
eq(line_text(s.controls.key_slots.time_pause[2].line), "Ctrl+P")
s.page:set_scroll(s.page.row_height)
expect(s.page.scroll > 0, "the long bindings list scrolls to its later groups")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
eq(line_text(s.controls.key_slots.time_pause[2].line), "Ctrl+P")
local id = s.waiting.id
require("lib.settings_window").update({capture={id=id, kind="binding", value="Space"}})
expect(s.prompt ~= nil and s.prompt.window.modal, "a used key opens a modal decision")
eq(s.prompt.window.title, "Key in use")
expect(windows.top() == s.prompt.window, "the decision is above Settings")
expect(hit_rect(s.prompt.backdrop_key) ~= nil and not require("lib.pointer").functional(s.prompt.backdrop_key),
  "the prompt's full-view backdrop is hit-tested but passive")
eq(line_text(s.controls.key_slots.map_zoom_in[2].line), "Shift+=", "opening a prompt leaves both actions untouched")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.prompt == nil, "swap applies and closes the prompt")
local bindings = {}
for _, action in ipairs(fixture.bindings) do bindings[action.name] = action.bindings end
eq(bindings.time_pause[1], "Shift+Equal")
eq(bindings.map_zoom_in[2], "Space")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    let slot = point(&rig, "settings_slot_time_pause_2");
    assert!(
        rig.key_at(slot.0, slot.1)
            .is_some_and(|key| key.starts_with("settings_key_slot_")),
        "the marked second pause slot is topmost at {slot:?}: {:?}",
        rig.key_at(slot.0, slot.1)
    );
    click_at(&mut rig, slot);
    rig.opened();
    click_marked(&mut rig, "settings_slot_map_zoom_in_2");
    rig.opened();
    click_marked(&mut rig, "settings_prompt_swap");
    rig.opened();
}

#[test]
fn settings_input_replace_names_and_clears_every_editable_owner_in_one_call() {
    let mut rig = settings_rig(&[
        r#"
fixture_action("time_pause").bindings = {"Control+KeyX"}
fixture_action("game_quicksave").bindings = {"Control+KeyX"}
fixture_action("game_quickload").bindings = {"F9"}
expect(not menu_button("settings").inactive)
"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "input")
s.page:set_scroll(s.controls.key_slots.game_quickload[1].y)
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
finish_capture("Control+KeyX")
expect(s.prompt ~= nil)
local lines = lines_in(s.prompt.window.content)
eq(line_text(lines[1]), "Ctrl+X is pause's and quicksave's key.")
eq(line_text(lines[2]), "Use it for quickload instead?")
eq(line_text(lines[3]), "Their slots will be empty.")
eq(#s.prompt.buttons, 3)
eq(line_text(s.prompt.buttons[1].line), "replace")
eq(line_text(s.prompt.buttons[2].line), "clear")
eq(line_text(s.prompt.buttons[3].line), "cancel")
expect(s.prompt.buttons[4] == nil, "several owners have no swap")
calls_before = #fixture.calls
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.prompt == nil)
eq(#fixture.calls, calls_before + 1, "one atomic setter call replaces all owners")
eq(fixture.calls[#fixture.calls][1], "set_bindings")
local changes = fixture.calls[#fixture.calls][2]
local changed = 0
for _ in pairs(changes) do changed = changed + 1 end
eq(changed, 3, "the target and every owner are in the same call")
local values = {}
for _, action in ipairs(fixture.bindings) do values[action.name] = action.bindings end
eq(values.game_quickload[1], "Control+KeyX")
eq(#values.time_pause, 0)
eq(#values.game_quicksave, 0)
fixture_action("time_pause").bindings = {"Control+KeyY"}
fixture_action("game_quicksave").bindings = {"Control+KeyY"}
fixture_action("game_quickload").bindings = {}
s:show("input")
s.page:set_scroll(s.controls.key_slots.game_quickload[1].y)
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
calls_before = #fixture.calls
finish_capture("Control+KeyY")
expect(s.prompt ~= nil)
local lines = lines_in(s.prompt.window.content)
eq(line_text(lines[1]), "Ctrl+Y is pause's and quicksave's key.")
eq(#s.prompt.buttons, 3, "several owners of an empty slot have no swap")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.prompt == nil)
eq(#fixture.calls, calls_before + 1)
local changes = fixture.calls[#fixture.calls][2]
eq(changes.game_quickload[1], "Control+KeyY")
eq(#changes.time_pause, 0)
eq(#changes.game_quicksave, 0)
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_slot_game_quickload_1");
    rig.opened();
    click_marked(&mut rig, "settings_prompt_replace");
    rig.opened();
    click_marked(&mut rig, "settings_slot_game_quickload_1");
    rig.opened();
    click_marked(&mut rig, "settings_prompt_replace");
    rig.opened();
}

#[test]
fn settings_input_does_not_offer_a_swap_when_the_owner_already_holds_the_old_key() {
    let mut rig = settings_rig(&[
        r#"
fixture_action("game_quicksave").bindings = {"F5", "F9"}
fixture_action("game_quickload").bindings = {"F9"}
expect(not menu_button("settings").inactive)
"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "input")
s.page:set_scroll(s.controls.key_slots.game_quickload[1].y)
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
finish_capture("F5")
expect(s.prompt ~= nil)
eq(#s.prompt.buttons, 3, "replace, clear and cancel are offered")
eq(line_text(s.prompt.buttons[1].line), "replace")
eq(line_text(s.prompt.buttons[2].line), "clear")
eq(line_text(s.prompt.buttons[3].line), "cancel")
eq(s.prompt.buttons[4], nil, "swap would duplicate the owner's existing F9")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.prompt == nil)
local values = {}
for _, action in ipairs(fixture.bindings) do values[action.name] = action.bindings end
eq(#values.game_quicksave, 1)
eq(values.game_quicksave[1], "F9", "the old-key slot remains once after compaction")
eq(#values.game_quickload, 1)
eq(values.game_quickload[1], "F5")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_slot_game_quickload_1");
    rig.opened();
    click_marked(&mut rig, "settings_prompt_replace");
    rig.opened();
}

#[test]
fn settings_input_same_action_keys_are_noops_and_modifier_variants_are_free() {
    let mut rig = settings_rig(&[
        r#"
fixture_action("time_pause").bindings = {"F5"}
expect(not menu_button("settings").inactive)
"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "input")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil, "the clicked slot is waiting for capture")
local setters = 0
for _, call in ipairs(fixture.calls) do if call[1] == "set_bindings" then setters = setters + 1 end end
finish_capture("F5")
expect(s.waiting == nil and s.prompt == nil, "A already holds the key before other owners are considered")
eq(fixture_action("time_pause").bindings[1], "F5")
eq(#fixture_action("time_pause").bindings, 1)
local after_setters = 0
for _, call in ipairs(fixture.calls) do if call[1] == "set_bindings" then after_setters = after_setters + 1 end end
eq(after_setters, setters, "same-action capture makes no setter call")
fixture_action("time_pause").bindings = {"Space", "F5"}
s:show("input")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
finish_capture("F5")
expect(s.waiting == nil and s.prompt == nil, "A's second slot is also a no-op")
eq(#fixture_action("time_pause").bindings, 2)
eq(fixture_action("time_pause").bindings[1], "Space")
eq(fixture_action("time_pause").bindings[2], "F5")
fixture_action("time_pause").bindings = {"Space"}
s:show("input")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
finish_capture("Shift+F5")
expect(s.waiting == nil and s.prompt == nil, "Shift+F5 differs from the other action's F5")
eq(fixture_action("time_pause").bindings[2], "Shift+F5")
eq(fixture_action("game_quicksave").bindings[1], "F5", "the exact owner is unchanged")
eq(fixture.calls[#fixture.calls][1], "set_bindings")
fixture_action("time_pause").bindings = {"Space"}
fixture_action("game_quicksave").bindings = {"Shift+F5"}
s:show("input")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
finish_capture("F5")
expect(s.waiting == nil and s.prompt == nil, "F5 differs from the other action's Shift+F5")
eq(fixture_action("time_pause").bindings[2], "F5")
eq(fixture_action("game_quicksave").bindings[1], "Shift+F5")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_2");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_1");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_2");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_2");
    rig.opened();
}

#[test]
fn settings_input_read_only_owners_offer_cancel_only_and_keep_more_than_two_keys() {
    let mut rig = settings_rig(&[
        r#"
fixture_action("close").bindings = {"F6"}
fixture_action("time_faster").bindings = {"F7", "F8", "F9"}
fixture_action("game_quicksave").bindings = {"F6", "F7"}
"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "input")
s.page:set_scroll(s.controls.key_slots.game_quickload[1].y)
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
finish_capture("F6")
local lines = lines_in(s.prompt.window.content)
eq(line_text(lines[1]), "F6 is quicksave's and the menu's key.")
eq(line_text(lines[2]), "It cannot be changed here.")
eq(#s.prompt.buttons, 1)
eq(line_text(s.prompt.buttons[1].line), "cancel")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.prompt == nil)
s.page:set_scroll(s.controls.key_slots.game_quickload[1].y)
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting ~= nil)
finish_capture("F7")
local lines = lines_in(s.prompt.window.content)
eq(line_text(lines[1]), "F7 is faster's and quicksave's key.")
eq(line_text(lines[2]), "It cannot be changed here.")
eq(#s.prompt.buttons, 1, "one read-only owner makes every owner immutable")
eq(line_text(s.prompt.buttons[1].line), "cancel")
expect(s.controls.rows.time_faster.read_only)
eq(line_text(s.controls.key_slots.time_faster[1].line), "F7")
eq(line_text(s.controls.key_slots.time_faster[2].line), "F8")
local extras = lines_in(s.page.rows_group)
local disclosed = false
for _, line in ipairs(extras) do if line_text(line) == "+1" then disclosed = true end end
expect(disclosed, "the hidden third key is disclosed")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.prompt == nil)
eq(fixture_action("time_faster").bindings[3], "F9", "the hidden key is retained")
eq(fixture_action("game_quicksave").bindings[1], "F6")
local setters = 0
for _, call in ipairs(fixture.calls) do if call[1] == "set_bindings" then setters = setters + 1 end end
eq(setters, 0, "cancel never mutates any owner")
s.page:set_scroll(s.controls.key_slots.time_faster[1].y)
calls_before = #fixture.calls
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.waiting == nil, "a read-only slot does not arm capture")
eq(#fixture.calls, calls_before, "a read-only slot makes no capture request")
eq(fixture_action("time_faster").bindings[3], "F9")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_slot_game_quickload_1");
    rig.opened();
    click_marked(&mut rig, "settings_prompt_cancel");
    rig.opened();
    click_marked(&mut rig, "settings_slot_game_quickload_1");
    rig.opened();
    click_marked(&mut rig, "settings_prompt_cancel");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_faster_1");
    rig.opened();
}

#[test]
fn settings_input_replace_compacts_both_owner_slot_orders_and_swap_keeps_unrelated_keys() {
    let mut rig = settings_rig(&[
        r#"
fixture_action("time_pause").bindings = {"Space"}
fixture_action("game_quicksave").bindings = {"F5", "Space"}
"#,
        r"mark_settings()",
        r#"
local s = require("lib.settings_window").current()
eq(s.selected, "input")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
calls_before = #fixture.calls
finish_capture("F5")
expect(s.prompt ~= nil)
eq(#s.prompt.buttons, 3, "the owner already has the old key")
eq(line_text(s.prompt.buttons[1].line), "replace")
eq(line_text(s.prompt.buttons[2].line), "clear")
eq(line_text(s.prompt.buttons[3].line), "cancel")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
expect(s.prompt == nil)
eq(#fixture.calls, calls_before + 1)
eq(fixture.calls[#fixture.calls][1], "set_bindings")
eq(fixture.calls[#fixture.calls][2].time_pause[1], "F5")
eq(#fixture.calls[#fixture.calls][2].time_pause, 1)
eq(fixture.calls[#fixture.calls][2].game_quicksave[1], "Space")
eq(#fixture.calls[#fixture.calls][2].game_quicksave, 1)
eq(fixture_action("game_quicksave").bindings[1], "Space")
eq(fixture_action("game_quicksave").bindings[2], nil)
fixture_action("time_pause").bindings = {"Space"}
fixture_action("game_quicksave").bindings = {"Space", "F5"}
s:show("input")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
finish_capture("F5")
expect(s.prompt ~= nil)
eq(#s.prompt.buttons, 3, "the other slot order also suppresses swap")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
eq(fixture_action("time_pause").bindings[1], "F5")
eq(fixture_action("game_quicksave").bindings[1], "Space")
eq(fixture_action("game_quicksave").bindings[2], nil)
fixture_action("time_pause").bindings = {"Space"}
fixture_action("game_quicksave").bindings = {"F5", "Tab"}
s:show("input")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
calls_before = #fixture.calls
finish_capture("F5")
expect(s.prompt ~= nil)
eq(#s.prompt.buttons, 4, "swap remains available when it is distinct from replace")
mark_settings()
"#,
        r#"
local s = require("lib.settings_window").current()
eq(s.prompt, nil)
eq(#fixture.calls, calls_before + 1)
local changes = fixture.calls[#fixture.calls][2]
eq(changes.time_pause[1], "F5")
eq(changes.game_quicksave[1], "Space")
eq(changes.game_quicksave[2], "Tab", "swap preserves the unrelated second key")
eq(fixture_action("game_quicksave").bindings[2], "Tab")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_input");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_1");
    rig.opened();
    click_marked(&mut rig, "settings_prompt_replace");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_1");
    rig.opened();
    click_marked(&mut rig, "settings_prompt_replace");
    rig.opened();
    click_marked(&mut rig, "settings_slot_time_pause_1");
    rig.opened();
    click_marked(&mut rig, "settings_prompt_swap");
    rig.opened();
}
