//! The pause menu (CK-297): `scripts/ui/lib/menu.lua` and the button library's width and inactive state, in a real UI VM over the real
//! input path, with no window and no GPU.
//!
//! The shipped library runs over the real `render` API (a Lua shadow of the scene records quads, tints, groups and hit regions), the
//! `game` extension shares one control channel and one key block with the link, and ticks come from `ck-input`'s `Mapper`. A test
//! feeds pointer events and reads what the script drew, what the simulation was sent and what the map did. Nothing sleeps: every update
//! and every posted callback is awaited.

use ck_window::{CloseSource, PointerEvent, ScrollUnit, UiEvent};

use super::group_tests::Rig;
use super::input_tick_tests::{answer, camera_of, tick};
use super::listbar_tests::{MARKS, PRELUDE, PROBE, click, click_at, frame, hover, point, rig};
use super::widget_witness_tests::points;
use super::*;
use crate::game::controls::Control;
use crate::game::core::Message;
use crate::game::slot::PauseReason;

/// What every test adds to the shared prelude: what `main.lua` does with a close request and with a size change, the menu's marks, and a
/// stand-in for the one host call that quits (so that a click on "quit to desktop" can be counted).
pub(super) const MENU: &str = r#"
menu = require("lib.menu")
VIEW = {width = 800, height = 600}
window.on_close_request(function(source) return menu.close_request(source, VIEW) end)
function on_frame(update)
  require("lib.settings_window").update(update)
  if update.width ~= VIEW.width or update.height ~= VIEW.height then
    VIEW.width, VIEW.height = update.width, update.height
    windows.update_viewport(VIEW.width, VIEW.height)
    menu.relayout()
  end
end
quit_calls = 0
window.close = function() quit_calls = quit_calls + 1 end
shown_paused = "unknown"
game.on_time(function(time) shown_paused = time.paused end)
function menu_button(label) return menu.current().buttons[label] end
function centre_of_button(label)
  local b = menu_button(label)
  local ox, oy = menu.current().window:content_origin()
  local w, h = b:size()
  return ox + b.x + w / 2, oy + b.y + h / 2
end
function mark_buttons()
  for _, label in ipairs(menu.LABELS) do
    local x, y = centre_of_button(label)
    mark(label, x, y)
  end
end
function dim_look(b)
  return b.frame.line == theme_lib.colour("track") and b.line.test_runs[1].colour == theme_lib.colour("dim")
    and b.frame.fill == theme_lib.colour("body")
end
"#;

pub(super) fn menu_rig(body: &str, steps: &[&str]) -> Rig {
    rig(&format!("{MENU}\n{body}"), steps)
}

/// The simulation's controls the script has sent since the last call.
pub(super) fn sent(rig: &Rig) -> Vec<Control> {
    rig.control_receiver
        .try_iter()
        .map(|message| match message {
            Message::Control(control) => control,
            other => panic!("only controls are sent: {other:?}"),
        })
        .collect()
}

pub(super) fn close_request(rig: &mut Rig, source: CloseSource) -> Answer {
    rig.link
        .post(UiEvent::CloseRequested { source })
        .expect("the close request is accepted");
    answer(&mut rig.link).answer
}

pub(super) fn click_marked(rig: &mut Rig, name: &str) {
    let at = point(rig, name);
    click_at(rig, at);
}

fn drag_marked(rig: &mut Rig, start: &str, finish: &str) {
    let from = point(rig, start);
    let to = point(rig, finish);
    rig.feed(&[PointerEvent::Down(points(from.0, from.1))]);
    rig.feed(&[PointerEvent::Move(points(to.0, to.1))]);
    rig.feed(&[PointerEvent::Up(points(to.0, to.1))]);
    frame(rig);
}

fn key_at(rig: &Rig, (x, y): (f64, f64)) -> String {
    rig.key_at(x, y)
        .unwrap_or_else(|| panic!("a hit region at ({x}, {y})"))
}

pub(super) const SETTINGS_HOST: &str = r#"
local set_text_input = window.set_text_input
window.set_text_input = function(on)
  local generation = set_text_input(on)
  note("input " .. tostring(on) .. " " .. generation)
  return generation
end
fixture = {
  tooltips = {delay = 0.3, lock = "middle_mouse", lock_timer = 1.5},
  map = {pan_pixels_per_frame = 4, zoom_steps_per_second = 20, scroll_points_per_step = 24},
  graphics = {width = 1280, height = 800, list_look = "cards", scale = nil, mode = "windowed", vsync = true},
  debug = {level = 0, rate = "frames"},
  base_debug = {level = 0, rate = "frames"},
  calls = {},
  colours = {},
  bindings = {
    {name="close", bindings={"Escape"}},
    {name="time_pause", bindings={"Space"}},
    {name="time_speed_1", bindings={"Digit1"}},
    {name="time_speed_2", bindings={"Digit2"}},
    {name="time_speed_3", bindings={"Digit3"}},
    {name="time_speed_4", bindings={"Digit4"}},
    {name="time_speed_5", bindings={"Digit5"}},
    {name="time_faster", bindings={"BracketRight"}},
    {name="time_slower", bindings={"BracketLeft"}},
    {name="game_quicksave", bindings={"F5"}},
    {name="game_quickload", bindings={"F9"}},
    {name="debug_layer", bindings={"F3"}},
    {name="map_pan_left", bindings={"ArrowLeft"}},
    {name="map_pan_right", bindings={"ArrowRight"}},
    {name="map_pan_up", bindings={"ArrowUp"}},
    {name="map_pan_down", bindings={"ArrowDown"}},
    {name="map_zoom_in", bindings={"Equal", "Shift+Equal"}},
    {name="map_zoom_out", bindings={"Minus"}},
  }
}
fixture.base_bindings = {}
for _, action in ipairs(fixture.bindings) do
  fixture.base_bindings[action.name] = {}
  for index, key in ipairs(action.bindings) do fixture.base_bindings[action.name][index] = key end
end
settings = {
  colours = function() return fixture.colours end,
  tooltips = function() return fixture.tooltips end,
  map = function() return fixture.map end,
  debug = function()
    return {level = fixture.debug.level, rate = fixture.debug.rate,
      show_proposed_glossary_entries = fixture.debug.show_proposed_glossary_entries == true}
  end,
  graphics = function()
    return {width = fixture.graphics.width, height = fixture.graphics.height,
      list_look = fixture.graphics.list_look, scale = fixture.graphics.scale,
      mode = fixture.graphics.mode, fps_limit = fixture.graphics.fps_limit, vsync = fixture.graphics.vsync}
  end,
  resize = function(width, height)
    local used_width = math.min(16384, math.max(1280, width))
    local used_height = math.min(16384, math.max(800, height))
    fixture.calls[#fixture.calls + 1] = {"resize", width, height}
    fixture.graphics.width, fixture.graphics.height = used_width, used_height
    return used_width, used_height
  end,
  bindings = function() return fixture.bindings end,
  set_bindings = function(changes)
    fixture.calls[#fixture.calls + 1] = {"set_bindings", changes}
    for name, keys in pairs(changes) do
      for _, action in ipairs(fixture.bindings) do
        if action.name == name then
          action.bindings = {}
          for index, key in ipairs(keys) do action.bindings[index] = key end
        end
      end
    end
  end,
  capture_key = function(id)
    fixture.calls[#fixture.calls + 1] = {"capture_key", id}
    fixture.capture = id
  end,
  cancel_capture = function()
    fixture.calls[#fixture.calls + 1] = {"cancel_capture"}
    fixture.capture = nil
  end,
  set = function(name, value)
    fixture.calls[#fixture.calls + 1] = {"set", name, value}
    if name:match("^ui%.colours%.") then fixture.colours[name:sub(12)] = value
    elseif name == "ui.tooltips.delay" then fixture.tooltips.delay = value
    elseif name == "ui.tooltips.lock" then fixture.tooltips.lock = value
    elseif name == "ui.tooltips.lock_timer" then fixture.tooltips.lock_timer = value
    elseif name == "map.pan_pixels_per_frame" then fixture.map.pan_pixels_per_frame = value
    elseif name == "map.zoom_steps_per_second" then fixture.map.zoom_steps_per_second = value
    elseif name == "map.scroll_points_per_step" then fixture.map.scroll_points_per_step = value
    elseif name == "ui.scale" then fixture.graphics.scale = value
    elseif name == "ui.list_look" then fixture.graphics.list_look = value
    elseif name == "window.mode" then fixture.graphics.mode = value
    elseif name == "frame.fps_limit" then fixture.graphics.fps_limit = value ~= "none" and value or nil
    elseif name == "frame.vsync" then fixture.graphics.vsync = value
    elseif name == "debug.level" then
      -- The host takes the integer 0 or 1 and nothing else (`settings.rs`, "debug.level").
      if math.type(value) ~= "integer" or (value ~= 0 and value ~= 1) then
        error("settings.set: `debug.level` must be integer 0 or 1")
      end
      fixture.debug.level = value
    elseif name == "debug.rate" then
      -- The host takes the strings "frames" and "updates" and nothing else.
      if value ~= "frames" and value ~= "updates" then
        error("settings.set: `debug.rate` must be `frames` or `updates`")
      end
      fixture.debug.rate = value
    elseif name == "debug.show_proposed_glossary_entries" then
      if type(value) ~= "boolean" then error("settings.set: expected a boolean") end
      fixture.debug.show_proposed_glossary_entries = value
    end
  end,
  reset = function(tab)
    fixture.calls[#fixture.calls + 1] = {"reset", tab}
    if tab == "colours" then fixture.colours = {}
    elseif tab == "tooltips" then fixture.tooltips = {delay=0.3, lock="middle_mouse", lock_timer=1.5}
    elseif tab == "graphics" then
      fixture.graphics = {width=1280, height=800, list_look="cards", scale=nil, mode="windowed", vsync=true}
      fixture.calls[#fixture.calls + 1] = {"resize", 1280, 800}
    elseif tab == "map" then fixture.map = {pan_pixels_per_frame=4, zoom_steps_per_second=20, scroll_points_per_step=24}
    elseif tab == "debug" then
      fixture.debug = {level = fixture.base_debug.level, rate = fixture.base_debug.rate,
        show_proposed_glossary_entries = fixture.base_debug.show_proposed_glossary_entries}
    else
      for _, action in ipairs(fixture.bindings) do
        action.bindings = {}
        for index, key in ipairs(fixture.base_bindings[action.name] or {}) do action.bindings[index] = key end
      end
    end
  end,
}
function fixture_action(name)
  for _, action in ipairs(fixture.bindings) do if action.name == name then return action end end
  error("missing fixture binding " .. name)
end
function fixture_binding_writes()
  local count = 0
  for _, call in ipairs(fixture.calls) do if call[1] == "set_bindings" then count = count + 1 end end
  return count
end
function finish_capture(value)
  local state = require("lib.settings_window").current()
  if state == nil or state.waiting == nil then error("no waiting settings slot") end
  require("lib.settings_window").update({capture={id=state.waiting.id, kind="binding", value=value}})
end
"#;

pub(super) const SETTINGS_MARKS: &str = r#"
function mark_settings()
  local s = require("lib.settings_window").current()
  if s == nil then return end
  local ox, oy = s.window:content_origin()
  for name, b in pairs(s.tabs) do
    local x, y, w, h = hit_rect(b.key)
    mark("settings_tab_" .. name, x + w / 2, y + h / 2)
  end
  for name, control in pairs(s.controls) do
    if control.key ~= nil then
      local x, y, w, h = hit_rect(control.key)
      mark("settings_control_" .. name, x + w / 2, y + h / 2)
      if control.knob ~= nil and control.track ~= nil then
        local kx, ky, kw, kh = quad_at(scene.quads[control.knob])
        local tx, ty, tw, th = quad_at(scene.quads[control.track])
        mark("settings_slider_knob_" .. name, kx + kw / 2, ky + kh / 2)
        mark("settings_slider_mid_" .. name, tx + tw / 2, ty + th / 2)
        mark("settings_slider_right_" .. name, tx + tw - 1, ty + th / 2)
      end
    elseif type(control) == "table" then
      for index, item in ipairs(control) do
        local x, y, w, h = hit_rect(item.key)
        mark("settings_control_" .. name .. "_" .. index, x + w / 2, y + h / 2)
      end
    end
  end
  for action, slots in pairs(s.controls.key_slots or {}) do
    for index, slot in ipairs(slots) do
      local x, y, w, h = hit_rect(slot.key)
      mark("settings_slot_" .. action .. "_" .. index, x + w / 2, y + h / 2)
    end
  end
  if s.prompt ~= nil then
    for _, b in ipairs(s.prompt.buttons or {}) do
      local x, y, w, h = hit_rect(b.key)
      mark("settings_prompt_" .. line_text(b.line), x + w / 2, y + h / 2)
    end
    local x, y, w, h = hit_rect(s.prompt.backdrop_key)
    mark("settings_prompt_backdrop", x + w / 2, y + h / 2)
  end
  if s.window.close_button ~= nil then
    local b = s.window.close_button
    local _, y = s.window:position()
    local x, h
    x = select(1, s.window:position())
    local w
    w, h = b:size()
    mark("settings_close", x + b.x + w / 2, y + b.y + h / 2)
  end
  mark("settings_content_origin", ox, oy)
end
"#;

pub(super) fn settings_rig(steps: &[&str]) -> Rig {
    menu_rig(
        &format!("{SETTINGS_HOST}\n{SETTINGS_MARKS}\nmenu.open(VIEW) mark_buttons()"),
        steps,
    )
}

/// The resolution field tests need the real typing dispatcher that the small settings fixture omits.
pub(super) fn settings_graphics_rig(steps: &[&str]) -> Rig {
    menu_rig(
        &format!(
            "{SETTINGS_HOST}\n{SETTINGS_MARKS}\nmenu.open(VIEW) mark_buttons()\nfunction on_frame(update) require('lib.typing').dispatch(update); require('lib.settings_window').update(update) end"
        ),
        steps,
    )
}

pub(super) fn press_mapper_key(rig: &mut Rig, key: ck_input::Key) -> ck_input::InputSnapshot {
    rig.mapper.key(key, true, false);
    let snapshot = rig.mapper.snapshot();
    let sequence = snapshot.sequence;
    rig.link
        .input(&tick(snapshot.clone()))
        .expect("input tick is consumed");
    rig.mapper.acknowledge(sequence);
    rig.deliver_fixture_frame();
    snapshot
}

pub(super) fn release_mapper_key(rig: &mut Rig, key: ck_input::Key) {
    rig.mapper.key(key, false, false);
    let snapshot = rig.mapper.snapshot();
    let sequence = snapshot.sequence;
    rig.link
        .input(&tick(snapshot))
        .expect("release tick is consumed");
    rig.mapper.acknowledge(sequence);
    rig.deliver_fixture_frame();
}

mod menu_window;
mod settings_bindings;
mod settings_mapper_and_geometry;
mod settings_scroll_and_tabs;
mod settings_slots_and_cancel;
