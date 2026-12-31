//! The save / load screen (CK-305, `scripts/ui/lib/save_screen.lua`) in a real UI VM, in the script test rig, with no window and no GPU.
//!
//! The shipped menu, window, card stack, text field, list bar and button libraries run over the shipped font and theme, through the real
//! input path: Rust feeds pointer events and Escape, the script's frame hook dispatches them. Most tests answer the game's save calls with a
//! stand-in in Lua (`STORE`, `CALLS`, `REFUSE`) so that every entry, every time and every refusal is exact; the last tests run the real
//! simulation core over a temporary saves directory. Nothing sleeps.

use ck_window::{PointerEvent, TypedEntry};

use super::group_tests::Rig;
use super::listbar_tests::{click_at, frame, point};
use super::menu_tests::{click_marked, menu_rig};
use super::numberfield_tests::{start, update};
use super::widget_witness_tests::points;

/// What every test adds: the stand-in game calls, the screen's marks (the fixed buttons, every card, the chosen card's buttons and the open
/// question's), and readers for what the cards show.
const SAVES: &str = r#"
save_lib = require("lib.save_screen")
function now_utc(offset) return os.date("!%Y-%m-%dT%H:%M:%SZ", os.time() + offset) end
SCENARIO = "ireland_768"
STORE, CALLS, REFUSE, NEXT = {}, {}, {}, 0
-- An entry of the game's list. An extra set to `false` leaves the field out.
function entry(filename, name, extra)
  local e = {filename = filename, name = name, fit = "fits", this_build = "yes", written = now_utc(-3600), date = "3 Mar 771"}
  for key, value in pairs(extra or {}) do e[key] = value end
  for key, value in pairs(e) do if value == false then e[key] = nil end end
  return e
end
function add(...) for _, e in ipairs({...}) do STORE[#STORE + 1] = e end end
local function copy(list)
  local out = {}
  for index, e in ipairs(list) do
    out[index] = {}
    for key, value in pairs(e) do out[index][key] = value end
  end
  return out
end
local function find(filename)
  for index, e in ipairs(STORE) do if e.filename == filename then return index, e end end
end
function called(text) for _, call in ipairs(CALLS) do if call == text then return true end end return false end
function calls() return table.concat(CALLS, "|") end
game.scenario = function() return SCENARIO end
game.saves = function()
  CALLS[#CALLS + 1] = "saves"
  if REFUSE.saves then return {ok = false, reason = REFUSE.saves} end
  table.sort(STORE, function(a, b) return a.filename < b.filename end)
  return {ok = true, entries = copy(STORE)}
end
game.save = function(name)
  CALLS[#CALLS + 1] = "save " .. name
  if REFUSE.save then return {ok = false, reason = REFUSE.save} end
  NEXT = NEXT + 1
  add(entry(string.format("zz-new-%d.cksave", NEXT), name, {written = now_utc(10 * NEXT)}))
  return {ok = true}
end
game.save_over = function(filename)
  CALLS[#CALLS + 1] = "over " .. filename
  if REFUSE.over then return {ok = false, reason = REFUSE.over} end
  NEXT = NEXT + 1
  local _, e = find(filename)
  e.written = now_utc(10 * NEXT)
  return {ok = true}
end
game.delete_save = function(filename)
  CALLS[#CALLS + 1] = "delete " .. filename
  if REFUSE.delete then return {ok = false, reason = REFUSE.delete} end
  table.remove(STORE, (find(filename)))
  return {ok = true}
end
game.load_save = function(filename)
  CALLS[#CALLS + 1] = "load " .. filename
  if REFUSE.load then return {ok = false, reason = REFUSE.load} end
  return {ok = true}
end
game.load_save_guarded = function(filename) CALLS[#CALLS + 1] = "guarded " .. filename end
game.on_save_result = function(fn) RESULT_FN = fn end
-- The game's answer to a guarded load, delivered as the host delivers it.
function answer(filename, result) RESULT_FN(filename, result) end

"#;

/// The screen's marks and readers (shared by the stand-in rigs and the real-core rig).
const SCREEN_MARKS: &str = r#"
function the_screen() return save_lib.current() end
function open_screen() menu_button("save / load").on_click() end
function mark_screen()
  local s = the_screen()
  if s == nil or s.window.closed then return end
  local ox, oy = s.window:content_origin()
  local function mid(name, b)
    local w, h = b:size()
    mark(name, ox + b.x + w / 2, oy + b.y + h / 2)
  end
  mid("new_save", s.new_button)
  mid("field", s.field)
  mid("filter", s.bar.filter_button)
  mid("sort", s.bar.sort_button)
  local wx, wy = s.window:position()
  local cb = s.window.close_button
  local cw, ch = cb:size()
  mark("x", wx + cb.x + cw / 2, wy + cb.y + ch / 2)
  for key in pairs(s.cards.item_keys) do
    local index = tonumber(key:match("_(%d+)$"))
    local x, y, w = hit_rect(key)
    mark("card" .. index, x + w / 2, y + 6)
  end
  for _, view in pairs(s.cards.views) do
    for label, b in pairs(view.buttons or {}) do
      local x, y, w, h = hit_rect(b.key)
      mark("btn_" .. label, x + w / 2, y + h / 2)
    end
  end
  if s.question ~= nil then
    for label, b in pairs(s.question.buttons) do
      local x, y, w, h = hit_rect(b.key)
      mark("q_" .. label, x + w / 2, y + h / 2)
    end
  end
end
-- The file names of the cards in the stack's order.
function order()
  local out = {}
  for index, item in ipairs(the_screen().cards.items) do out[index] = item.filename end
  return table.concat(out, ",")
end
-- What card `index` shows: its name, the text at its left on the second line, the text at its right, and their colours.
function card_lines(index)
  local s = the_screen()
  local top, height = s.cards.tops[index], s.cards.items[index].height * P
  local found = {}
  for _, line in ipairs(lines_in(s.cards.group)) do
    if line.y >= top and line.y < top + height then found[#found + 1] = line end
  end
  table.sort(found, function(a, b) if a.y ~= b.y then return a.y < b.y end return a.x < b.x end)
  local out = {name = line_text(found[1]), name_colour = found[1].colour}
  for i = 2, #found do
    if found[i].x == 3 * P then
      out.left, out.left_colour = line_text(found[i]), found[i].colour
    else
      out.right = line_text(found[i])
    end
  end
  return out
end
function card_frame(index) return the_screen().cards.views[index].frame end
function field_text() return the_screen().field:get() end
function count_text() return line_text(the_screen().bar.count) end
function refusal_text() local t = line_text(the_screen().refusal_line) return t ~= "" and t or nil end
"#;

/// A rig of the menu with the stand-in game calls, then `extra`, then `steps` (one per `opened()`).
fn save_rig(extra: &str, steps: &[&str]) -> Rig {
    menu_rig(&format!("{SAVES}\n{SCREEN_MARKS}\n{extra}"), steps)
}

fn press(rig: &mut Rig, name: &str) {
    click_marked(rig, name);
}

/// The question's title and its lines in reading order, and its button labels.
const QUESTION: &str = r#"
function question_lines()
  local s = the_screen()
  local found = {}
  for _, line in ipairs(lines_in(s.question.window.content)) do
    if s.question.buttons[line_text(line)] == nil then found[#found + 1] = line end
  end
  table.sort(found, function(a, b) return a.y < b.y end)
  local out = {}
  for index, line in ipairs(found) do out[index] = line_text(line) end
  return table.concat(out, " / ")
end
function question_buttons()
  local labels = {}
  for label in pairs(the_screen().question.buttons) do labels[#labels + 1] = label end
  table.sort(labels)
  return table.concat(labels, ",")
end
function has_question() return the_screen().question ~= nil end
"#;

mod names_and_event_gates;
mod prompts_and_loads;
mod real_core_saves;
mod screen_and_cards;

use self::prompts_and_loads::LOAD_SAVES;
