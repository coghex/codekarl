//! The location panel (milestone 9, slice 3) in a real UI VM: the shipped `scripts/ui/main.lua` run over a stub `game` whose
//! `game.place` serves fixture views, with the panel's list rows recorded as the lists are created and updated.
//!
//! A script step runs in the VM when the test posts `Opened`; the tests read what the steps `note`d. Nothing sleeps.

use ck_lua::ConfigValue;
use ck_window::PointerEvent;
use std::fmt::Write;

use super::group_tests::Rig;
use super::widget_witness_tests::points;

/// The Lua before `main.lua`: the stub `game`, the fixture views (revision 1 and 2 of the place `rowan`, and an empty place) and
/// observers of the panel's lists, tabs and window.
const PREFIX: &str = r#"
callbacks = {}
place_calls = {}
local function price(good, milli, base, bought, offered)
  return {good = good, price_milli = milli, base = base, bought = bought, offered = offered}
end
local function rowan(workers, births)
  return {
    id = "rowan", workers = workers, dependents = 40, food_days = 215,
    footprint_m2 = 4200, prepared_m2 = 24200, max_buildable_m2 = 25000,
    storage_used_l = 5400, storage_capacity_l = 86400, pop_storage_used_l = 5399, pop_storage_capacity_l = 46900, overflow_lost = 0,
    land = {usable = {pasture = 8}, land = {pasture = 8, bog = 4}, sea = 2},
    last_month = {closed = false, produced = {}, used_by_pops = {}, lost = {}},
    basic_housing_capacity = 100, basic_housing_occupants = 80,
    makeshift_housing_capacity = 20, makeshift_housing_occupants = 10, crowding_pm = 500,
    prices = {price("oats", 100000, 100), price("ale", 2500, 2)},
    pops = {{kind = "peasant", culture = "ulaid", religion = "christianity", workers = workers, dependents = 40, employed = 70,
      unemployed = workers - 70, food_days = 215, necessities = 0, niceties = 0, luxuries = 0, satisfaction = 0,
      births = births, deaths = 1, basic_housing = 80, makeshift_housing = 10, crowding_pm = 500}},
    buildings = {
      {kind = "farm", levels = 3, methods = {{id = "mixed_farming", levels = 3}}, filled = 25, open = 5,
        herds = {{species = "cattle", head = 27, maximum = 36}}, store_used_l = 1, store_capacity_l = 3500, wage = 0},
      {kind = "storehouse", levels = 1, methods = {}, filled = 0, open = 2, herds = {}, store_used_l = 0,
        store_capacity_l = 36000, wage = 0},
    },
  }
end
local nobody = {
  id = "nobody", workers = 0, dependents = 0, food_days = 0, footprint_m2 = 0, prepared_m2 = 0, max_buildable_m2 = 0, storage_used_l = 0, storage_capacity_l = 0, overflow_lost = 0,
  land = {usable = {}, land = {}, sea = 0}, last_month = {closed = false, produced = {}, used_by_pops = {}, lost = {}},
  basic_housing_capacity = 0, basic_housing_occupants = 0, makeshift_housing_capacity = 0, makeshift_housing_occupants = 0, crowding_pm = 0,
  prices = {}, pops = {}, buildings = {},
}
-- A place whose pop's culture is a long word of fada-bearing letters, which wrapping must cut between characters.
local fada = rowan(80, 2)
fada.id = "fada"
fada.pops[1].culture = string.rep("\u{D3}", 40)
fada.pops[1].kind = "mystery"
fada.pops[2] = {kind = "clergy", culture = "mide", religion = "christianity", workers = 2, dependents = 3, employed = 2, unemployed = 0,
  food_days = 40, necessities = 0, niceties = 0, luxuries = 0, satisfaction = 0, births = 0, deaths = 0}
local long_place = rowan(0, 0)
long_place.id = "long"
local cards_place = rowan(108, 2)
cards_place.id = "cards"
cards_place.dependents = 72
cards_place.pops = {
  {kind = "peasant", culture = "ulaid", religion = "christianity", workers = 108, dependents = 72, employed = 96, unemployed = 12,
    food_days = 74, food = {{good = "oats", units = 300, unit = "bushel", share_pm = 658},
      {good = "barley", units = 100, unit = "bushel", share_pm = 341}},
    necessities = 1000, niceties = 620, luxuries = 80, satisfaction = 12, births = 2, deaths = 1,
    basic_housing = 380, makeshift_housing = 32, crowding_pm = 950},
  {kind = "clergy", culture = "mide", religion = "christianity", workers = 0, dependents = 5, employed = 0, unemployed = 0,
    food_days = 300, necessities = 1200, niceties = 0, luxuries = 0, satisfaction = -3, births = 0, deaths = 2,
    basic_housing = 0, makeshift_housing = 0, crowding_pm = false},
}
cards_place.buildings = {
    {kind = "farm", has_methods = true, offers = {{id = "peasant_labour", offer_milli = 3200}}, levels = 8, methods = {{id = "mixed_farming", levels = 8}, {id = "coastal_subsistence", levels = 1}}, filled = 80, open = 8,
    herds = {{species = "cattle", head = 27, maximum = 36}, {species = "sheep", head = 10, maximum = 20},
      {species = "pigs", head = 64, maximum = 64}}, store_used_l = 6400, store_capacity_l = 8000, wage = 3200,
    wages = {{month = 5, year = 769, wage_milli = 3200, paid = 18}, {month = 4, wage_milli = 2900},
      {month = 3, year = 769, wage_milli = 2900, paid = 10}, {month = 2, year = 769, wage_milli = 2900, paid = 10},
      {month = 1, year = 769, wage_milli = 2900, paid = 10}, {month = 12, year = 768, wage_milli = 2900, paid = 10},
      {month = 11, year = 768, wage_milli = 2900, paid = 10}, {month = 10, year = 768, wage_milli = 2900, paid = 10},
      {month = 9, year = 768, wage_milli = 2900, paid = 10}, {month = 8, year = 768, wage_milli = 2900, paid = 10},
      {month = 7, year = 768, wage_milli = 2900, paid = 10}, {month = 6, year = 768, wage_milli = 2900, paid = 10}},
    housing_occupants = 3},
  {kind = "monastery", levels = 1, methods = {{id = "monastic_farming", levels = 1}}, filled = 0, open = 0,
    herds = {}, store_used_l = 0, store_capacity_l = 0, wage = 92, housing_occupants = 0},
  {kind = "storehouse", levels = 1, methods = {}, filled = 0, open = 0,
    herds = {}, store_used_l = 0, store_capacity_l = 0, wage = 0, housing_occupants = 0},
  {kind = "monastery", levels = 1, methods = {{id = "monastic_farming", levels = 1}}, filled = 8, open = 0,
    herds = {}, store_used_l = 9000, store_capacity_l = 8000, wage = 92, housing_occupants = 0},
  {kind = "granary", levels = 1, methods = {}, filled = 0, open = 0,
    herds = {}, store_used_l = 0, store_capacity_l = 8000, wage = 0, housing_occupants = 0},
}
local scrolling_place = rowan(20, 0)
scrolling_place.id = "scrolling"
scrolling_place.pops = {}
for index = 1, 60 do
  scrolling_place.pops[index] = {kind = "peasant", culture = "ulaid", religion = "christianity", workers = 20, dependents = 4,
    employed = 18, unemployed = 2, food_days = 40, necessities = 1000, niceties = 200, luxuries = 0,
    satisfaction = 0, births = 0, deaths = 0}
end
VIEWS = {
  [1] = {rowan = rowan(80, 2), nobody = nobody, fada = fada, long = long_place, cards = cards_place, scrolling = scrolling_place, before = nobody},
  [2] = {rowan = rowan(90, 0), nobody = nobody, cards = cards_place, scrolling = scrolling_place, fada = fada, long = long_place, before = nobody},
}
place_data = {
  {id = "rowan", name = "Rowan", kind = "town", size = 3},
  {id = "nobody", name = "No Economy", kind = "town", size = 1},
  {id = "fada", name = "Cluain Mhic Nóis", kind = "monastery", size = 2},
  {id = "long", name = string.rep("\u{D3}", 40), kind = "town", size = 1},
}
local host_game = game
game = {
  on_time = function(callback) callbacks.time = callback end,
  on_select = function(callback) callbacks.select = callback end,
  on_hover = function(callback) callbacks.hover = callback end,
  control = function() end,
  set_map_layer = host_game.set_map_layer,
  mark_unsaved = function()
    unsaved_marks = (unsaved_marks or 0) + 1
    host_game.mark_unsaved()
    note("unsaved_count " .. tostring(unsaved_marks))
  end,
  places = function() return place_data end,
  blights = function(_, revision) return revision == 2 and {"honey"} or {} end,
  pop_members = function() return {} end,
  place = function(id, revision)
    place_calls[#place_calls + 1] = id .. "@" .. revision
    if window.actual_place ~= nil then return window.actual_place(id, revision) end
    local view = VIEWS[revision]
    if view == nil or view[id] == nil then error("game.place: no " .. id .. " at " .. revision) end
    local place = view[id]
    for _, pop in ipairs(place.pops) do
      pop.stock = pop.stock or {}; pop.room_ml = pop.room_ml or 0; pop.equilibrium = pop.equilibrium or 0
    end
    for _, building in ipairs(place.buildings) do
      building.stock = building.stock or {}; building.made = building.made or {}
      building.store_capacity_ml = building.store_capacity_ml or building.store_capacity_l * 1000
      building.housing_occupants = building.housing_occupants or 0
    end
    return place
  end,
}
-- `game.go_to` (CK-381) records its calls as `{kind, id, zoom, revision}` and fails with `go_to_refusal` when that is set.
go_to_calls = {}
go_to_refusal = nil
game.go_to = function(kind, id, zoom, revision)
  go_to_calls[#go_to_calls + 1] = {kind = kind, id = id, zoom = zoom, revision = revision}
  if go_to_refusal ~= nil then error("game.go_to: " .. go_to_refusal) end
end
-- The map-mode buttons (milestone 9, slice 8): `game.set_map_mode` records its calls, and fails when `fail_mode` is set.
set_mode_calls = {}
fail_mode = false
game.set_map_mode = function(name)
  if fail_mode then error("game.set_map_mode: refused") end
  set_mode_calls[#set_mode_calls + 1] = name
end
local set_frame_update = frame.on_update
frame.on_update = function(callback)
  if callback == nil then return set_frame_update(nil) end
  return set_frame_update(function(update)
    callback(update)
    if frame_test_observer then frame_test_observer(update) end
  end)
end
local listbar_library = require("lib.listbar")
local real_layers_new = listbar_library.layers
listbar_library.layers = function(spec) layers_widget = real_layers_new(spec); return layers_widget end
function announce_layers()
  if layers_widget.picker == nil then note("layers closed"); return end
  local rows = layers_widget.picker.rows
  note("layers " .. tostring(rows[1].tick ~= nil) .. " " .. tostring(rows[2].tick ~= nil))
end
function layer_time(rivers, roads)
  callbacks.time({year = 768, month = 1, day = 1, hour = 0, paused = true, speed = 1, economy_revision = 1, rivers = rivers, roads = roads})
end
local buttons_library = require("lib.button")
local real_button_new = buttons_library.new
mode_buttons = {}
bar_buttons = {}
go_buttons = {}
look_buttons = {}
time_buttons = {}
places_text_buttons = 0
local bar_group = nil
local bar_visible = true
buttons_library.new = function(spec)
  local created = real_button_new(spec)
  if spec.text == "places" then places_text_buttons = places_text_buttons + 1 end
  if spec.style == "title" and spec.icon == "location" then
    go_buttons[#go_buttons + 1] = created
  elseif spec.icon == "location" or spec.icon == "pops" or spec.icon == "characters" then
    bar_buttons[spec.icon] = created
  end
  if spec.icon == "cards" or spec.icon == "rows" then look_buttons[spec.icon] = created end
  if spec.icon == "rewind" or spec.icon == "pause" or spec.icon == "fast_forward" then time_buttons[spec.icon] = created end
  if spec.icon == "layers" or spec.icon == "stockpile" or spec.icon == "yield" or spec.icon == "elevation" or spec.icon == "fertility" then mode_buttons[spec.icon] = created end
  return created
end
function announce_modes()
  for _, key in ipairs({"layers", "stockpile", "yield", "elevation", "fertility"}) do
    local button = mode_buttons[key]
    local width, height = button:size()
    note(string.format("mode %s %d %d %s", key, button.x + width / 2, button.y + height / 2, tostring(button.selected == true)))
  end
  note("modes_called " .. table.concat(set_mode_calls, ","))
end
-- Each mode button's and ledger icon's left edge, top edge, width and height, in window points.
function announce_bars()
  note("places_text_buttons " .. places_text_buttons)
  for _, key in ipairs({"layers", "stockpile", "yield", "elevation", "fertility"}) do
    local button = mode_buttons[key]
    local width, height = button:size()
    note(string.format("bar %s %g %g %g %g", key, button.x, button.y, width, height))
  end
  for _, key in ipairs({"location", "pops", "characters"}) do
    local button = bar_buttons[key]
    local width, height = button:size()
    note(string.format("bar %s %g %g %g %g", key, button.x, button.y, width, height))
  end
end
function announce_look()
  local origin_x = panel_window.x + 6
  local origin_y = panel_window.y + panel_window.title_height + 6
  for _, key in ipairs({"cards", "rows"}) do
    local control = look_buttons[key]
    local width, height = control:size()
    note(string.format("look %s %g %g %g %g selected=%s", key, origin_x + control.x, origin_y + control.y, width, height, tostring(control.selected == true)))
  end
end
function announce_selector_liveness()
  note("selector_live " .. tostring(look_buttons.cards ~= nil and look_buttons.cards.frame ~= nil
    and look_buttons.rows ~= nil and look_buttons.rows.frame ~= nil))
end
selector_objects = {}
local function attached_selector_count(window_object)
  local selectors = selector_objects[window_object] or {}
  local count = 0
  for _, attached in ipairs(window_object.attached) do
    for _, selector in ipairs(selectors) do
      if attached == selector then
        count = count + 1
        break
      end
    end
  end
  return count
end
function announce_selector_count()
  note("selector_count " .. attached_selector_count(panel_window))
end
function note(text) window.record(text) end
tooltip_sources = {}
tooltip_source_kinds = {}
capture_tooltip_sources = false
local tooltip = require("lib.tooltip")
local real_tooltip_attach = tooltip.attach
local real_tooltip_label = tooltip.label
tooltip.label = function(key, words)
  tooltip_sources[key] = function() return {words} end
  tooltip_source_kinds[key] = "label"
  return real_tooltip_label(key, words)
end
tooltip.attach = function(key, source)
  if type(source) == "function" then
    local original = source
    source = function(...)
      local content, part, pinned, subject = original(...)
      if capture_tooltip_sources then
        local lines = {}
        for _, line in ipairs(content or {}) do
          local chunks = {}
          if type(line) == "table" then
            for _, span in ipairs(line) do chunks[#chunks + 1] = type(span) == "table" and span.text or tostring(span) end
          else
            chunks[1] = tostring(line)
          end
          lines[#lines + 1] = table.concat(chunks)
        end
        note("source " .. key .. " " .. table.concat(lines, "|") .. " part=" .. tostring(part or "-"))
      end
      return content, part, pinned, subject
    end
  end
  tooltip_sources[key] = source
  tooltip_source_kinds[key] = "lockable"
  return real_tooltip_attach(key, source)
end
local real_tooltip_detach = tooltip.detach
tooltip.detach = function(key)
  tooltip_sources[key] = nil
  tooltip_source_kinds[key] = nil
  return real_tooltip_detach(key)
end
function note_tooltip_kind(name, key)
  note("tooltip_kind " .. name .. " " .. tostring(tooltip_source_kinds[key] or "none"))
end
function note_tooltip(name, key, x, y)
  local source = tooltip_sources[key]
  if source == nil then note("tooltip " .. name .. " <none>"); return end
  local content, part
  if type(source) == "function" then content, part = source(x or 0, y or 0)
  else content = tooltip.content(source.class, source.args) end
  local function line_text(line)
    if type(line) ~= "table" then return tostring(line) end
    if type(line.text) == "string" then return line.text end
    local parts = {}
    for _, span in ipairs(line) do parts[#parts + 1] = line_text(span) end
    return table.concat(parts)
  end
  local lines = {}
  if type(content) == "table" then
    if content.title ~= nil then lines[#lines + 1] = "title=" .. content.title end
    for _, line in ipairs(content) do
      lines[#lines + 1] = line_text(line)
    end
  end
  note("tooltip " .. name .. " " .. table.concat(lines, "|") .. " part=" .. tostring(part or "-"))
end
function announce_main_tooltips()
  note_tooltip("date", "date_readout")
  note_tooltip_kind("date", "date_readout")
  note_tooltip("yield", mode_buttons.yield.key)
  note_tooltip_kind("mode_yield", mode_buttons.yield.key)
  if date_readout_rect ~= nil then
    note(string.format("date_hit %g %g %g %g", date_readout_rect.x, date_readout_rect.y,
      date_readout_rect.width, date_readout_rect.height))
  end
end
function note_price_content(name, place, good)
  tooltip.refresh()
  local lines = tooltip.content("price", {place = place, good = good})
  local text = {}
  for _, line in ipairs(lines or {}) do text[#text + 1] = type(line) == "string" and line or table.concat(line) end
  note("price_content " .. name .. " " .. table.concat(text, "|"))
end
local drawing_card = false
colour_watch = false
local ui_library = require("lib.ui")
local real_ui_texture = ui_library.texture
local texture_names = {}
ui_library.texture = function(name)
  local token = real_ui_texture(name)
  texture_names[token] = name
  return token
end
local real_texture_load = texture.load
texture.load = function(name)
  if name:match("^ui/goods/") then note("goodsload " .. name) end
  return real_texture_load(name)
end
local quad_places = {}
local real_set_position = render.set_position
render.set_position = function(quad, x, y)
  real_set_position(quad, x, y)
  quad_places[quad] = {x, y}
end
local real_destroy_quad = render.destroy_quad
render.destroy_quad = function(quad)
  real_destroy_quad(quad)
  quad_places[quad] = nil
end
local real_create_quad = render.create_quad
render.create_quad = function(spec)
  local name = texture_names[spec.texture]
  if name ~= nil and name:match("^ui/goods/") then
    note(string.format("goodsquad %s %g %g %g %g %s", name, spec.x, spec.y, spec.width, spec.height, tostring(spec.tint or "-")))
  end
  if name ~= nil and name:match("^ui/theme/cut3_") then note("tooltip_panel_quad " .. name) end
  if drawing_card then
    note(string.format("cardquad %s %g %g %g %g %s", tostring(spec.texture), spec.x, spec.y,
      spec.width, spec.height, tostring(spec.tint or "-")))
  end
  local quad = real_create_quad(spec)
  quad_places[quad] = {spec.x, spec.y}
  return quad
end
local text_library = require("lib.text")
-- CK-324: right after a set, before any move can repair it, every glyph quad is where its glyph belongs on the line.
local function expect_laid_out(line)
  for index, glyph in ipairs(line.glyphs) do
    local kept = quad_places[glyph.quad]
    local wanted = line.x + glyph.x * ui_library.P
    if kept == nil or kept[1] ~= wanted then
      error("glyph " .. index .. " of a line is drawn at " .. tostring(kept and kept[1]) .. ", not at " .. wanted, 3)
    end
  end
end
local real_text_set = text_library.set
text_library.set = function(line, content)
  real_text_set(line, content)
  expect_laid_out(line)
  line.ck_test_text = content
  line.ck_test_runs = {{colour = line.colour, text = content}}
end
local real_text_set_segments = text_library.set_segments
text_library.set_segments = function(line, segments)
  real_text_set_segments(line, segments)
  expect_laid_out(line)
  local words, runs = {}, {}
  for _, segment in ipairs(segments) do
    words[#words + 1] = segment.text
    runs[#runs + 1] = {colour = segment.colour or line.colour, text = segment.text}
  end
  line.ck_test_text = table.concat(words)
  line.ck_test_runs = runs
end
local real_text_set_colour = text_library.set_colour
text_library.set_colour = function(line, colour)
  real_text_set_colour(line, colour)
  if line.ck_test_text ~= nil then line.ck_test_runs = {{colour = colour, text = line.ck_test_text}} end
end
local real_text_move = text_library.move
text_library.move = function(line, x, y)
  real_text_move(line, x, y)
  if drawing_card and line.ck_test_text ~= nil then
    note(string.format("cardtext %g %g %d %s %s", line.x, line.y, line.width, line.colour, line.ck_test_text))
    for _, run in ipairs(line.ck_test_runs or {}) do
      note(string.format("cardrun %g %g %s=%s", line.x, line.y, run.colour, run.text))
    end
  end
  if ellipsis_watch and line.ck_test_text and line.ck_test_text:find('…', 1, true) then
    local found = false
    for _, glyph in ipairs(line.glyphs) do
      assert(not glyph.texture:find('replacement', 1, true), 'cut name has no replacement glyph')
      if glyph.texture:find('U+2026.png', 1, true) then found = true end
    end
    assert(found, 'cut name uses ellipsis glyph')
    note('ellipsis_glyph_ok')
  end
  if colour_watch and line.ck_test_text ~= nil then
    for _, run in ipairs(line.ck_test_runs or {}) do
      note(string.format("tintline %s|%s=%s", line.ck_test_text, run.colour, run.text))
    end
  end
end
local real_group_visible = render.set_group_visible
local real_set_hit = render.set_hit
date_readout_rect = nil
render.set_hit = function(key, rects, group)
  if key == "places_bar" then bar_group = group end
  if key == "date_readout" and rects ~= nil and rects[1] ~= nil then date_readout_rect = rects[1] end
  return real_set_hit(key, rects, group)
end
render.set_group_visible = function(group, visible)
  if group == bar_group then bar_visible = visible end
  return real_group_visible(group, visible)
end
function time(hour, revision, paused)
  callbacks.time({year = 768, month = 1, day = 1, hour = hour, paused = paused == true, speed = 1, economy_revision = revision, events_revision = revision, world = 0})
end
function select_place(id, name) callbacks.select({id = id, name = name, kind = "town", size = 3}) end
function use_many_ledger_places()
  local source = {
    {id = "rowan", name = "Rowan", kind = "town", size = 3},
    {id = "cards", name = "Cards", kind = "town", size = 3},
    {id = "nobody", name = "No Economy", kind = "town", size = 1},
    {id = "long", name = string.rep("Ó", 40), kind = "town", size = 1},
  }
  place_data = {}
  for index = 1, 48 do place_data[index] = source[(index - 1) % #source + 1] end
end

-- Every list's rows, as created and as replaced.
local lists = require("lib.list")
local real_list_new = lists.new
local function row_text(item)
  if type(item) == "string" then return item end
  local first = item.cells[1] ~= nil and item.cells[1].text or ""
  local location_line = first:match("^people:") or first:match("^  workers:") or first:match("^  dependents:")
    or first:match("^housing:") or first:match("^crowding:") or first:match("^food:") or first:match("^building land:")
    or first:match("^storage:") or first:match("^lost to overflow last month:") or first == "temperature" or first == "wind"
  if item.tooltip ~= nil and item.cells[1] ~= nil and item.cells[1].x == 1 and location_line then
    local joined = {}
    for _, cell in ipairs(item.cells) do joined[#joined + 1] = cell.text end
    return table.concat(joined)
  end
  local cells = {}
  for _, cell in ipairs(item.cells) do
    cells[#cells + 1] = string.format("%s@%g:%s:%s", cell.text, cell.x, cell.align, cell.colour or "-")
  end
  local icon = item.icon and (item.icon.image or item.icon.name) or "-"
  local bar = item.bar ~= nil and string.format(";bar=%g,%g,%s", item.bar.x, item.bar.width, tostring(item.bar.value)) or ""
  return table.concat(cells, ",") .. ";stripe=" .. (item.stripe or "-") .. ";icon=" .. icon .. bar
end
function rows_text(items)
  local rows = {}
  for index, item in ipairs(items) do rows[index] = row_text(item) end
  return table.concat(rows, "|")
end
lists.new = function(spec)
  local created = real_list_new(spec)
  note("rows " .. rows_text(created.items))
  local real_set_items = created.set_items
  function created:set_items(items)
    note("rows " .. rows_text(items))
    real_set_items(self, items)
  end
  list_object = created
  return created
end
local cards_library = require("lib.cards")
local real_cards_new = cards_library.new
local function observe_card_items(items)
  for _, item in ipairs(items) do
    local draw = item.draw
    item.draw = function(...)
      drawing_card = true
      local result = draw(...)
      drawing_card = false
      return result
    end
  end
end
local function cards_summary(object)
  local heights = {}
  for index, item in ipairs(object.items) do heights[index] = tostring(item.height) end
  note("cardstack gap=" .. object.gap .. " heights=" .. table.concat(heights, ","))
end
cards_library.new = function(spec)
  observe_card_items(spec.items)
  card_object = real_cards_new(spec)
  cards_summary(card_object)
  local real_set_items = card_object.set_items
  function card_object:set_items(items, gap)
    observe_card_items(items)
    real_set_items(self, items, gap)
    cards_summary(self)
  end
  return card_object
end
local tabs_library = require("lib.tabs")
local real_tabs_new = tabs_library.new
tabs_by_title = {}
tabs_library.new = function(spec)
  tabs_object = real_tabs_new(spec)
  local name = spec.window.title
  for candidate, window in pairs(window_objects or {}) do
    if window == spec.window then name = candidate; break end
  end
  tabs_by_title[name] = tabs_object
  return tabs_object
end
local windows = require("lib.window")
local real_windows_new = windows.new
window_objects = {}
windows.new = function(spec)
  panel_window = real_windows_new(spec)
  window_objects[spec.title] = panel_window
  selector_objects[panel_window] = {}
  local real_attach = panel_window.attach
  function panel_window:attach(item)
    if type(item.buttons) == "table" and item.buttons.cards ~= nil and item.buttons.rows ~= nil then
      table.insert(selector_objects[self], item)
    end
    return real_attach(self, item)
  end
  return panel_window
end
-- The centre of each tab button, in window points, for the driver to click.
function announce_tabs()
  local x, y = panel_window:position()
  local _, right = tabs_object.window:title_bounds()
  for index, item in ipairs(tabs_object.items) do
    local width, height = tabs_object.buttons[index]:size()
    note(string.format("tab %s %d %d %s", item.key, x + tabs_object.buttons[index].x + width / 2,
      y + tabs_object.buttons[index].y + height / 2,
      (tabs_object.buttons[index].text or "") .. " selected=" .. tostring(tabs_object.buttons[index].selected == true)))
  end
  local last = tabs_object.buttons[#tabs_object.buttons]
  note(string.format("tab_row_edges %g %g", last.x + last:size(), right))
end
function announce_ledger()
  local ledger = window_objects.ledger
  if ledger == nil or ledger.closed then
    note("ledger closed bar_visible=" .. tostring(bar_visible))
    return
  end
  local x, y = ledger:position()
  local width, height = ledger:size()
  local _, room_end = ledger:title_bounds()
  local last_tab = tabs_by_title.ledger.buttons[#tabs_by_title.ledger.buttons]
  note(string.format("ledger_tab_row_edges %g %g", last_tab.x + last_tab:size(), room_end))
  local content_x, content_y = ledger:content_origin()
  note(string.format("ledger %g %g %g %g content=%g %g draggable=%s bar_visible=%s tab=%s",
    x, y, width, height, ledger.content_width, ledger.content_height, tostring(ledger.draggable), tostring(bar_visible),
    tabs_object:current()))
  note(string.format("ledger_origin %g %g", content_x, content_y))
  local close = ledger.close_button
  if close ~= nil then
    note(string.format("ledger_close %g %g", x + close.x + close.width / 2, y + close.y + close.height / 2))
  end
end
function announce_ledger_tabs()
  panel_window = window_objects.ledger
  tabs_object = tabs_by_title.ledger
  announce_tabs()
end
function announce_place_tabs()
  panel_window = window_objects.Rowan
  tabs_object = tabs_by_title.Rowan
  announce_tabs()
  note("place_selected " .. tabs_object:current())
  note("place_cards_open " .. tostring(card_object ~= nil and not card_object.closed))
end
function announce_active_panel()
  note(string.format("active_panel %s %s ledger_closed=%s", tabs_object.items[1].labels[tabs_object.tier], tabs_object:current(),
    tostring(window_objects.ledger == nil or window_objects.ledger.closed)))
  note("place_calls " .. table.concat(place_calls, ","))
end
function announce_location_tooltips()
  local line = list_object
  local function tip(row, x, name)
    local y = line.origin_y + line.y - line.s + (row - 0.5) * 26
    note_tooltip(name, line.row_keys[row], line.origin_x + line.x + x, y)
    note_tooltip_kind(name, line.row_keys[row])
  end
  local ui_pixel = require("lib.ui").P
  local people_heading = line.items[1].cells[1]
  tip(1, people_heading.x * ui_pixel + 1, "people_word")
  local people_cells = line.items[2].cells
  tip(2, people_cells[1].x * ui_pixel + 1, "people_number")
  tip(2, people_cells[3].x * ui_pixel + 1, "food_number")
  note_tooltip("title", window_objects.Rowan.title_key)
  note_tooltip_kind("title", window_objects.Rowan.title_key)
  note_tooltip("location_tab", tabs_by_title.Rowan.buttons[1].key)
  note_tooltip_kind("location_tab", tabs_by_title.Rowan.buttons[1].key)
  for row_index, row in ipairs(line.items) do
    if type(row) == "table" and row.tooltip ~= nil then
      local y = line.origin_y + line.y - line.s + (row_index - 0.5) * 26
      for cell_index, cell in ipairs(row.cells) do
        local width = font.layout(cell.text, cell.font or "standard").width * ui_pixel
        local x = line.origin_x + line.x + cell.x * ui_pixel + (cell.align == "right" and -width / 2 or width / 2)
        note_tooltip("tab_" .. row_index .. "_" .. cell_index, line.row_keys[row_index], x, y)
        note_tooltip_kind("tab_" .. row_index .. "_" .. cell_index, line.row_keys[row_index])
      end
    end
  end
end
function announce_wrapped_housing_source()
  local place = game.place("rowan", 1)
  local module = require("lib.location")
  local rows = module.rows(module.lines("location", place), 204)
  local continued = false
  for _, row in ipairs(rows) do
    if row.tooltip_place == place.id then
      local text = ""
      for _, cell in ipairs(row.cells) do text = text .. cell.text end
      if text:match("^  ") and (text:find("80/100", 1, true) or text:find("10/20", 1, true)) then
        note("housing_row " .. text)
        for index, cell in ipairs(row.cells) do
          if cell.text:find("/", 1, true) then
            local content = row.tooltip(0, 0, index)
            if content ~= nil then
              local parts = {}
              for _, value in ipairs(content) do
                parts[#parts + 1] = type(value) == "table" and value.text or tostring(value)
              end
              note("housing_continuation " .. table.concat(parts, "|"))
              continued = true
              break
            end
          end
        end
      end
    end
  end
  note("housing_continuation_found " .. tostring(continued))
end
function announce_ledger_cell_tips()
  local line = list_object
  local function tip(row, x, name)
    local y = line.origin_y + line.y - line.s + (row - 0.5) * 26
    note_tooltip(name, line.row_keys[row], line.origin_x + line.x + x, y)
    note_tooltip_kind(name, line.row_keys[row])
  end
  local place = line.items[2]
  local food = place.cells[3]
  local P = require('lib.ui').P
  note(string.format('ledger_food_center %g %g', line.origin_x + line.x + (food.x - font.layout(food.text).width / 2) * P,
    line.origin_y + line.y - line.s + 1.5 * 26))
  tip(1, 2 + font.layout("name").width, "heading_name")
  tip(1, line.width - 84, "heading_people")
  tip(1, line.width - 20, "heading_food")
  tip(2, 3, "place_name")
  tip(2, line.width - 84, "place_people")
  tip(2, line.width - 20, "place_food")
  note("ledger_row_count " .. tostring(#line.items) .. " " .. tostring(place and place.cells[1].text))
  capture_tooltip_sources = true
end
function announce_ledger_pop_tips()
  local line = list_object
  local item = line.items[1]
  local ui_pixel = require("lib.ui").P
  local y = line.origin_y + line.y - line.s + 13 * ui_pixel
  local function tip(x, name)
    note_tooltip(name, line.row_keys[1], line.origin_x + line.x + x, y)
    note_tooltip_kind(name, line.row_keys[1])
  end
  tip(7 * ui_pixel, "pop_icon")
  tip(item.cells[1].x * ui_pixel + 1, "pop_kind")
  tip(item.cells[2].x * ui_pixel - 1, "pop_size")
  tip(item.cells[3].x * ui_pixel + 1, "pop_place")
  note("pop_size_total " .. item.cells[2].text)
end
function announce_last_place_call() note("last_place_call " .. tostring(place_calls[#place_calls])) end
function announce_pop_clip()
  for _, item in ipairs(list_object.items) do
    if item.icon ~= nil and item.icon.name == "pops" then
      local cell = item.cells[1]
      if cell.text:sub(-2) == ".." then
        note(string.format("pop_clip x=%d right=%d", cell.x, cell.x + font.layout(cell.text).width))
        return
      end
    end
  end
  error("no clipped pop label")
end
-- Whether the title and the tabs sit inside the panel without touching: the shown title ends before the first tab, the last tab
-- ends inside the window, and the whole title is kept.
function announce_fit(expected_title)
  local width = panel_window:size()
  local first = tabs_object.buttons[1]
  local last = tabs_object.buttons[#tabs_object.buttons]
  local last_width = last:size()
  note(string.format("fit title=%s tabs_right=%s title_clear=%s", tostring(panel_window.title == ""),
    tostring(last.x + last_width <= width), tostring(8 * require("lib.ui").P + panel_window.title_text_width <= first.x)))
  note("place_label " .. first.line.ck_test_text)
  note("place_tier " .. tabs_object.tier)
  for index, button in ipairs(tabs_object.buttons) do local button_width = button:size(); note(string.format("place_tab_geometry %d %g %g", index, button.x, button_width)) end
  note("tabs_left " .. tostring(first.x >= 0))
  local apart = true
  for index = 1, #tabs_object.buttons - 1 do
    local button, width = tabs_object.buttons[index], tabs_object.buttons[index]:size()
    apart = apart and button.x + width <= tabs_object.buttons[index + 1].x
  end
  apart = apart and last.x + last_width <= panel_window.outer_width and (panel_window.close_button == nil or last.x + last_width <= panel_window.close_button.x)
  note("apart " .. tostring(apart))
  note("shown " .. panel_window.shown_title)
  note("list_rows " .. list_object.rows)
end
function announce_floor() note("floor " .. require("lib.location").min_width()) end
function announce_geometry()
  local x, y = panel_window:position()
  local width, height = panel_window:size()
  note(string.format("panel %d %d %d %d", x, y, width, height))
end
steps = {}
"#;

fn script(steps: &[&str]) -> String {
    script_with_prelude("", steps)
}

fn script_with_prelude(prelude: &str, steps: &[&str]) -> String {
    let main_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ui/main.lua");
    let main = std::fs::read_to_string(main_path).expect("the production UI script");
    let mut queued = String::new();
    for step in steps {
        writeln!(queued, "steps[#steps + 1] = function()\n{step}\nend")
            .expect("a string takes text");
    }
    // `main.lua` registers its own `on_opened`; the step runner replaces it, after it.
    format!(
        "{PREFIX}\n{prelude}\n{main}\n{queued}\nwindow.on_opened(function() table.remove(steps, 1)() end)\n"
    )
}

/// A rig at 2 points per pixel, its window set to 1800 by 900 points: the left third is 600 points, wide enough for every fixture
/// line without wrapping.
fn rig(steps: &[&str]) -> Rig {
    let mut rig = Rig::new_fixture_body(&script(steps));
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig
}

/// The building lines of a place as the production bridge delivers them to the production Lua (CK-541 §5): the world view is posted
/// to the game's view cache, `game.place` serves it through the production `place_function` and serialization, and the Lua builds
/// the text from the table it gets. Nothing is copied into a fixture table.
pub(crate) fn bridge_building_lines(
    world: std::sync::Arc<crate::game::view::EconomyView>,
    scenario: &ck_map::Scenario,
    place_id: &str,
) -> Vec<String> {
    let cache = std::sync::Arc::new(crate::game_api::ViewCache::default());
    cache.post(1, world);
    let actual_place = crate::game_api::place_function(
        cache,
        crate::game_api::places_of(scenario),
        crate::place_names::PlaceNameSetting::default(),
    );
    let step = format!(
        "local place = game.place('{place_id}', 1)\nfor _, line in ipairs(require('lib.location').lines('buildings', place)) do note('line ' .. line) end"
    );
    let mut rig = Rig::new_fixture_body_with_functions(
        &script(&[&step]),
        vec![("actual_place", actual_place)],
    );
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    notes(&rig)
        .into_iter()
        .filter_map(|line| line.strip_prefix("line ").map(str::to_owned))
        .collect()
}

fn rig_with_settings(steps: &[&str], settings: ck_lua::Extension) -> Rig {
    let mut rig = Rig::new_fixture_body_with_settings(&script(steps), settings);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig
}

fn rig_with_prelude_at(prelude: &str, steps: &[&str], width: u32, height: u32, scale: u32) -> Rig {
    let mut rig = Rig::new_fixture_body(&script_with_prelude(prelude, steps));
    rig.deliver_fixture_frame_at(width, height, scale);
    rig
}

fn rig_at(steps: &[&str], width: u32, height: u32, scale: u32) -> Rig {
    let mut rig = Rig::new_fixture_body(&script(steps));
    rig.deliver_fixture_frame_at(width, height, scale);
    rig
}

/// Observers for the list bars of the location panel (CK-296): the bar the shipped script made (`panel_bar`, the newest) and how many
/// were made, the rows it last was given and returned, the content class the last tooltip asked for, and where the picker's rows are.
/// The ledger has bars of its own, which these leave alone.
pub(super) const PANEL_BARS: &str = r#"
do
local listbar_library = require("lib.listbar")
local real_listbar_new = listbar_library.new
panel_bars = 0
listbar_library.new = function(spec)
  local created = real_listbar_new(spec)
  if spec.window.title == "ledger" then return created end
  panel_bars = panel_bars + 1
  panel_bar = created
  local real_view = created.view
  function created:view(rows)
    local shown = real_view(self, rows)
    panel_shown, panel_given = shown, rows
    return shown
  end
  return created
end
local tooltip_library = require("lib.tooltip")
local real_tooltip_content = tooltip_library.content
tooltip_library.content = function(class, args)
  last_content = {class = class, args = args}
  return real_tooltip_content(class, args)
end
spy_hits, spy_offsets = {}, {}
local real_spy_hit = render.set_hit
render.set_hit = function(key, rects, group)
  spy_hits[key] = rects ~= nil and {rects = rects, group = group} or nil
  return real_spy_hit(key, rects, group)
end
local real_spy_offset = render.set_group_offset
render.set_group_offset = function(group, x, y)
  spy_offsets[group] = {x, y}
  return real_spy_offset(group, x, y)
end
end
function hit_centre(key)
  local kept = spy_hits[key]
  local offset = spy_offsets[kept.group] or {0, 0}
  local rect = kept.rects[1]
  return rect.x + offset[1] + rect.width / 2, rect.y + offset[2] + rect.height / 2
end
-- Notes the bar's buttons (centre, and rectangle in content points), its choices, count and the scroll of `scroller` ("list" or "cards").
function announce_panel_bar(scroller)
  local ox, oy = panel_bar.window:content_origin()
  for name, control in pairs({filter = panel_bar.filter_button, sort = panel_bar.sort_button}) do
    local width, height = control:size()
    note(string.format("pbar_%s %g %g", name, ox + control.x + width / 2, oy + control.y + height / 2))
    note(string.format("pbar_%s_rect %g %g %g %g", name, control.x, control.y, width, height))
  end
  note(string.format("pbar_content %g %g", panel_bar.window.content_width, panel_bar.window.content_height))
  local scroll = scroller == "cards" and card_object:scroll_position() or (scroller == "list" and list_object:scroll_position() or -1)
  note("pstate ticks=" .. panel_bar.ticks .. " sort=" .. tostring(panel_bar.sort_index) .. " bars=" .. panel_bars
    .. " shown=" .. #panel_shown .. " given=" .. #panel_given .. " scroll=" .. scroll)
  note("pcount " .. tostring(panel_bar.count.ck_test_text or ""))
end
function announce_ppicker()
  local picker = panel_bar.picker
  local labels = {}
  for index, row in ipairs(picker.rows) do
    labels[index] = row.entry.label
    if row.key ~= nil then
      local x, y = hit_centre(row.key)
      note(string.format("pick|%s|%g|%g", row.entry.label, x, y))
    end
  end
  note("ppicker " .. picker.kind .. " " .. table.concat(labels, ","))
end
-- The market's rows as the list shows them: the goods' names in order (the figures and the header are not goods).
function note_order(name)
  local names = {}
  for _, row in ipairs(panel_shown) do names[#names + 1] = row.sort.name end
  note(name .. " " .. table.concat(names, ","))
end
function note_kinds(name)
  local kinds = {}
  for _, row in ipairs(panel_shown) do kinds[#kinds + 1] = row.item.kind .. "@" .. row.index end
  note(name .. " " .. table.concat(kinds, ","))
end
function expect_that(ok, message) if not ok then error(message, 2) end end
function eq_that(actual, wanted, message)
  if actual ~= wanted then error(message .. ": got " .. tostring(actual) .. ", wanted " .. tostring(wanted), 2) end
end
-- Pops with every field a card and a row read.
function make_pop(kind, workers, dependents, food, mood)
  return {kind = kind, culture = "ulaid", religion = "christianity", workers = workers, dependents = dependents,
    employed = workers, unemployed = 0, food_days = food, necessities = 1000, niceties = 0, luxuries = 0, satisfaction = mood,
    births = 0, deaths = 0, basic_housing = 0, makeshift_housing = 0, crowding_pm = 0}
end
"#;

/// The place `cards` with five pops (peasant 40 people, monk 5, peasant 120, noble 10, monk 5) and its fourth building the one with the
/// most positions filled and a wage of 3, as revision 1; revisions 2 and 3 have it with no monks.
pub(super) const PANEL_FIXTURE: &str = r#"
VIEWS[1].cards.pops = {
  make_pop("peasant", 30, 10, 50, 5), make_pop("clergy", 3, 2, 300, -2), make_pop("peasant", 100, 20, 20, 9),
  make_pop("noble", 5, 5, 90, 1), make_pop("clergy", 4, 1, 200, 3),
}
VIEWS[1].cards.buildings[4].filled = 99
VIEWS[1].cards.buildings[4].wage = 3000
do
  local no_monks = {}
  for key, value in pairs(VIEWS[1].cards) do no_monks[key] = value end
  no_monks.pops = {make_pop("peasant", 30, 10, 50, 5), make_pop("peasant", 100, 20, 20, 9)}
  VIEWS[2].cards = no_monks
  VIEWS[3] = VIEWS[2]
end
"#;

/// A rig on the shared panel fixture at 1800 by 900 points.
pub(super) fn panel_rig(steps: &[&str]) -> Rig {
    rig_with_prelude_at(
        &format!("{PANEL_BARS}\n{PANEL_FIXTURE}"),
        steps,
        1800,
        900,
        2,
    )
}

/// The last note that starts with `prefix`.
pub(super) fn pnote(rig: &Rig, prefix: &str) -> String {
    notes(rig)
        .into_iter()
        .rev()
        .find(|line| line.starts_with(prefix))
        .unwrap_or_else(|| panic!("no note {prefix}: {:?}", notes(rig)))
}

/// The note `{name} x y` as a point.
pub(super) fn ppoint(rig: &Rig, name: &str) -> (f64, f64) {
    let line = pnote(rig, &format!("{name} "));
    let mut parts = line[name.len() + 1..].split_whitespace();
    (
        parts.next().unwrap().parse().unwrap(),
        parts.next().unwrap().parse().unwrap(),
    )
}

/// The centre of the picker row labelled `label`, as the last `announce_ppicker` marked it.
pub(super) fn ppick(rig: &Rig, label: &str) -> (f64, f64) {
    let prefix = format!("pick|{label}|");
    let line = pnote(rig, &prefix);
    let mut parts = line[prefix.len()..].split('|');
    (
        parts.next().unwrap().parse().unwrap(),
        parts.next().unwrap().parse().unwrap(),
    )
}

/// A click at a point and a frame at the rig's 1800 by 900.
pub(super) fn pclick_at(rig: &mut Rig, (x, y): (f64, f64)) {
    rig.feed(&[
        PointerEvent::Down(points(x, y)),
        PointerEvent::Up(points(x, y)),
    ]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
}

pub(super) fn pclick(rig: &mut Rig, name: &str) {
    let at = ppoint(rig, name);
    pclick_at(rig, at);
}

pub(super) fn ppick_click(rig: &mut Rig, label: &str) {
    let at = ppick(rig, label);
    pclick_at(rig, at);
}

fn notes(rig: &Rig) -> Vec<String> {
    rig.tables
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter_map(|value| match value {
            ConfigValue::String(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn tint_line(recorded: &[String], content: &str, colour: &str, fragment: &str) -> bool {
    let wanted = format!("tintline {content}|{colour}={fragment}");
    recorded.iter().any(|line| line == &wanted)
}

/// The lists' rows, in the order they were created or replaced, as text.
fn rows(rig: &Rig) -> Vec<String> {
    notes(rig)
        .into_iter()
        .filter_map(|line| line.strip_prefix("rows ").map(str::to_owned))
        .collect()
}

fn card_stacks(rig: &Rig) -> Vec<String> {
    notes(rig)
        .into_iter()
        .filter_map(|line| line.strip_prefix("cardstack ").map(str::to_owned))
        .collect()
}

fn look_point(rig: &Rig, key: &str) -> (f64, f64) {
    let prefix = format!("look {key} ");
    let line = notes(rig)
        .into_iter()
        .rev()
        .find(|line| line.starts_with(&prefix))
        .unwrap_or_else(|| panic!("no look button {key}: {:?}", notes(rig)));
    let mut parts = line[prefix.len()..].split_whitespace();
    let x = parts.next().unwrap().parse::<f64>().unwrap();
    let y = parts.next().unwrap().parse::<f64>().unwrap();
    (x + 13.0, y + 15.0)
}

fn click_look(rig: &mut Rig, key: &str) {
    let (x, y) = look_point(rig, key);
    rig.feed(&[
        PointerEvent::Down(points(x, y)),
        PointerEvent::Up(points(x, y)),
    ]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
}

#[test]
fn an_effective_list_look_choice_marks_unsaved_but_reselecting_it_does_not() {
    let mut rig = rig(&[
        "time(1, 1) select_place('rowan', 'Rowan') announce_tabs()",
        "announce_look()",
    ]);
    rig.opened();
    click_tab(&mut rig, "pops");
    rig.opened();
    assert!(
        rig.control_receiver
            .try_iter()
            .all(|message| !matches!(message, crate::game::core::Message::MarkUnsaved)),
        "changing the location tab is navigation"
    );
    click_look(&mut rig, "rows");
    assert!(notes(&rig).iter().any(|line| line == "unsaved_count 1"));
    click_look(&mut rig, "rows");
    assert!(notes(&rig).iter().any(|line| line == "unsaved_count 1"));
    click_look(&mut rig, "cards");
    assert!(notes(&rig).iter().any(|line| line == "unsaved_count 2"));
    let marks: Vec<_> = notes(&rig)
        .into_iter()
        .filter(|line| line.starts_with("unsaved_count "))
        .collect();
    assert_eq!(marks, ["unsaved_count 1", "unsaved_count 2"]);
    assert_eq!(
        rig.control_receiver.try_iter().collect::<Vec<_>>(),
        [
            crate::game::core::Message::MarkUnsaved,
            crate::game::core::Message::MarkUnsaved,
        ],
        "the effective look choices reach the real core channel once each"
    );
}

fn tab_point(rig: &Rig, key: &str) -> (f64, f64) {
    let prefix = format!("tab {key} ");
    let line = notes(rig)
        .into_iter()
        .rev()
        .find(|line| line.starts_with(&prefix))
        .unwrap_or_else(|| panic!("no tab {key}: {:?}", notes(rig)));
    let mut parts = line[prefix.len()..].split_whitespace();
    let x = parts.next().unwrap().parse().unwrap();
    let y = parts.next().unwrap().parse().unwrap();
    (x, y)
}

fn click_tab(rig: &mut Rig, key: &str) {
    click_tab_at(rig, key, (1800, 900));
}

/// Clicks the tab `key` and delivers a frame at the window size `(width, height)`.
fn click_tab_at(rig: &mut Rig, key: &str, (width, height): (u32, u32)) {
    let (x, y) = tab_point(rig, key);
    rig.feed(&[
        PointerEvent::Down(points(x, y)),
        PointerEvent::Up(points(x, y)),
    ]);
    // A frame at the rig's own size, so that the pointer is dispatched without the window being resized.
    rig.deliver_fixture_frame_at(width, height, 2);
}

const LOCATION_ROWS: &str = "people@1:left:#c9932e;stripe=-;icon=-;bar=38,255,nil|120 @1:left:-,people@23:left:#92ddea,80 @223:left:-,workers@239:left:#92ddea;stripe=-;icon=-|40 @1:left:-,dependents@17:left:#92ddea,2 @238:left:-,births@248:left:#92ddea;stripe=-;icon=-|1 @1:left:-,deaths@11:left:#92ddea;stripe=-;icon=-|food for the year@1:left:#92ddea,—@293:right:-;stripe=-;icon=-;bar=110,173,0|housing@1:left:#c9932e;stripe=-;icon=-;bar=44,249,nil|basic@1:left:#92ddea,80@269:right:-,/100@293:right:-;stripe=-;icon=-;bar=72,40,0.8|makeshift@1:left:#92ddea,10@275:right:-,/20@293:right:-;stripe=-;icon=-;bar=72,40,0.5|crowding@1:left:#92ddea,50%@293:right:-;stripe=-;icon=-|land and storage@1:left:#c9932e;stripe=-;icon=-;bar=93,200,nil|building land@1:left:#92ddea,4200@243:right:-,/24200 m²@293:right:-;stripe=-;icon=-;bar=73,40,0.17355371900826|storage@1:left:#92ddea,5400@247:right:-,/86400 L@293:right:-;stripe=-;icon=-;bar=72,40,0.0625|lost to overflow@1:left:#92ddea,0@293:right:-;stripe=-;icon=-|weather@1:left:#c9932e;stripe=-;icon=-;bar=45,248,nil|market@1:left:#c9932e;stripe=-;icon=-;bar=39,254,nil|good@16:left:#92ddea,price@212:right:#92ddea,base@238:right:#92ddea,buy/sell@246:left:#9a927e;stripe=-;icon=-|oats@16:left:#92ddea,100@212:right:-,100@238:right:-;stripe=-;icon=goods/oats;bar=246,46,nil|ale@16:left:#92ddea,2.5@212:right:-,2@238:right:-;stripe=-;icon=goods/ale;bar=246,46,nil";
const NOBODY_ROWS: &str = "people@1:left:#c9932e;stripe=-;icon=-;bar=38,255,nil|0 @1:left:-,people@11:left:#92ddea,0 @229:left:-,workers@239:left:#92ddea;stripe=-;icon=-|0 @1:left:-,dependents@11:left:#92ddea,0 @238:left:-,births@248:left:#92ddea;stripe=-;icon=-|0 @1:left:-,deaths@11:left:#92ddea;stripe=-;icon=-|food for the year@1:left:#92ddea,—@293:right:-;stripe=-;icon=-;bar=110,173,0|housing@1:left:#c9932e;stripe=-;icon=-;bar=44,249,nil|basic@1:left:#92ddea,0@281:right:-,/0@293:right:-;stripe=-;icon=-;bar=72,40,0|makeshift@1:left:#92ddea,0@281:right:-,/0@293:right:-;stripe=-;icon=-;bar=72,40,0|crowding@1:left:#92ddea,0%@293:right:-;stripe=-;icon=-|land and storage@1:left:#c9932e;stripe=-;icon=-;bar=93,200,nil|building land@1:left:#92ddea,0@267:right:-,/0 m²@293:right:-;stripe=-;icon=-;bar=73,40,0|storage@1:left:#92ddea,0@271:right:-,/0 L@293:right:-;stripe=-;icon=-;bar=72,40,0|lost to overflow@1:left:#92ddea,0@293:right:-;stripe=-;icon=-|weather@1:left:#c9932e;stripe=-;icon=-;bar=45,248,nil|market@1:left:#c9932e;stripe=-;icon=-;bar=39,254,nil|good@16:left:#92ddea,price@212:right:#92ddea,base@238:right:#92ddea,buy/sell@246:left:#9a927e;stripe=-;icon=-";

fn card_run(recorded: &[String], colour: &str, value: &str) -> bool {
    let wanted = format!("{colour}={value}");
    recorded.iter().any(|line| {
        line.strip_prefix("cardrun ")
            .is_some_and(|run| run.splitn(3, ' ').nth(2) == Some(wanted.as_str()))
    })
}

fn card_run_at(recorded: &[String], x: u32, y: u32, colour: &str, value: &str) -> bool {
    recorded
        .iter()
        .any(|line| line == &format!("cardrun {x} {y} {colour}={value}"))
}

// ---------------------------------------------------------------------------------------------
// The map-mode buttons (milestone 9, slice 8)
// ---------------------------------------------------------------------------------------------

/// The last announced rectangle `[x, y, width, height]`, in whole window points, of the button `key`.
fn bar_button(rig: &Rig, key: &str) -> [i64; 4] {
    let prefix = format!("bar {key} ");
    let line = notes(rig)
        .into_iter()
        .rev()
        .find(|line| line.starts_with(&prefix))
        .unwrap_or_else(|| panic!("no bar button {key}: {:?}", notes(rig)));
    let numbers: Vec<i64> = line[prefix.len()..]
        .split_whitespace()
        .map(|part| part.parse().unwrap())
        .collect();
    [numbers[0], numbers[1], numbers[2], numbers[3]]
}

fn point_value(value: i64) -> f64 {
    f64::from(i32::try_from(value).expect("fixture window coordinates fit in i32"))
}

/// The map-mode bar (milestone 9, slice 12a) at 2 points a pixel, where `bar` is its top-left corner: the bar is 55 UI pixels wide (5
/// padding, three buttons of 13 with 3 between, 5 padding) and 19 tall, so 110 by 38 points. Its buttons are 13 by 15 pixels, the first
/// at the bar's `x + 5 P`, the three a button and 3 pixels apart, all at the bar's `y + 2 P`.
fn assert_mode_bar_at(rig: &Rig, bar: [i64; 2]) {
    const P: i64 = 2;
    for (index, key) in ["layers", "stockpile", "yield", "elevation", "fertility"]
        .iter()
        .enumerate()
    {
        let index = i64::try_from(index).unwrap();
        assert_eq!(
            bar_button(rig, key),
            [
                bar[0] + (5 + index * 16) * P,
                bar[1] + 2 * P,
                13 * P,
                15 * P
            ],
            "{key}"
        );
    }
}

fn press_bar(rig: &mut Rig, key: &str) {
    let rect = bar_button(rig, key);
    let point = (
        point_value(rect[0]) + point_value(rect[2]) / 2.0,
        point_value(rect[1]) + point_value(rect[3]) / 2.0,
    );
    rig.feed(&[
        PointerEvent::Down(points(point.0, point.1)),
        PointerEvent::Up(points(point.0, point.1)),
    ]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
}

fn ledger_origin(rig: &Rig) -> (f64, f64) {
    let line = notes(rig)
        .into_iter()
        .rev()
        .find(|line| line.starts_with("ledger_origin "))
        .expect("the ledger content origin");
    let mut values = line["ledger_origin ".len()..].split_whitespace();
    (
        values.next().unwrap().parse().unwrap(),
        values.next().unwrap().parse().unwrap(),
    )
}

fn click_ledger_row(rig: &mut Rig, row: usize, width: u32, height: u32) {
    const P: f64 = 2.0;
    let (x, y) = ledger_origin(rig);
    let row = f64::from(u32::try_from(row).expect("fixture rows fit in u32"));
    let point = (x + 20.0, y + (row - 0.5) * 13.0 * P);
    let key = rig
        .key_at(point.0, point.1)
        .expect("a published ledger row hit");
    assert!(key.contains("_row_"), "{key}");
    rig.feed(&[
        PointerEvent::Down(points(point.0, point.1)),
        PointerEvent::Up(points(point.0, point.1)),
    ]);
    rig.deliver_fixture_frame_at(width, height, 2);
}

/// As `click_ledger_row`, at `offset` points from the ledger's left edge.
fn click_ledger_row_at(rig: &mut Rig, row: usize, offset: f64, width: u32, height: u32) {
    const P: f64 = 2.0;
    let (x, y) = ledger_origin(rig);
    let row = f64::from(u32::try_from(row).expect("fixture rows fit in u32"));
    let point = (x + offset, y + (row - 0.5) * 13.0 * P);
    rig.feed(&[
        PointerEvent::Down(points(point.0, point.1)),
        PointerEvent::Up(points(point.0, point.1)),
    ]);
    rig.deliver_fixture_frame_at(width, height, 2);
}

mod cards;
pub(crate) mod character_pop;
pub(crate) mod character_relations;
pub(crate) mod characters;
mod contracts;
mod culture_window;
mod go_to;
mod ledger;
mod market_table;
mod mode_bar;
mod panel_layout_refresh;
mod place_names;
mod rows;
mod scale_limits;
mod selectors_tabs;
mod tooltips;

#[test]
fn the_location_tab_offers_a_graph_icon_after_each_figure_that_has_a_graph() {
    let mut rig = rig(&[r"
local loc = require('lib.location')
local ui = require('lib.ui')
local place = VIEWS[1].cards
local calls = {}
loc.set_graph_handler(function(subject, graph) calls[#calls + 1] = subject.kind .. ':' .. subject.id .. ' ' .. graph end)
local function clicks(width)
  calls = {}
  local rows = loc.rows(loc.lines('location', place, width * ui.P), width * ui.P)
  local spots = 0
  for _, row in ipairs(rows) do
    if type(row) == 'table' then
      for _, spot in ipairs(row.hotspots or {}) do
        spots = spots + 1
        assert(spot.icon == 'graph' and type(spot.x) == 'number', 'an icon with a place')
        spot.on_click()
      end
    end
  end
  return spots, rows
end
local expected = {}
for _, entry in ipairs({'people', 'people', 'people', 'births_deaths', 'births_deaths', 'food_year'}) do
  expected[#expected + 1] = 'place:' .. place.id .. ' ' .. entry
end
for _, price in ipairs(place.prices) do expected[#expected + 1] = 'place:' .. place.id .. ' price:' .. price.good end
-- Wide, the figures pair up; narrow, they stack: the same icons open the same graphs either way.
for _, width in ipairs({300, 133}) do
  local spots = clicks(width)
  assert(spots == #expected, 'icons at ' .. width .. ': ' .. spots .. ' of ' .. #expected)
  assert(table.concat(calls, '|') == table.concat(expected, '|'), table.concat(calls, '|'))
end
-- No handler, no icons.
loc.set_graph_handler(nil)
local _, plain = clicks(300)
for _, row in ipairs(plain) do assert(type(row) ~= 'table' or row.hotspots == nil, 'no icons without a handler') end
"]);
    rig.opened();
}

#[test]
fn location_sections_reflow_capacity_figures_and_people() {
    let mut rig = rig(&[r#"
local loc = require('lib.location')
local ui = require('lib.ui')
local place = VIEWS[1].cards
place.workers, place.dependents, place.sustainability_pm = 247, 165, 740
place.footprint_m2, place.prepared_m2, place.max_buildable_m2 = 41200000, 96000000, 96000000
place.storage_used_l, place.storage_capacity_l = 1644000000, 3840000000
local rows = loc.rows(loc.lines('location', place, 133 * ui.P), 133 * ui.P)
local found = {}
for _, row in ipairs(rows) do
  if type(row) == 'table' then
    local joined = ""
    for _, cell in ipairs(row.cells) do found[cell.text] = true; joined = joined .. cell.text end
    found[joined] = true
  end
end
for _, expected in ipairs({'people', 'housing', 'land and storage', 'weather', 'market',
  '41200000/96000000 m²', '1644000000/', '3840000000 L'}) do
  assert(found[expected], 'missing row ' .. expected)
end
local function check_rows(items, width)
  for _, row in ipairs(items) do
    if type(row) == 'table' then
      for _, cell in ipairs(row.cells) do
        local w = font.layout(cell.text, cell.font or "standard").width
        local left = cell.align == 'right' and cell.x - w or cell.x
        assert(left >= 0 and left + w <= width, 'cell outside row: ' .. cell.text)
      end
    end
  end
end
check_rows(rows, 133)
local function joined(row)
  local parts = {}
  for _, cell in ipairs(row.cells) do parts[#parts + 1] = cell.text end
  return table.concat(parts)
end
local function row_of(items, label)
  for index, row in ipairs(items) do
    if type(row) == 'table' and row.cells[1] and row.cells[1].text == label then return index end
  end
  error('missing row ' .. label)
end
local births, deaths = 0, 0
for _, pop in ipairs(place.pops) do births, deaths = births + pop.births, deaths + pop.deaths end
for index, expected in ipairs({'412 people', '247 workers', '165 dependents', births .. ' births', deaths .. ' deaths'}) do
  assert(joined(rows[index + 1]) == expected and #rows[index + 1].cells == 2, 'people row order ' .. expected)
end
assert(joined(rows[7]) == 'food for the year' and rows[7].bar == nil, 'narrow food label avoids overlapping its readout')
assert(joined(rows[8]) == '0.74' and rows[8].bar.mode == 'year', 'narrow food bar and readout sit cleanly on the next row')
assert(joined(rows[9]) == 'housing', 'housing follows the food bar')
local land = row_of(rows, 'building land')
assert(#rows[land].cells == 1 and rows[land].bar == nil, 'land label is alone')
assert(joined(rows[land + 1]) == '41200000/96000000 m²' and rows[land + 1].bar == nil, 'land figure is alone')
assert(#rows[land + 2].cells == 0 and rows[land + 2].bar.mode == 'capacity', 'land bar is third')
local storage = row_of(rows, 'storage')
assert(storage == land + 3, 'storage follows the land figure')
assert(joined(rows[storage + 1]) == '1644000000/' and joined(rows[storage + 2]) == '3840000000 L', 'storage splits after slash')
assert(#rows[storage + 3].cells == 0 and rows[storage + 3].bar.mode == 'capacity', 'storage bar follows both parts')
assert(row_of(rows, 'market') > storage + 3, 'market follows the complete figure')
local function ordinary_land(value)
  place.footprint_m2 = value
  return loc.rows(loc.lines('location', place, 202 * ui.P), 202 * ui.P)
end
place.prepared_m2, place.max_buildable_m2 = 96000, 96000
local ordinary = ordinary_land(41200)
assert(joined(ordinary[2]) == '412 people247 workers' and #ordinary[2].cells == 4, 'first people pair has two columns')
assert(joined(ordinary[3]) == '165 dependents' .. births .. ' births' and #ordinary[3].cells == 4, 'second people pair has two columns')
assert(joined(ordinary[4]) == deaths .. ' deaths' and #ordinary[4].cells == 2, 'last people figure')
assert(joined(ordinary[5]) == 'food for the year0.74' and ordinary[5].bar.mode == 'year', 'food follows people')
local ordinary_index = row_of(ordinary, 'building land')
assert(joined(ordinary[ordinary_index]) == 'building land41200/96000 m²' and ordinary[ordinary_index].bar ~= nil,
  'ordinary land figure fits in one row')
place.prepared_m2, place.max_buildable_m2 = 96000000, 96000000
local large = ordinary_land(41200000)
local large_index = row_of(large, 'building land')
assert(joined(large[large_index]) == 'building land41200000/96000000 m²' and large[large_index].bar == nil,
  'large ordinary figure shares the label row')
assert(#large[large_index + 1].cells == 0 and large[large_index + 1].bar.mode == 'capacity', 'large ordinary figure bar is second row')
assert(row_of(large, 'storage') == large_index + 2, 'storage follows the two-row figure')
place.basic_housing_occupants, place.basic_housing_capacity = 0, 0
place.makeshift_housing_occupants, place.makeshift_housing_capacity = 1, 0
local wider = loc.rows(loc.lines('location', place, 202 * ui.P), 202 * ui.P)
local empty, full = false, false
for _, row in ipairs(wider) do
  if type(row) == 'table' and row.bar and row.bar.mode == 'capacity' then
    empty = empty or row.bar.value == 0
    full = full or row.bar.value == 1
  end
end
assert(empty and full, 'zero capacity bars')
check_rows(wider, 202)
"#]);
    rig.opened();
}

#[test]
fn building_detail_uses_the_delivered_event_revision_for_stock_colours() {
    let mut rig = rig(&[
        r"local farm = VIEWS[1].cards.buildings[1]
farm.stock = {{good = 'honey', amount = 10, charged_ml = 3500, outside = false},
  {good = 'peat', amount = 1, charged_ml = 0, outside = true}}
farm.store_capacity_ml = 10000; farm.made = {{good = 'honey', amount = 12}}
colour_watch = true
panel_detail = require('lib.location_detail').new{view = {width = 1800, height = 900}, top = function() return 0 end,
  open_character = function() end, on_go = function() end}
panel_detail:open('building', 'cards', 'Cards', 1, 1, 1, 0)
local header = panel_detail.stack.items[1]
local cattle = header.tooltip(1, 35)
assert(cattle ~= nil and cattle.title == 'cattle', 'herd icon opens its glossary')
local method = panel_detail.stack.items[2].tooltip(1, 12)
assert(method ~= nil and method.title == 'mixed farming', 'method icon opens its glossary')
local stock = panel_detail.stack.items[4]
assert(stock.tooltip(1, 15) ~= nil, 'storage total keeps its tooltip')
local good_hit = stock.hits[2]
local good_tip = stock.tooltip(good_hit.x + 1, good_hit.y + 1)
assert(good_tip and good_tip.title == 'honey', 'good icon opens its glossary, not the store tooltip')
local name_tip = stock.tooltip(good_hit.x + 13, good_hit.y + 1)
assert(name_tip and name_tip.title == 'honey', 'good name opens its glossary')
note('before_revision')",
        "panel_detail:refresh(1, 2, 0); note('blighted_revision')",
        "panel_detail:refresh(1, 1, 0); note('unblighted_revision')",
    ]);
    rig.opened();
    rig.opened();
    rig.opened();
    let captured = notes(&rig);
    assert!(
        captured.iter().any(|line| line.contains("honey blight")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line.contains("#b7a23c=10")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line.contains("3.5 / 10 L")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line.contains("35%")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line.contains("outside")),
        "{captured:?}"
    );
}

#[test]
fn detail_binds_the_original_pop_slot_refreshes_and_closes_on_world_change() {
    let mut rig = rig(&[
        r"VIEWS[1].cards.pops[1].stock = {{good = 'oats', amount = 11, charged_ml = 1000, outside = false}}
VIEWS[1].cards.pops[2].stock = {{good = 'honey', amount = 27, charged_ml = 3500, outside = false}}
VIEWS[1].cards.pops[2].room_ml = 10000
local members_calls = {}
game.pop_members = function(place, slot, revision)
  note('members ' .. place .. ' ' .. slot .. ' ' .. revision)
  return {}
end
colour_watch = true
panel_detail = require('lib.location_detail').new{view = {width = 1800, height = 900}, top = function() return 0 end,
  open_character = function() end, on_go = function() end}
panel_detail:open('pop', 'cards', 'Cards', 2, 1, 1, 0)
note('pop_open ' .. tostring(panel_detail:is_open()))",
        "panel_detail:refresh(2, 2, 0); note('pop_refreshed ' .. tostring(panel_detail:is_open()))",
        "panel_detail:refresh(2, 2, 1); note('pop_new_world ' .. tostring(panel_detail:is_open()))",
    ]);
    for _ in 0..3 {
        rig.opened();
    }
    let captured = notes(&rig);
    assert!(
        captured.iter().any(|line| line == "members cards 1 1"),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line == "members cards 1 2"),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line.contains("#5fb35a=27")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line == "pop_new_world false"),
        "{captured:?}"
    );
}

#[test]
fn roof_status_counts_people_without_shelter() {
    let mut rig = rig(&[r"
local pop = VIEWS[1].cards.pops[1]
pop.basic_housing, pop.makeshift_housing = 0, 0
time(1, 1); select_place('cards', 'Cards'); tabs_by_title.Cards:select('pops', true)
local card = card_object.items[1]
local status, part = card.tooltip(21 + font.layout(pop.kind).width, 5)
assert(part == 'status_roof', 'homeless people show the shelter warning')
assert(status[1]:match('Makeshift shelter or none'), 'the tooltip names the missing shelter')
"]);
    rig.opened();
}

/// A value as the Lua source that makes it.
fn lua_source(value: &ConfigValue) -> String {
    match value {
        ConfigValue::Table(fields) => {
            let fields: Vec<String> = fields
                .iter()
                .map(|(name, value)| format!("[{name:?}]={}", lua_source(value)))
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        ConfigValue::Array(values) => {
            let values: Vec<String> = values.iter().map(lua_source).collect();
            format!("{{{}}}", values.join(","))
        }
        ConfigValue::String(value) => format!("{value:?}"),
        ConfigValue::Integer(value) => value.to_string(),
        ConfigValue::Float(value) => format!("{value:e}"),
        ConfigValue::Bool(value) => value.to_string(),
    }
}

/// What the tooltip says of two places past 64 bits, from the figures the game sends it (CK-641): the amounts are in the
/// proportions of the coverage shown with them.
fn past_64_bits_checks() -> String {
    let [stores, burns] = crate::game::view::tests::places_past_64_bits()
        .map(|place| lua_source(&crate::game_api::place_table(&place)));
    format!(
        r"
local food_lib = require('lib.food')
local function said(data)
  local out = {{}}
  for _, line in ipairs(food_lib.year_tooltip(data)) do out[#out + 1] = tip_text(line) end
  return table.concat(out, '\n')
end
local stores, burns = {stores}, {burns}
for _, data in ipairs({{food_lib.place_data(stores), stores.pops[1].food_energy}}) do
  local text = said(data)
  local headline = tonumber(text:match('Estimate now: ([%d.]+) of need'))
  local held = tonumber(text:match('In stores: %S+ kcal %(([%d.]+) of need'))
  assert(headline > 1e13 and math.abs(held / headline - 1) < 1e-12, 'stores account for the headline: ' .. text)
end
local text = said(food_lib.place_data(burns))
assert(text:find('Last supper: 0.70 of need', 1, true) and text:find('(20000000000000.00M/day)', 1, true), text)
assert(text:find('In stores: 0 kcal (0.00 of need', 1, true) and text:find('In all: 0 kcal (0.00 of need)', 1, true), text)
assert(text:find('(100%)', 1, true) and not text:find('could not be counted', 1, true), text)
note('past_64_bits_ok')
"
    )
}

const DEMO_MAIN_CHECKS: &str = r"
local pop = VIEWS[1].cards.pops[1]
pop.food_energy = {sustainability_pm=500, eaten_kcal=800, burn_kcal=1000, need_kcal=365000, protein_pm=120,
  nutrients_pm={250, 1000, 1000, 1000, 1000}, cold_pm=200, adult_weight_pm=800,
  necessity_parts_pm={900, 1000, 700, 1000}, necessity_weights_pm={500, 100, 150, 250},
  nicety_parts_pm={400, 600}, year={}}
for month=1,12 do pop.food_energy.year[month] = {year=768, month=month, score_pm=month*100} end
pop.demography = {
  stages = {
    {stage='infant', men=2, women=3, men_weight=1000000, women_weight=1000000},
    {stage='child', men=5, women=6, men_weight=990000, women_weight=980000},
    {stage='adult', men=12, women=15, men_weight=960000, women_weight=950000},
    {stage='disabled', men=1, women=2, men_weight=900000, women_weight=900000},
    {stage='elder', men=3, women=4, men_weight=940000, women_weight=930000},
  }, employed_men=8, employed_women=9, free_men=3, free_women=4,
  clothing_pm=800, clothing_tenths=1000, clothing_days=15, fuel_days=30,
  diseases={{id='measles', sick=2, immune=8, introduction_ppm=500000, work_penalty_pm=600}},
  current={birth_men=1, birth_women=2, still_men=0, still_women=1, mothers_lost=0,
    deaths={{cause='measles', men=1, women=0}}},
  months={{label='0768-09', birth_men=2, birth_women=1, still_men=0, still_women=1, mothers_lost=1,
    deaths={{cause='measles', men=1, women=1}}}},
}
time(1, 1); select_place('cards', 'Cards'); tabs_by_title.Cards:select('pops', true)
local card = card_object.items[1]
local age, part = card.tooltip(10, 27)
note('demo_card ' .. card.height .. ' ' .. part .. ' ' .. table.concat(age, ';'))
local status, status_part = card.tooltip(21 + font.layout(pop.kind).width, 5)
note('demo_status ' .. status_part .. ' ' .. status[1])
local function tip_text(line)
  if type(line) == 'string' then return line end
  local out = {}
  for _, sp in ipairs(line) do out[#out + 1] = type(sp) == 'string' and sp or sp.text end
  return table.concat(out)
end
local needs, needs_part = card.tooltip(40, 36)
note('demo_needs ' .. needs_part .. ' ' .. tip_text(needs[1]))
panel_detail = require('lib.location_detail').new{view={width=1800,height=900}, top=function() return 0 end,
  open_character=function() end, on_go=function() end}
panel_detail:open('pop', 'cards', 'Cards', 1, 1, 1, 0)
note('demo_first ' .. panel_detail.tabs.selected .. ' ' .. #panel_detail.stack.items)
panel_detail.tabs:select('people', true)
local item = panel_detail.stack.items[1]
local width = panel_detail.window.content_width // require('lib.ui').P - require('lib.scrollbar').RESERVE // require('lib.ui').P
local middle = width // 2
local tip = item.tooltip(middle - 23, 41)
note('demo_people ' .. panel_detail.tabs.selected .. ' ' .. table.concat(tip or {}, '|'))
local chart = panel_detail.stack.items[2]
local month = chart.tooltip(math.floor(11 * width / 12), 20)
note('demo_month ' .. table.concat(month or {}, '|'))
pop.demography.clothing_pm = 331
panel_detail.tabs:select('health', true)
pop.demography.clothing_pm = 800
local eating = panel_detail.stack.items[1].tooltip(5, 14)
note('demo_eating ' .. tip_text(eating[1]))
local disease = panel_detail.stack.items[2].tooltip(5, 14)
note('demo_health ' .. panel_detail.tabs.selected .. ' ' .. table.concat(disease or {}, '|'))
local clothing = panel_detail.stack.items[1].tooltip(5, 48)
assert(table.concat(clothing, '|'):find('annual coverage') and not table.concat(clothing, '|'):find('days'))
assert(clothing[3] == 'cold exposure factor 2.34', clothing[3])
panel_detail.tabs:select('goods', true)
local goods = panel_detail.stack.items[1]
for _, y in ipairs({30, 47}) do
  local tip = table.concat(goods.tooltip(5, y), '|')
  assert(tip:find('annual coverage') and not tip:find('days'), tip)
end
note('demo_goods ' .. panel_detail.tabs.selected)
";

const FOOD_YEAR_BAR_UI_CHECKS: &str = r"
local food_lib = require('lib.food')
local theme = require('lib.theme')
local ui = require('lib.ui')
local function tip_text(line)
  if type(line) == 'string' then return line end
  local out = {}
  for _, span in ipairs(line) do out[#out + 1] = type(span) == 'string' and span or span.text end
  return table.concat(out)
end
local pop = VIEWS[1].cards.pops[1]
local forecast = food_lib.year_tooltip(pop.food_energy)
assert(forecast.title == 'food for the year', 'food tooltip title')
assert(tip_text(forecast[1]) == 'Last supper: 0.50 of need · shortage', 'headline status')
assert(tip_text(forecast[2]):find('no prior month yet', 1, true), 'no prior month line')
assert(tip_text(forecast[3]):find('Need to the leanest day:', 1, true), 'need line')
assert(tip_text(forecast[4]):find('Last meal: 800 / 1.0k kcal (80%)', 1, true), 'last meal pct')
-- 12 measured columns on full, partial (4-month), and empty projections with identical column widths.
local axis_w, col_w = food_lib.chart_metrics()
assert(#forecast == 10 and #forecast[5] == 13 and forecast[5][1].width == axis_w and forecast[5][2].width == col_w,
  'full chart has measured axis plus 12 equal-width columns')
local partial_tip = food_lib.year_tooltip({
  sustainability_pm = 800,
  year = {{year = 768, month = 11, score_pm = 900}, {year = 768, month = 12, score_pm = 700}},
})
assert(#partial_tip == 8 and #partial_tip[3] == 13 and partial_tip[7][4].text == '--' and partial_tip[7][13].width == col_w,
  'partial projection still pads to 12 aligned columns')
-- Option A segments: cyan gain, rust loss, rounded-hundredth consistency (996 vs 994 -> +0.01), center-tick visibility (1020 vs 1000).
local bw, dx, dw, dc = food_lib.delta_segments(1140, 1020, 100)
assert(bw == 51 and dx == 51 and dw == 6 and dc == 'term', 'gain cap uses cyan term')
local bw2, dx2, dw2, dc2 = food_lib.delta_segments(780, 920, 100)
assert(bw2 == 39 and dx2 == 39 and dw2 == 7 and dc2 == 'ink_red', 'loss tail uses rust ink_red')
local bw3, dx3, dw3, dc3 = food_lib.delta_segments(1000, nil, 100)
assert(bw3 == 50 and dx3 == 0 and dw3 == 0 and dc3 == nil, 'no prior month draws only base')
local bwt, dxt, dwt, dct = food_lib.delta_segments(1020, 1000, 100)
assert(dwt == 2 and dxt == 49 and bwt == 49 and dct == 'term', '1-px gain at center tick expands so a cyan pixel stays visible')
local bwlt, dxlt, dwlt, dclt = food_lib.delta_segments(1000, 1020, 100)
assert(dwlt == 2 and dxlt == 50 and bwlt == 50 and dclt == 'ink_red', '1-px loss at center tick expands so a rust pixel stays visible')
-- Single rounding convention across main readout, previous value, tooltip, delta, and bar (including 1125/1124 and 1126/1125).
local m1, d1, c1 = food_lib.readout(1140, 1020)
assert(m1 == '1.14' and d1 == '+0.12' and c1 == 'term', 'gain readout')
local m2, d2, c2 = food_lib.readout(780, 920)
assert(m2 == '0.78' and d2 == '-0.14' and c2 == 'over_limit', 'loss readout')
local m3, d3, c3 = food_lib.readout(996, 994)
assert(m3 == '1.00' and d3 == '+0.01' and c3 == 'term', 'rounded hundredths agree with delta')
local m4, d4, c4 = food_lib.readout(1000, 998)
assert(m4 == '1.00' and d4 == '0.00' and c4 == 'dim', 'equal rounded hundredths format as neutral 0.00')
local m5, d5, c5 = food_lib.readout(1125, 1124)
assert(m5 == '1.13' and food_lib.label(1124) == '1.12' and d5 == '+0.01' and c5 == 'term', '1125 vs 1124 agrees across endpoints and delta')
local m6, d6, c6 = food_lib.readout(1126, 1125)
assert(m6 == '1.13' and food_lib.label(1125) == '1.13' and d6 == '0.00' and c6 == 'dim', '1126 vs 1125 agrees across endpoints and delta')
-- Right-edge loss visibility (1994 vs 2000 reserves final pixel) and off-scale both>=2000 behavior.
local bwr, dxr, dwr, dcr = food_lib.delta_segments(1994, 2000, 100)
assert(bwr == 99 and dxr == 99 and dwr == 1 and dcr == 'ink_red', 'right-edge loss reserves final pixel')
local bwo, dxo, dwo, dco = food_lib.delta_segments(2100, 2250, 100)
assert(bwo == 100 and dxo == 0 and dwo == 0 and dco == nil, 'off-scale both>=2000 keeps bar full without delta segment')
-- Overflow-safe Lua 5.4 display arithmetic (including math.maxinteger / 1) & opening/first-closed seeded pop labels.
local huge_tip = food_lib.year_tooltip({
  sustainability_pm = 1000, burn_kcal = 30000000000000000, eaten_kcal = 30000000000000000,
  need_kcal = math.maxinteger, held_kcal = 30000000000000000, expected_in_kcal = 100, expected_out_kcal = 50,
  last_month_in_kcal = 5000, last_month_out_kcal = 1000, month_closed = false, month_includes_seed = true,
  month_date = {year = 768, month = 10},
})
assert(not tip_text(huge_tip[3]):find('-', 1, true), 'a large need does not wrap negative')
local huge_blob = {}
for _, ln in ipairs(huge_tip) do huge_blob[#huge_blob + 1] = tip_text(ln) end
assert(table.concat(huge_blob, '\n'):find('Month in progress (Oct 768, includes opening seed)', 1, true), 'unclosed pop month warns opening seed')
local maxint_tip = food_lib.year_tooltip({
  sustainability_pm = 1000, burn_kcal = 1, eaten_kcal = 1, need_kcal = 365, held_kcal = math.maxinteger,
  last_month_in_kcal = 100, last_month_out_kcal = 0, month_closed = true, month_includes_seed = true,
  month_date = {year = 768, month = 10},
})
local maxint_blob = {}
for _, ln in ipairs(maxint_tip) do maxint_blob[#maxint_blob + 1] = tip_text(ln) end
local maxint_str = table.concat(maxint_blob, '\n')
assert(maxint_str:find('In stores:', 1, true) and maxint_str:find('days)', 1, true), 'math.maxinteger held_kcal formats without %d error')
assert(maxint_str:find('Last closed month (Oct 768, includes opening seed)', 1, true), 'first completed pop month preserves opening seed warning')
local second_closed_tip = food_lib.year_tooltip({
  sustainability_pm = 1000, burn_kcal = 500, eaten_kcal = 500,
  last_month_in_kcal = 15000, last_month_out_kcal = 1000, month_closed = true, month_includes_seed = false,
  month_date = {year = 768, month = 11},
})
local second_blob = {}
for _, ln in ipairs(second_closed_tip) do second_blob[#second_blob + 1] = tip_text(ln) end
local second_str = table.concat(second_blob, '\n')
assert(second_str:find('Last closed month (Nov 768): Receipts +15.0k · Payouts -1.0k (net +14.0k)', 1, true) and not second_str:find('includes opening seed', 1, true),
  'second completed pop month drops opening seed warning')
-- Location tab: standard width signed delta with plain=true, plus narrow-width non-overlap for graphs=false, graphs=true, and 10.00.
local loc_lib = require('lib.location')
local place_card = VIEWS[1].cards
place_card.sustainability_pm = 1140
place_card.food_summary = {
  meal_recorded = true, burn_kcal = 1100, eaten_kcal = 1100, held_kcal = 280400,
  inbound_kcal = 15200, expected_in_kcal = 198000, expected_out_kcal = 36000,
  need_kcal = 401500, produced_kcal = 61400, used_kcal = 11200, lost_kcal = 2000,
  month_closed = true, month_date = {year = 768, month = 10},
  previous_sustainability_pm = 1020, previous_month = {year = 768, month = 10},
}
local function find_food_rows(rows)
  local found = {}
  for idx, r in ipairs(rows) do
    if type(r) == 'table' and r.cells[1] and r.cells[1].text == 'food for the year' then
      found[#found + 1] = r
      if r.bar == nil and type(rows[idx + 1]) == 'table' then found[#found + 1] = rows[idx + 1] end
      break
    end
  end
  return found
end
local function assert_no_row_overlap(row, width_px)
  local spans = {}
  for _, cell in ipairs(row.cells) do
    local w = font.layout(cell.text, cell.font or 'standard').width
    local l = cell.align == 'right' and cell.x - w or cell.x
    assert(l >= 0 and l + w <= width_px, 'cell out of bounds: ' .. cell.text)
    spans[#spans + 1] = {l, l + w}
  end
  for _, h in ipairs(row.hotspots or {}) do spans[#spans + 1] = {h.x - 1, h.x + 12} end
  if row.bar then spans[#spans + 1] = {row.bar.x, row.bar.x + row.bar.width} end
  table.sort(spans, function(a, b) return a[1] < b[1] end)
  for i = 2, #spans do
    assert(spans[i - 1][2] <= spans[i][1], 'row overlap: ' .. spans[i - 1][2] .. ' > ' .. spans[i][1])
  end
end
local place_rows = loc_lib.rows(loc_lib.lines('location', place_card, 294 * ui.P), 294 * ui.P)
local std = find_food_rows(place_rows)
assert(#std == 1 and #std[1].cells == 3 and std[1].cells[3].text == '+0.12' and std[1].cells[3].plain == true, 'standard width shows plain-tinted signed delta')
assert(std[1].bar.delta_width > 0 and std[1].bar.delta_colour == theme.colour('term'), 'location bar carries cyan gain quad')
assert_no_row_overlap(std[1], 294)
-- Narrow 133px without graphs (single row, zero overlap), with graphs (2 rows, zero overlap), and with 10.00 (2 rows, zero overlap).
loc_lib.set_graph_handler(nil)
local n1 = find_food_rows(loc_lib.rows(loc_lib.lines('location', place_card, 133 * ui.P), 133 * ui.P))
assert(#n1 == 1 and #n1[1].cells == 2 and n1[1].cells[2].text == '1.14', 'narrow without graphs stays 1 row')
assert_no_row_overlap(n1[1], 133)
loc_lib.set_graph_handler(function() end)
local n2 = find_food_rows(loc_lib.rows(loc_lib.lines('location', place_card, 133 * ui.P), 133 * ui.P))
assert(#n2 == 2 and n2[1].bar == nil and n2[2].bar.mode == 'year', 'narrow with graph hotspot splits cleanly to 2 rows')
assert_no_row_overlap(n2[1], 133); assert_no_row_overlap(n2[2], 133)
place_card.sustainability_pm = 10000
local n3 = find_food_rows(loc_lib.rows(loc_lib.lines('location', place_card, 133 * ui.P), 133 * ui.P))
assert(#n3 == 2 and n3[2].bar.mode == 'year', 'narrow 10.00 splits cleanly to 2 rows')
assert_no_row_overlap(n3[1], 133); assert_no_row_overlap(n3[2], 133)
loc_lib.set_graph_handler(nil)
place_card.sustainability_pm = 1140
local place_tip = food_lib.year_tooltip(food_lib.place_data(place_card))
local place_joined = {}
for _, ln in ipairs(place_tip) do place_joined[#place_joined + 1] = tip_text(ln) end
local place_blob = table.concat(place_joined, '\n')
assert(place_blob:find('vs. Oct 768: +0.12 (from 1.02)', 1, true), 'place tooltip MoM')
assert(place_blob:find('In stores: 280.4k kcal', 1, true), 'place tooltip held stores')
assert(place_blob:find('Expected by then: +162.0k kcal', 1, true), 'place tooltip expected flow')
assert(place_blob:find('Cargo home by then: 15.2k kcal', 1, true), 'place tooltip inbound')
assert(place_blob:find('Last meal: 1.1k / 1.1k kcal (100%)', 1, true), 'place tooltip last meal')
assert(place_blob:find('Last closed month (Oct 768): +61.4k prod · -11.2k used · -2.0k lost', 1, true), 'place tooltip monthly balance labels used not eaten')
-- Each state the last supper and the count can be in (CK-641): what is said, line by line, above the month balance.
do
  local function said(changes)
    local data = {
      sustainability_pm = 1140, meal_recorded = true, no_meal_reason = false, burn_kcal = 1000, meal_burn_kcal = 1100,
      eaten_kcal = 1100, supper_at = {year = 768, month = 10, day = 31, hour = 18}, need_kcal = 365000,
      counted_at = {year = 768, month = 11, day = 1, hour = 13}, live_failed = false, coverage_now_pm = 821,
      held_kcal = 100000, inbound_kcal = 0, expected_in_kcal = 236000, expected_out_kcal = 36000,
      net_expected_kcal = 200000, shortfall_kcal = 0,
    }
    for key, value in pairs(changes) do data[key] = value end
    local out = {}
    for _, line in ipairs(food_lib.year_tooltip(data)) do
      local text = tip_text(line)
      if text:find('2.0 |', 1, true) then break end
      out[#out + 1] = text
    end
    return table.concat(out, '\n')
  end
  local function check(name, changes, lines)
    local got, wanted = said(changes), table.concat(lines, '\n')
    assert(got == wanted, name .. ': ' .. got)
  end
  local no_month = 'Month-over-month: — (no prior month yet)'
  local need, counted = 'Need to the leanest day: 365.0k kcal (1.0k/day, 365 days)', 'Counted 1 Nov 768 · 13:00'
  local stores = 'In stores: 100.0k kcal (0.27 of need · 100 days)'
  local net, transit = 'Expected by then: +200.0k kcal (+236.0k in / -36.0k out)', 'Cargo home by then: 0 kcal (0.00 of need)'
  local in_all = 'In all: 300.0k kcal (0.82 of need)'
  local uncounted = 'Current stores could not be counted.'
  check('recorded', {}, {'Last supper, 31 Oct: 1.14 of need · sufficient', no_month, need, counted, stores, net, transit,
    in_all, 'Last meal: 1.1k / 1.1k kcal (100%)'})
  for reason, meal in pairs({opening = 'no meal yet', not_recorded = 'none recorded at the last supper'}) do
    check(reason, {sustainability_pm = 821, meal_recorded = false, no_meal_reason = reason, supper_at = false, eaten_kcal = 0,
      meal_burn_kcal = 0}, {'Estimate now: 0.82 of need · caution', no_month, need, counted, stores, net, transit, in_all,
      'Last meal: ' .. meal})
  end
  check('nobody home', {sustainability_pm = false, meal_recorded = false, no_meal_reason = 'nobody_home'}, {'Nobody is at home to feed.'})
  local failed = {live_failed = true, coverage_now_pm = false, need_kcal = false, held_kcal = false, inbound_kcal = false,
    expected_in_kcal = false, expected_out_kcal = false, net_expected_kcal = false, shortfall_kcal = false}
  check('failed count', failed, {'Last supper, 31 Oct: 1.14 of need · sufficient', no_month, uncounted,
    'Last meal: 1.1k / 1.1k kcal (100%)'})
  failed.sustainability_pm, failed.meal_recorded, failed.no_meal_reason = false, false, 'not_recorded'
  check('failed count, no supper', failed, {uncounted})
  -- Two households, one owing a year's food and one holding it: the shortfall line makes the amounts add up to the half year.
  local two = {kind = 'place', burn_kcal = 2000, need_kcal = 730000, held_kcal = 365000, expected_in_kcal = 0, expected_out_kcal = 365000, net_expected_kcal = -365000,
    shortfall_kcal = 365000, coverage_now_pm = 500}
  assert(said(two):find('In stores: 365.0k kcal (0.50 of need · 183 days)\nExpected by then: -365.0k kcal (+0 in / -365.0k out)\n'
    .. 'Cargo home by then: 0 kcal (0.00 of need)\nShortfall counted as zero: +365.0k kcal (0.50 of need)\nIn all: 365.0k kcal (0.50 of need)\n', 1, true), said(two))
end
local pending = food_lib.year_tooltip({})
assert(pending[1] == 'No food coverage recorded yet.' and #pending == 7 and pending[4][1].text == '1.0 |' and #pending[4] == 13, 'empty food tooltip shows framed 12-column grid')
-- Pop Goods tab: inspect actual drawn quads and glyph tints for loss (-0.14 in over_limit, not green digits!) and Day-1 nil (track + tick + em-dash).
local orig_create_quad = render.create_quad
local orig_set_tint = render.set_tint
local orig_set_position = render.set_position
local captured_quads = {}
local quad_by_id = {}
render.create_quad = function(args)
  local id = orig_create_quad(args)
  local entry = {texture = args.texture, x = args.x, y = args.y, width = args.width, height = args.height, tint = args.tint}
  captured_quads[#captured_quads + 1] = entry
  quad_by_id[id] = entry
  return id
end
render.set_tint = function(id, tint)
  if quad_by_id[id] then quad_by_id[id].tint = tint end
  return orig_set_tint(id, tint)
end
render.set_position = function(id, x, y)
  if quad_by_id[id] then quad_by_id[id].x = x; quad_by_id[id].y = y end
  return orig_set_position(id, x, y)
end
local saved_food = pop.food_energy
pop.food_energy = {sustainability_pm = 780, previous_sustainability_pm = 920, previous_month = {year = 768, month = 10}, burn_kcal = 520, eaten_kcal = 420, meal_recorded = true}
panel_detail.tabs:select('item', true)
captured_quads = {}; quad_by_id = {}
panel_detail.tabs:select('goods', true)
local saw_track, saw_amber, saw_rust, saw_tick, saw_red_digit = false, false, false, false, false
local saw_green_delta_digit = false
local track_r, base_r, delta_r, tick_r
local small_four = ui.texture('ui/font/small/U+0034.png')
local small_emdash = ui.texture('ui/font/small/U+2014.png')
local std_two = ui.texture('ui/font/glyphs/U+0032.png')
local std_plus = ui.texture('ui/font/glyphs/U+002B.png')
for _, q in ipairs(captured_quads) do
  if q.y < 24 * ui.P then
    if q.texture == ui.texture('ui/theme/white.png') and q.height == 3 * ui.P then
      if q.tint == theme.colour('track') then saw_track = true; track_r = q end
      if q.tint == theme.colour('lock') then saw_amber = true; base_r = q end
      if q.tint == theme.colour('ink_red') then saw_rust = true; delta_r = q end
    elseif q.texture == ui.texture('ui/theme/white.png') and q.height == 7 * ui.P and q.tint == theme.colour('text') then
      saw_tick = true; tick_r = q
    elseif q.texture == small_four then
      if q.tint == theme.colour('over_limit') then saw_red_digit = true end
      if q.tint == theme.colour('number') then saw_green_delta_digit = true end
    end
  end
end
assert(saw_track and saw_amber and saw_rust and saw_tick, 'pop goods draws track, amber base, rust loss tail, and center tick')
assert(base_r.x == track_r.x and delta_r.x == base_r.x + base_r.width and delta_r.x + delta_r.width <= track_r.x + track_r.width,
  'pop goods base and rust loss tail sit contiguously inside track')
assert(tick_r.x >= track_r.x and tick_r.x < track_r.x + track_r.width, 'pop goods tick sits on track')
assert(saw_red_digit and not saw_green_delta_digit,
  'pop goods negative delta digits keep red over_limit tint instead of green: red=' .. tostring(saw_red_digit) .. ' green=' .. tostring(saw_green_delta_digit))
local goods_tip = panel_detail.stack.items[1].tooltip(5, 14)
assert(goods_tip and goods_tip.title == 'food for the year' and tip_text(goods_tip[2]):find('-0.14', 1, true), 'pop goods hover shows loss tooltip')
pop.food_energy = {sustainability_pm = 900, meal_recorded = false, burn_kcal = 2200, eaten_kcal = 0}
panel_detail.tabs:select('health', true)
local health_pre_tip = panel_detail.stack.items[1].tooltip(5, 16)
assert(health_pre_tip and tip_text(health_pre_tip[1]) == 'Last meal: no meal yet; daily need 2200 kcal',
  'health eating tooltip distinguishes unrecorded opening meal from realized burn')
-- The other two states without a recorded supper, and no rationing sign from an estimate however low it is.
do
  local draw, drawn = require('lib.draw'), {}
  local orig_text = draw.text
  draw.text = function(result, group, x, y, text, ...)
    if type(text) == 'string' then drawn[text] = true end
    return orig_text(result, group, x, y, text, ...)
  end
  local function health(food)
    pop.food_energy, drawn = food, {}
    panel_detail.tabs:select('item', true)
    panel_detail.tabs:select('health', true)
    tabs_by_title.Cards:select('location', true)
    tabs_by_title.Cards:select('pops', true)
    local status, part = card_object.items[1].tooltip(21 + font.layout(pop.kind).width, 5)
    return tip_text(panel_detail.stack.items[1].tooltip(5, 16)[1]), drawn.rationing == true, part == 'status_bowl_empty' and status[1]
  end
  for _, case in ipairs({
    {'not_recorded', 'Last meal: none recorded at the last supper; daily need 2200 kcal', false},
    {'nobody_home', 'Last meal: nobody at home to feed', false},
    {'opening', 'Last meal: no meal yet; daily need 2200 kcal', false},
    {false, 'Last meal: 0 / 2200 kcal (0%)', 'Rationing: food for the year 0.33'},
  }) do
    local line, rationing, bowl = health({sustainability_pm = 333, meal_recorded = case[1] == false, no_meal_reason = case[1],
      burn_kcal = 2200, eaten_kcal = 0})
    assert(line == case[2], 'health eating line: ' .. line)
    assert(rationing == (case[3] ~= false) and bowl == case[3], tostring(case[1]) .. ' rationing signs: ' .. tostring(bowl))
  end
  draw.text = orig_text
end
pop.food_energy = {sustainability_pm = false, meal_recorded = false, burn_kcal = 0}
panel_detail.tabs:select('item', true)
captured_quads = {}; quad_by_id = {}
panel_detail.tabs:select('goods', true)
local nil_track, nil_tick, nil_emdash = false, false, false
for _, q in ipairs(captured_quads) do
  if q.y < 24 * ui.P then
    if q.texture == ui.texture('ui/theme/white.png') and q.height == 3 * ui.P and q.tint == theme.colour('track') then nil_track = true end
    if q.texture == ui.texture('ui/theme/white.png') and q.height == 7 * ui.P and q.tint == theme.colour('text') then nil_tick = true end
    if q.texture == small_emdash then nil_emdash = true end
  end
end
assert(nil_track and nil_tick and nil_emdash, 'pop goods draws track, tick, and real U+2014 em-dash when nil')
-- Location panel rendered glyphs: plain=true delta (+0.12) draws sign and digits in cyan term, not green number.
captured_quads = {}; quad_by_id = {}
tabs_by_title.Cards:select('location', true)
local loc_cyan_two, loc_cyan_plus, loc_green_plus = false, false, false
for _, q in ipairs(captured_quads) do
  if q.texture == std_two and q.tint == theme.colour('term') then loc_cyan_two = true end
  if q.texture == std_plus and q.tint == theme.colour('term') then loc_cyan_plus = true end
  if q.texture == std_plus and q.tint == theme.colour('number') then loc_green_plus = true end
end
assert(loc_cyan_two and loc_cyan_plus and not loc_green_plus, 'location panel delta keeps cyan tint across sign and digits')
render.create_quad = orig_create_quad
render.set_tint = orig_set_tint
render.set_position = orig_set_position
pop.food_energy = saved_food
note('food_year_bar_checks_ok')
";

const FOOD_KCAL_VIEW_CHECKS: &str = r"
-- C4 + T2 + H2 comprehensive checks:
local theme = require('lib.theme')
local ui = require('lib.ui')
local food_lib = require('lib.food')
-- Shared half-up rounding consistency (1125/1124 and 1126/1125).
local m5, d5, c5 = food_lib.readout(1125, 1124)
assert(m5 == '1.13' and food_lib.label(1124) == '1.12' and d5 == '+0.01' and c5 == 'term', '1125 vs 1124 readout')
local m6, d6, c6 = food_lib.readout(1126, 1125)
assert(m6 == '1.13' and food_lib.label(1125) == '1.13' and d6 == '0.00' and c6 == 'dim', '1126 vs 1125 readout')
-- T2 post-noon aligned table (necessities & niceties): Overall + last noon + measured rows.
assert(needs.title == 'necessities' and tip_text(needs[1]):find('Overall: 100%', 1, true) and tip_text(needs[1]):find('(last noon at home 90%)', 1, true), 'T2 post-noon summary: ' .. tip_text(needs[1]))
assert(#needs == 6 and needs[2][1].text == 'part' and needs[2][2].align == 'right' and needs[2][3].align == 'right', 'T2 header columns')
assert(needs[3][1].width == needs[2][1].width and needs[3][2].width == needs[2][2].width and needs[3][3].width == needs[2][3].width, 'T2 equal column widths')
assert(needs[3][1].text == 'food' and needs[3][2].text == '90%' and needs[3][2].colour == theme.colour('number') and needs[3][3].text == '50%', 'T2 food row')
local cw_card = card_object.width // ui.P
local third_w = math.max(3, (cw_card - 45) // 3)
local post_nic, post_npart = card.tooltip(36 + third_w, 38)
assert(post_npart == 'niceties' and tip_text(post_nic[1]) == 'Overall: 62% (last noon at home 50%)', 'T2 post-noon niceties: ' .. tip_text(post_nic[1]))
assert(post_nic[3][2].text == '40%' and post_nic[3][2].colour == theme.colour('over_limit'), 'T2 post-noon niceties food red')
assert(post_nic[4][2].text == '60%' and post_nic[4][2].colour == theme.colour('lock'), 'T2 post-noon niceties other goods amber')
-- T2 Day 1 opening (needs_recorded = false, meal_recorded = false): shows starting level, em-dash, and Updates after first noon.
local saved_fe = pop.food_energy
pop.food_energy = {
  sustainability_pm = 780, previous_sustainability_pm = 920,
  needs_recorded = false, no_needs_reason = 'opening', meal_recorded = false, no_meal_reason = 'opening',
  burn_kcal = 2200, eaten_kcal = 0, protein_pm = 0,
  nutrients_pm = {220, 350, 410, 450, 320},
  nutrient_thresholds_pm = {300, 400, 500, 500, 400},
  necessity_parts_pm = {0, 0, 0, 0}, necessity_weights_pm = {500, 100, 150, 250},
  nicety_parts_pm = {0, 0},
}
local d1_nec, d1_part = card.tooltip(40, 36)
assert(d1_part == 'necessities' and tip_text(d1_nec[1]):find('(starting level)', 1, true), 'T2 Day-1 necessities starting level')
assert(d1_nec[3][2].text == '—' and d1_nec[3][2].colour == theme.colour('dim') and d1_nec[3][3].text == '50%', 'T2 Day-1 em-dash')
assert(tip_text(d1_nec[7]) == 'Updates after first noon.', 'T2 Day-1 footer')
local d1_nic, d1_npart = card.tooltip(36 + third_w, 38)
assert(d1_npart == 'niceties' and tip_text(d1_nic[1]):find('(starting level)', 1, true) and d1_nic[3][2].text == '—' and tip_text(d1_nic[5]) == 'Updates after first noon.', 'T2 Day-1 niceties')
local lux_tip, lux_part = card.tooltip(36 + 2 * third_w, 38)
assert(lux_part == 'luxuries' and lux_tip.title == 'luxuries' and tip_text(lux_tip[1]):find('Overall: 8%', 1, true), 'T2 luxuries tooltip')
-- Between first noon and first supper (needs_recorded = true, meal_recorded = false):
-- T2 shows realized noon breakdown while H2 still reports no meal yet.
pop.food_energy.needs_recorded = true
pop.food_energy.necessity_parts_pm = {1000, 1000, 700, 800}
local noon_nec = card.tooltip(40, 36)
assert(tip_text(noon_nec[1]):find('(last noon at home 90%)', 1, true) and noon_nec[3][2].text == '100%' and #noon_nec == 6,
  'T2 shows realized breakdown right after first noon before supper')
-- H2 Day 1 / pre-supper (meal_recorded = false) with all 5 nutrient shortage mortality/effect labels.
panel_detail.tabs:select('health', true)
local h_d1 = panel_detail.stack.items[1].tooltip(5, 14)
assert(tip_text(h_d1[1]) == 'Last meal: no meal yet; daily need 2200 kcal', 'H2 Day-1 last meal: ' .. tip_text(h_d1[1]))
assert(tip_text(h_d1[2]) == 'protein: — (no meal yet)', 'H2 Day-1 protein: ' .. tip_text(h_d1[2]))
assert(tip_text(h_d1[3]) == 'vitamin C: 22% — scurvy & infection deaths' and h_d1[3][2].colour == theme.colour('over_limit'), 'H2 scurvy effect')
assert(tip_text(h_d1[4]) == 'vitamin A: 35% — death from infection' and h_d1[4][2].colour == theme.colour('over_limit'), 'H2 vit A mortality effect')
assert(tip_text(h_d1[5]) == 'iron: 41% — anaemia (work & birth)' and h_d1[5][2].colour == theme.colour('over_limit'), 'H2 anaemia effect')
assert(tip_text(h_d1[6]) == 'iodine: 45% — stillbirth & disability' and h_d1[6][2].colour == theme.colour('over_limit'), 'H2 iodine effect')
assert(tip_text(h_d1[7]) == 'vitamin D & calcium: 32% — rickets & infection deaths' and h_d1[7][2].colour == theme.colour('over_limit'), 'H2 rickets effect')
-- Later in a campaign the reasons differ, and nothing may speak of an opening (CK-642 §2.1).
pop.food_energy.needs_recorded, pop.food_energy.no_needs_reason = false, 'not_recorded'
for _, at in ipairs({{40, 36, 'necessities', 7}, {36 + third_w, 38, 'niceties', 5}}) do
  local tip, part = card.tooltip(at[1], at[2])
  assert(part == at[3] and tip_text(tip[1]):match('^Overall: %d+%%$') and tip[3][2].text == '—', at[3] .. ' not recorded')
  assert(tip_text(tip[at[4]]) == 'Nothing above zero recorded at noon yet.', at[3] .. ' not-recorded footer')
end
for reason, line in pairs({not_recorded = 'none recorded at the last supper; daily need 2200 kcal', nobody_home = 'nobody at home to feed'}) do
  pop.food_energy.no_meal_reason = reason
  panel_detail.tabs:select('goods', true)
  panel_detail.tabs:select('health', true)
  local tip = panel_detail.stack.items[1].tooltip(5, 14)
  assert(tip_text(tip[1]) == 'Last meal: ' .. line and tip_text(tip[2]) == 'protein: —', 'H2 ' .. reason .. ': ' .. tip_text(tip[1]))
end
pop.food_energy.no_meal_reason = nil
pop.food_energy.meal_recorded = true
pop.food_energy.eaten_kcal = 1820
pop.food_energy.protein_pm = 110
pop.food_energy.nutrients_pm = {220, 780, 410, 880, 640}
panel_detail.tabs:select('goods', true)
panel_detail.tabs:select('health', true)
local h_post = panel_detail.stack.items[1].tooltip(5, 14)
assert(tip_text(h_post[1]) == 'Last meal: 1820 / 2200 kcal (83%)' and h_post[1][2].colour == theme.colour('lock'), 'H2 post-noon amber meal')
assert(tip_text(h_post[2]) == 'protein: 11% of energy', 'H2 post-noon protein')
assert(tip_text(h_post[4]) == 'vitamin A: 78%' and h_post[4][2].colour == theme.colour('number'), 'H2 sufficient vitamin A green')
-- H2 exact half-up rounding, large-integer overflow safety, pre-supper/recorded gorging suppression, and eating bar fill.
-- Keep sustainability >= 900 during gorging checks so at most 3 higher-severity icons appear and slot 4 is free for bowl_full.
pop.food_energy.sustainability_pm = 1000
local draw_lib = require('lib.draw')
local function inspect_health_and_gorging(meal_rec, eaten_v, burn_v)
  pop.food_energy.meal_recorded = meal_rec
  pop.food_energy.eaten_kcal = eaten_v
  pop.food_energy.burn_kcal = burn_v
  panel_detail.tabs:select('goods', true)
  panel_detail.tabs:select('health', true)
  local ht = panel_detail.stack.items[1].tooltip(5, 14)
  -- Measure rendered eating bar fill width in UI pixels.
  local bar_fill_px = 0
  local save_cq = render.create_quad
  render.create_quad = function(args)
    local id = save_cq(args)
    if args.x == 65 * ui.P and args.y == 17 * ui.P and args.height == 3 * ui.P and args.tint == theme.colour('number') then
      bar_fill_px = args.width // ui.P
    end
    return id
  end
  local h1_view = panel_detail.stack.items[1].draw(render.create_group(), 0, 0, width * ui.P)
  render.create_quad = save_cq
  h1_view:destroy()
  -- Check Health conditions list for 'gorging'.
  local health_gorging = false
  local save_dt = draw_lib.text
  draw_lib.text = function(res, grp, x, y, content, col, fn, align)
    if content == 'gorging' then health_gorging = true end
    return save_dt(res, grp, x, y, content, col, fn, align)
  end
  local h4_view = panel_detail.stack.items[4].draw(render.create_group(), 0, 0, width * ui.P)
  draw_lib.text = save_dt
  h4_view:destroy()
  -- Rebuild Pop card and check status icons for 'status_bowl_full'.
  tabs_by_title.Cards:select('location', true)
  tabs_by_title.Cards:select('pops', true)
  card = card_object.items[1]
  local card_gorging = false
  local base_sx = 21 + font.layout(pop.kind).width
  for i = 0, 3 do
    local _, spart = card.tooltip(base_sx + i * 10, 5)
    if spart == 'status_bowl_full' then card_gorging = true end
  end
  return ht, bar_fill_px, health_gorging, card_gorging
end
local eating_w = width - 65
local function check_h2_meal(eaten_v, burn_v, want_line, want_col, want_fill, want_gorging, msg)
  local ht, fill_px, h_gorg, c_gorg = inspect_health_and_gorging(true, eaten_v, burn_v)
  assert(tip_text(ht[1]) == want_line and ht[1][2].colour == theme.colour(want_col),
    msg .. ': got ' .. tip_text(ht[1]))
  -- The food-for-the-year tooltip shows the same meal with the same percentage and colour.
  if burn_v > 0 then
    local meal
    for _, line in ipairs(food_lib.year_tooltip(pop.food_energy)) do
      if tip_text(line):find('Last meal: ', 1, true) then meal = line end
    end
    assert(tip_text(meal):match('%b()$') == tip_text(ht[1]):match('%b()$') and meal[2].colour == ht[1][2].colour,
      msg .. ': the year tooltip says ' .. tip_text(meal))
  end
  assert(fill_px == want_fill, msg .. ': bar fill got ' .. fill_px .. ' want ' .. want_fill)
  assert(h_gorg == want_gorging and c_gorg == want_gorging,
    msg .. ': gorging mismatch health=' .. tostring(h_gorg) .. ' card=' .. tostring(c_gorg))
end
-- Pre-supper fallback when burn == 0, and large-burn pre-supper suppresses gorging & bar fill.
local ht_z, fill_z, hg_z, cg_z = inspect_health_and_gorging(false, 0, 0)
assert(tip_text(ht_z[1]) == 'Last meal: no meal yet' and fill_z == 0 and not hg_z and not cg_z,
  'H2 pre-supper zero burn omits daily need and suppresses gorging/bar')
local ht_big0, fill_big0, hg_big0, cg_big0 = inspect_health_and_gorging(false, 0, 100000000000000000)
assert(tip_text(ht_big0[1]) == 'Last meal: no meal yet; daily need 100000000000000000 kcal' and fill_big0 == 0 and not hg_big0 and not cg_big0,
  'H2 pre-supper huge burn suppresses gorging indicator and bar fill')
local ht_sup, fill_sup, hg_sup, cg_sup = inspect_health_and_gorging(false, 5000, 2000)
assert(tip_text(ht_sup[1]) == 'Last meal: no meal yet; daily need 2000 kcal' and fill_sup == 0 and not hg_sup and not cg_sup,
  'H2 meal_recorded=false suppresses gorging and bar even with nonzero eaten')
-- Recorded meals: half-percent rounding, zero-eaten, large-integer overflow, gorging boundary, float fallback.
check_h2_meal(1490000000000596, 2000000000000800, 'Last meal: 1490000000000596 / 2000000000000800 kcal (75%)', 'lock',
  food_lib.eating_bar_fill(1490000000000596, 2000000000000800, eating_w, true), false, 'exact 74.5% rounds half-up to 75% amber')
check_h2_meal(1490000000000595, 2000000000000800, 'Last meal: 1490000000000595 / 2000000000000800 kcal (74%)', 'over_limit',
  food_lib.eating_bar_fill(1490000000000595, 2000000000000800, eating_w, true), false, 'just below 74.5% stays 74% red')
check_h2_meal(1890000000000756, 2000000000000800, 'Last meal: 1890000000000756 / 2000000000000800 kcal (95%)', 'number',
  food_lib.eating_bar_fill(1890000000000756, 2000000000000800, eating_w, true), false, 'exact 94.5% rounds half-up to 95% green')
check_h2_meal(1890000000000755, 2000000000000800, 'Last meal: 1890000000000755 / 2000000000000800 kcal (94%)', 'lock',
  food_lib.eating_bar_fill(1890000000000755, 2000000000000800, eating_w, true), false, 'just below 94.5% stays 94% amber')
check_h2_meal(74499999999999999, 100000000000000000, 'Last meal: 74499999999999999 / 100000000000000000 kcal (74%)', 'over_limit',
  food_lib.eating_bar_fill(74499999999999999, 100000000000000000, eating_w, true), false, 'below 74.5% by less than a float can tell')
check_h2_meal(94499999999999999, 100000000000000000, 'Last meal: 94499999999999999 / 100000000000000000 kcal (94%)', 'lock',
  food_lib.eating_bar_fill(94499999999999999, 100000000000000000, eating_w, true), false, 'below 94.5% by less than a float can tell')
check_h2_meal(1e19, 1e19, 'Last meal: 10000000000000000000 / 10000000000000000000 kcal (100%)', 'number', eating_w // 2, false, 'past the integers')
check_h2_meal(0, 2000, 'Last meal: 0 / 2000 kcal (0%)', 'over_limit', 0, false, 'zero eaten shows 0% red and 0px bar')
check_h2_meal(100000000000000000, 200000000000000000, 'Last meal: 100000000000000000 / 200000000000000000 kcal (50%)', 'over_limit',
  eating_w // 4, false, 'huge 50% meal avoids overflow in pct, bar fill, and gorging')
check_h2_meal(100000000000000000, 100000000000000000, 'Last meal: 100000000000000000 / 100000000000000000 kcal (100%)', 'number',
  eating_w // 2, false, 'huge 100% meal avoids overflow in pct, bar fill, and gorging')
check_h2_meal(math.maxinteger, math.maxinteger, 'Last meal: 9223372036854775807 / 9223372036854775807 kcal (100%)', 'number',
  eating_w // 2, false, 'math.maxinteger ratio stays exact 100%, half bar, not gorging')
check_h2_meal(110000000000000000, 100000000000000000, 'Last meal: 110000000000000000 / 100000000000000000 kcal (110%)', 'number',
  (eating_w * 11) // 20, false, 'exact 110% threshold is not gorging')
check_h2_meal(110000000000000001, 100000000000000000, 'Last meal: 110000000000000001 / 100000000000000000 kcal (110%)', 'number',
  (eating_w * 11) // 20, true, '1 kcal over 110% threshold triggers gorging on both card and health')
check_h2_meal(0, 1000, 'Last meal: 0 / 1000 kcal (0%)', 'over_limit', 0, false, 'nothing eaten')
check_h2_meal(2000, 1000, 'Last meal: 2000 / 1000 kcal (200%)', 'number', eating_w, true, 'the most a supper asks for')
check_h2_meal(math.maxinteger, 1, 'Last meal: 9223372036854775807 / 1 kcal (>999%)', 'number', eating_w, true, 'beyond any supper')
-- An older table with food eaten and no burn: no percentage, no fill, no sign, no division.
check_h2_meal(500, 0, 'Last meal: 500 / 0 kcal', 'dim', 0, false, 'zero burn')
assert(food_lib.meal_pct(500, 0) == nil and food_lib.meal_pct(9994, 1000) == 999 and food_lib.meal_pct(9995, 1000) == 1000,
  'the percentage is exact to 999')
pop.food_energy.sustainability_pm = 780
-- C4 Pop card Row 5 rendered glyph tints & widths: 294px cyan gain, 202px amber+red & red score, 135px narrow, 105px omitted.
local orig_cq, orig_sp, orig_st = render.create_quad, render.set_position, render.set_tint
local c4_quads, c4_by_id = {}, {}
render.create_quad = function(args)
  local id = orig_cq(args)
  local e = {texture = args.texture, x = args.x, y = args.y, width = args.width, tint = args.tint}
  c4_quads[#c4_quads + 1] = e
  c4_by_id[id] = e
  return id
end
render.set_position = function(id, x, y)
  if c4_by_id[id] then c4_by_id[id].x = x; c4_by_id[id].y = y end
  return orig_sp(id, x, y)
end
render.set_tint = function(id, tint)
  if c4_by_id[id] then c4_by_id[id].tint = tint end
  return orig_st(id, tint)
end
local std_seven = ui.texture('ui/font/glyphs/U+0037.png')
local std_four = ui.texture('ui/font/glyphs/U+0034.png')
local std_plus = ui.texture('ui/font/glyphs/U+002B.png')
local std_minus = ui.texture('ui/font/glyphs/U+002D.png')
-- 1) 202px standard: amber 0.78 + red -0.14 (no green auto-recolor).
local c4_view = card.draw(render.create_group(), 0, 0, 202 * ui.P)
local saw_amber_7, saw_red_minus, saw_green_7 = false, false, false
for _, q in ipairs(c4_quads) do
  if q.y >= 44 * ui.P then
    if q.texture == std_seven and q.tint == theme.colour('lock') then saw_amber_7 = true end
    if q.texture == std_seven and q.tint == theme.colour('number') then saw_green_7 = true end
    if q.texture == std_minus and q.tint == theme.colour('over_limit') then saw_red_minus = true end
  end
end
assert(saw_amber_7 and saw_red_minus and not saw_green_7, 'C4 pop card preserves amber score and red delta tints without green auto-recolor')
c4_view:destroy()
local f_tip, f_part = card.tooltip(190, 49)
assert(f_part == 'food_for_year' and f_tip.title == 'food for the year', 'C4 pop card Row 5 food hover dispatches food_for_year')
-- 2) 294px wide: green 1.14 + cyan +0.12.
pop.food_energy.sustainability_pm = 1140
pop.food_energy.previous_sustainability_pm = 1020
c4_quads, c4_by_id = {}, {}
local w_view = card.draw(render.create_group(), 0, 0, 294 * ui.P)
local saw_green_4, saw_cyan_plus = false, false
for _, q in ipairs(c4_quads) do
  if q.y >= 44 * ui.P then
    if q.texture == std_four and q.tint == theme.colour('number') then saw_green_4 = true end
    if q.texture == std_plus and q.tint == theme.colour('term') then saw_cyan_plus = true end
  end
end
assert(saw_green_4 and saw_cyan_plus, 'C4 wide 294px card draws green score and cyan positive delta')
w_view:destroy()
local wf_tip, wf_part = card.tooltip(280, 49)
assert(wf_part == 'food_for_year' and wf_tip.title == 'food for the year', 'C4 wide card hover dispatches food_for_year')
-- 3) 202px red score (420 < 600).
pop.food_energy.sustainability_pm = 420
pop.food_energy.previous_sustainability_pm = nil
c4_quads, c4_by_id = {}, {}
local r_view = card.draw(render.create_group(), 0, 0, 202 * ui.P)
local saw_red_4 = false
for _, q in ipairs(c4_quads) do
  if q.y >= 44 * ui.P and q.texture == std_four and q.tint == theme.colour('over_limit') then saw_red_4 = true end
end
assert(saw_red_4, 'C4 red shortage score uses over_limit tint')
r_view:destroy()
-- 4) 135px narrow card: non-vacuous amber check strictly right of mood.
pop.food_energy.sustainability_pm = 780
pop.food_energy.previous_sustainability_pm = 920
c4_quads, c4_by_id = {}, {}
local n_view = card.draw(render.create_group(), 0, 0, 135 * ui.P)
local saw_narrow_amber, narrow_food_x = false, 999999
for _, q in ipairs(c4_quads) do
  if q.y >= 44 * ui.P and q.tint == theme.colour('lock') then
    saw_narrow_amber = true
    narrow_food_x = math.min(narrow_food_x, q.x)
  end
end
local mood_end_px = (82 + font.layout('+12').width) * ui.P
assert(saw_narrow_amber and narrow_food_x >= mood_end_px + 4 * ui.P, 'C4 narrow card draws amber food glyphs strictly right of mood')
n_view:destroy()
local nf_tip, nf_part = card.tooltip(126, 49)
assert(nf_part == 'food_for_year' and nf_tip.title == 'food for the year', 'C4 narrow card still opens food tooltip cleanly')
-- 5) 105px ultra-narrow card: omits food readout cleanly (zero overlap, no food_for_year hover).
c4_quads, c4_by_id = {}, {}
local u_view = card.draw(render.create_group(), 0, 0, 105 * ui.P)
render.create_quad, render.set_position, render.set_tint = orig_cq, orig_sp, orig_st
local saw_omitted_amber = false
for _, q in ipairs(c4_quads) do
  if q.y >= 44 * ui.P and q.tint == theme.colour('lock') then saw_omitted_amber = true end
end
assert(not saw_omitted_amber, 'C4 ultra-narrow card omits food readout instead of overlapping mood')
u_view:destroy()
local _, uf_part = card.tooltip(98, 49)
assert(uf_part ~= 'food_for_year', 'C4 ultra-narrow card does not expose omitted food hit region')
pop.food_energy = saved_fe
note('food_kcal_view_checks_ok')
";

#[test]
fn demographic_card_and_tabs_show_cells_health_and_monthly_history() {
    let combined = format!(
        "{DEMO_MAIN_CHECKS}\ndo\n{FOOD_KCAL_VIEW_CHECKS}end\ndo\n{FOOD_YEAR_BAR_UI_CHECKS}end\ndo\n{}end\n",
        past_64_bits_checks()
    );
    let mut rig = rig(&[&combined]);
    rig.opened();
    let captured = notes(&rig);
    for expected in [
        "demo_card 61 ages men  |  age  |  women;| 2 infant 3 |;|| 5 child 6 |||;|||||| 12 adult 15 ||||||||; 1 disabled 2 |;| 3 elder 4 ||",
        "demo_status status_bowl_empty Rationing: food for the year 0.50",
        "demo_needs necessities Overall: 100% (last noon at home 90%)",
        "demo_eating Last meal: 800 / 1000 kcal (80%)",
        "food_kcal_view_checks_ok",
        "demo_first item 4",
        "demo_people people adult men 12",
        "demo_month 0768-09|births: 2 men, 1 women|stillbirths: 0 men, 1 women|mothers lost: 1|measles: 2",
        "demo_health health cases 2|deaths this month 1|immune 8|work penalty 60%|introduction 50%",
        "demo_goods goods",
        "food_year_bar_checks_ok",
        "past_64_bits_ok",
    ] {
        assert!(
            captured.iter().any(|line| line == expected),
            "{expected}: {captured:?}"
        );
    }
}

#[test]
fn narrow_building_detail_wraps_herds_and_keeps_method_targets_inside() {
    let mut rig = rig(&[r"local farm = VIEWS[1].cards.buildings[1]
farm.kind = 'demesne'
farm.methods = {{id = 'coastal_subsistence', levels = 15}}
farm.herds = {{species='cattle', head=16, maximum=24}, {species='pigs', head=10, maximum=16},
  {species='sheep', head=9, maximum=14}, {species='horses', head=4, maximum=6}}
panel_detail = require('lib.location_detail').new{view = {width = 360, height = 700}, top = function() return 0 end,
  open_character = function() end, on_go = function() end}
panel_detail:open('building', 'cards', 'Cards', 1, 1, 1, 0)
local stack = panel_detail.stack
local width = stack.row_w // require('lib.ui').P
local header, methods = stack.items[1], stack.items[2]
local horse, max_y = nil, 0
for _, hit in ipairs(header.hits) do
  assert(hit.x >= 0 and hit.x + hit.width <= width, 'herd hit inside the panel')
  if hit.content and hit.content.title == 'horses' then horse = hit end
  max_y = math.max(max_y, hit.y)
end
assert(horse ~= nil and horse.y > 34, 'horses wrapped to another row')
assert(methods.height >= 33, 'method level wrapped below its name')
assert(methods.tooltip(1, 12) ~= nil, 'method icon target remains reachable')
note('narrow_detail_ok')"]);
    rig.opened();
    assert!(notes(&rig).iter().any(|line| line == "narrow_detail_ok"));
}

#[test]
fn zero_capacity_omits_empty_stock_and_shows_outside_and_overflow_stock() {
    let mut rig = rig(&[
        r"local farm = VIEWS[1].cards.buildings[1]
farm.store_capacity_ml = 0; farm.stock = {}; farm.made = {}
colour_watch = true
panel_detail = require('lib.location_detail').new{view = {width = 1800, height = 900}, top = function() return 0 end,
  open_character = function() end, on_go = function() end}
panel_detail:open('building', 'cards', 'Cards', 1, 1, 1, 0)
assert(#panel_detail.stack.items == 3, 'empty zero-capacity stock omitted')
farm.stock = {{good = 'peat', amount = 1, charged_ml = 0, outside = true}}
panel_detail:refresh(1, 1, 0)
assert(#panel_detail.stack.items == 4, 'outside stock shown')
note('outside_done')",
        r"VIEWS[1].cards.buildings[1].stock = {{good = 'honey', amount = 10, charged_ml = 3500, outside = false}}
panel_detail:refresh(1, 1, 0); note('overflow_done')",
    ]);
    rig.opened();
    rig.opened();
    let captured = notes(&rig);
    assert!(
        captured.iter().any(|line| line.contains("0 / 0 L")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line.contains("outside")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line.contains("#f66155=3.5")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line.contains('—')),
        "{captured:?}"
    );
}

#[test]
fn standalone_pop_portraits_open_a_character_and_keep_an_overflow_chip() {
    let mut rig = rig(&[r"game.pop_members = function()
  local people = {}
  for i = 1, 20 do people[i] = {id=i, name='Person ' .. i, epithet='', house='', role='worker'} end
  return people
end
panel_detail = require('lib.location_detail').new{view = {width = 1800, height = 900}, top = function() return 0 end,
  open_character = function(id, world) note('portrait_open ' .. id .. ' ' .. world) end, on_go = function() end}
panel_detail:open('pop', 'cards', 'Cards', 1, 1, 1, 0)
local portraits = panel_detail.stack.items[4]
local first, chip
for _, hit in ipairs(portraits.hits) do
  if hit.part == 'portrait' and first == nil then first = hit end
  if hit.part == 'chip' then chip = hit end
end
assert(first and first.open, 'the first portrait is not selected and remains clickable')
assert(chip and chip.content.title:find('more'), 'overflow chip lists remaining members')
first.open(); require('lib.pointer').dispatch({})"]);
    rig.opened();
    assert!(notes(&rig).iter().any(|line| line == "portrait_open 1 0"));
}

#[test]
fn blighted_long_stock_name_keeps_the_mark_and_hit_inside_a_narrow_panel() {
    let mut rig = rig(&[r"local good = 'an_extraordinarily_long_good_name'
game.blights = function() return {good} end
local farm = VIEWS[1].cards.buildings[1]
farm.stock = {{good=good, amount=3, charged_ml=3000, outside=false}}; farm.store_capacity_ml = 10000
ellipsis_watch = true; colour_watch = true
panel_detail = require('lib.location_detail').new{view = {width = 360, height = 700}, top = function() return 0 end,
  open_character = function() end, on_go = function() end}
panel_detail:open('building', 'cards', 'Cards', 1, 1, 1, 0)
local stock = panel_detail.stack.items[4]
local width = panel_detail.stack.row_w // require('lib.ui').P
for _, hit in ipairs(stock.hits) do assert(hit.x + hit.width <= width, 'stock target remains inside the panel') end
note('narrow_stock_ok')"]);
    rig.opened();
    let recorded = notes(&rig);
    assert!(
        recorded.iter().any(|line| line.contains("… blight")),
        "{recorded:?}"
    );
    assert!(recorded.iter().any(|line| line == "ellipsis_glyph_ok"));
    assert!(recorded.iter().any(|line| line == "narrow_stock_ok"));
}

#[test]
fn standalone_pop_shows_zero_capacity_stock_in_each_case() {
    let mut rig = rig(&[
        r"local pop = VIEWS[1].cards.pops[1]
pop.room_ml = 0; pop.stock = {}; colour_watch = true
panel_detail = require('lib.location_detail').new{view = {width = 1800, height = 900}, top = function() return 0 end,
  open_character = function() end, on_go = function() end}
panel_detail:open('pop', 'cards', 'Cards', 1, 1, 1, 0)
assert(#panel_detail.stack.items == 4, 'empty zero-room pop has no stock section')
pop.stock = {{good='peat', amount=1, charged_ml=0, outside=true}}
panel_detail:refresh(1, 1, 0)
assert(#panel_detail.stack.items == 5, 'outside stock is shown')",
        r"VIEWS[1].cards.pops[1].stock = {{good='honey', amount=10, charged_ml=3500, outside=false}}
panel_detail:refresh(1, 1, 0); note('charged_pop_done')",
    ]);
    rig.opened();
    rig.opened();
    let recorded = notes(&rig);
    assert!(
        recorded.iter().any(|line| line.contains("0 / 0 L")),
        "{recorded:?}"
    );
    assert!(
        recorded.iter().any(|line| line.contains("outside")),
        "{recorded:?}"
    );
    assert!(
        recorded.iter().any(|line| line.contains("#f66155=3.5")),
        "{recorded:?}"
    );
    assert!(
        recorded.iter().any(|line| line.contains('—')),
        "{recorded:?}"
    );
}

#[test]
fn pop_detail_lists_hourly_vehicles_and_jobs_and_opens_a_vehicle() {
    let mut rig = rig(&[r"
game.pop_trade = function(place, slot, world)
  assert(place == 'cards' and slot == 0 and world == '0')
  return {vehicles={{number='7',kind='hand_cart',free=true,expedition=false,carrier=false,load_g=0,load_ml=0,
    capacity_g=150000,capacity_ml=500000,crew=0,full_crew=1,pace_pm=false}},
    jobs={{label='building ox_cart',state='gathering',hours_left=false,lacks={{id='hardwood',amount=2}}},
      {label='trip to elsewhere',state='outbound',hours_left=false,lacks={}}}}
end
colour_watch = true
panel_detail = require('lib.location_detail').new{view = {width = 1800, height = 900}, top = function() return 0 end,
  open_character = function() end, on_go = function() end,
  open_vehicle = function(vehicle, place, index, world) note('vehicle_open ' .. vehicle.number .. ' ' .. place .. ' ' .. index .. ' ' .. world) end}
panel_detail:open('pop', 'cards', 'Cards', 1, 1, 1, 0)
local items = panel_detail.stack.items
local card = items[#items - 1]
assert(card.on_click, 'vehicle card is clickable')
card.on_click(); require('lib.pointer').dispatch({})
note('pop_trade_ok')
"]);
    rig.opened();
    let captured = notes(&rig);
    assert!(
        captured
            .iter()
            .any(|line| line == "vehicle_open 7 cards 1 0"),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line == "pop_trade_ok"),
        "{captured:?}"
    );
    assert!(
        captured
            .iter()
            .any(|line| line.contains("building ox cart")),
        "{captured:?}"
    );
    assert!(
        captured
            .iter()
            .any(|line| line.contains("trip to elsewhere")),
        "{captured:?}"
    );
}

#[test]
fn vehicle_return_does_not_rebind_a_changed_pop() {
    let mut rig = rig(&[r"
game.pop_members = function() return {} end
panel_detail = require('lib.location_detail').new{view = {width = 1800, height = 900}, top = function() return 0 end,
  open_character = function() end, on_go = function() end}
panel_detail:open('pop', 'cards', 'Cards', 1, 1, 1, 0)
local original = panel_detail.item_kind
panel_detail:close()
VIEWS[1].cards.pops[1].kind = 'replacement'
assert(not panel_detail:return_to_pop('cards', 1, original, 1, 1, 0), 'a different pop is not rebound')
assert(not panel_detail:is_open())
VIEWS[1].cards.pops[1].kind = original
assert(panel_detail:return_to_pop('cards', 1, original, 1, 1, 0), 'the same pop returns')
"]);
    rig.opened();
}
