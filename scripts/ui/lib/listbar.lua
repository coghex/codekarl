-- The list bar (CK-295, UI polish item 2, slice L2; docs/ui-design.md): two small buttons under a list, the filter and the sort, and the
-- two pickers they open. A bar belongs to one open window and takes the bottom 19 UI pixels of its content area; it does not know the
-- list widget. The caller gives it the list's rows (`bar:view(rows)`) and shows the rows it returns.
--
--   local bar = listbar.new{
--     window = window,                                                     -- an open window; its kind gives the colours
--     sorts = {{key = "name", label = "name", first = "ascending"}, ...},  -- "ascending" or "descending"
--     groups = {{key = "kind", label = "kind", fixed = {"a", "b"}}, ...},  -- the filter's groups, in order; `fixed` (optional) lists values
--                                                                          -- the picker always shows, first and in this order, whether or
--                                                                          -- not any row has them (CK-463)
--     on_change = function() end,                                          -- after a tick, "all" or a sort choice changed the choices
--     ticked = {{group = "kind", value = "town"}, ...},                    -- optional: the boxes ticked when the bar is made (CK-304)
--   }
--   local shown = bar:view(rows)  -- each row has `sort` (key -> string | number | nil) and `filter` (key -> string | {strings} | nil)
--
-- The choices are the bar's alone: nothing of them outlives `destroy`, and nothing is written anywhere.
--
-- **Starting ticks (CK-304).** A bar starts with nothing ticked unless the caller gives `ticked`: a list of boxes, each a group key and a
-- value. A bar so made is one the player ticked by hand: its filter button is selected, its count shows once it is given rows, "all" clears
-- the ticks, and the filter rule is the ordinary one. The bar copies them, so clearing it changes nothing for the next bar the caller makes
-- from the same list, which starts from them again. A value no row has is still a box, ticked, as for a box ticked by hand.
--
-- **Hit keys.** Every key the bar makes comes from `ui.key` with a short fixed prefix. A value, a label or a group key is data and is never
-- part of a key (the host takes `[a-z0-9_]{1,48}` and a label such as "base price" is not one); the association lives in Lua tables.
local ui = require("lib.ui")
local text = require("lib.text")
local button = require("lib.button")
local panel = require("lib.panel")
local theme = require("lib.theme")
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
local scrollbar = require("lib.scrollbar")
local slider = require("lib.slider")

local P = ui.P
local ROW = 13 * P
local HEIGHT = 19 * P
local WHITE = "ui/theme/white.png"

local listbar = {}
listbar.HEIGHT = HEIGHT

local Bar = {}
Bar.__index = Bar
local Picker = {}
Picker.__index = Picker

-- The bar whose picker is open: at most one in the whole UI.
local active = nil
-- The window size of the last `update`: a picker closes when it changes.
local seen_width, seen_height = nil, nil
-- The keys of the pickers destroyed since the last `update`. A press's action can make the picker again (its boxes changed), and the
-- same packet's `down` then names a key of the picker that was destroyed: that is the picker's own key, not an outside press.
local retired = {}

-- ---------------------------------------------------------------------------------------------------------------------------------
-- Ordering
-- ---------------------------------------------------------------------------------------------------------------------------------

local FOLDS = {
  {"\u{E1}", "a"}, {"\u{E9}", "e"}, {"\u{ED}", "i"}, {"\u{F3}", "o"}, {"\u{FA}", "u"},
  {"\u{C1}", "a"}, {"\u{C9}", "e"}, {"\u{CD}", "i"}, {"\u{D3}", "o"}, {"\u{DA}", "u"},
  {"\u{E6}", "ae"}, {"\u{C6}", "ae"}, {"\u{FE}", "th"}, {"\u{DE}", "th"}, {"\u{F0}", "th"}, {"\u{D0}", "th"},
}

-- A text without regard to case, with the acute vowels counted as the plain ones, ash as "ae", and thorn and eth as "th".
local function fold(value)
  value = string.lower(value)
  for _, pair in ipairs(FOLDS) do
    value = string.gsub(value, pair[1], pair[2])
  end
  return value
end

-- -1, 0 or 1. Numbers compare as numbers and texts by `fold`; a number is before a text, so that a mixed column still has one order.
local function compare(a, b)
  local a_number, b_number = type(a) == "number", type(b) == "number"
  if a_number and b_number then
    return a < b and -1 or (a > b and 1 or 0)
  elseif a_number then
    return -1
  elseif b_number then
    return 1
  end
  local left, right = fold(a), fold(b)
  return left < right and -1 or (left > right and 1 or 0)
end

local function values_of(row, group_key)
  local value = row.filter ~= nil and row.filter[group_key] or nil
  if value == nil then return {} end
  if type(value) == "table" then return value end
  return {value}
end

-- ---------------------------------------------------------------------------------------------------------------------------------
-- The picker: a cut-3 panel with no title, drawn over everything else of its window
-- ---------------------------------------------------------------------------------------------------------------------------------

local function label_of(value)
  return (string.gsub(value, "_", " "))
end

local function width_of(content)
  return font.layout(content).width
end

-- The checkbox of a box row at local row top `y`: a 7 by 7 outline one pixel thick, in the text colour, from `white.png` quads.
local function checkbox(group, y, colour)
  local quads = {}
  local function add(x, top, width, height)
    quads[#quads + 1] = render.create_quad{texture = ui.texture(WHITE), x = x * P, y = y + top * P, width = width * P,
      height = height * P, group = group, tint = colour}
  end
  add(1, 3, 7, 1)
  add(1, 9, 7, 1)
  add(1, 4, 1, 5)
  add(7, 4, 1, 5)
  return quads
end

local function tick_quad(group, y, colour)
  return render.create_quad{texture = ui.texture(WHITE), x = 3 * P, y = y + 5 * P, width = 3 * P, height = 3 * P, group = group,
    tint = colour}
end

local function release(widget, key)
  if widget.pressed then
    widget.pressed = false
    pointer.pressed(key, false)
  end
end

-- The pointer widget of one row. A press that is released over it does `activate`.
local function row_widget(picker, key, index, activate)
  local widget = {pressed = false}
  function widget:on_event(event, eligible)
    if picker.closed then return end
    local kind = event.kind
    if kind == "scroll" then
      picker:scroll(event)
    elseif kind == "down" then
      if not self.pressed then
        self.pressed = true
        picker.pressed_row = index
        picker.shown_hover = nil
        picker:show_hover()
        pointer.pressed(key, true)
      end
    elseif kind == "up" then
      if self.pressed then
        release(self, key)
        picker.pressed_row = nil
        picker.shown_hover = nil
        picker:show_hover()
        if eligible ~= false and event.inside == true then activate() end
      end
    elseif kind == "cancel" then
      release(self, key)
      picker.pressed_row = nil
      picker.shown_hover = nil
      picker:show_hover()
    end
  end
  function widget:on_hover(hovered)
    if picker.closed then return end
    if hovered then
      picker.hover = index
    elseif picker.hover == index then
      picker.hover = nil
    end
    picker:show_hover()
  end
  function widget:functional() return true end
  function widget:on_overflow()
    release(self, key)
    picker.pressed_row = nil
    picker.shown_hover = nil
    picker:show_hover()
  end
  return widget
end

-- What a picker of `kind` shows: its rows, where they start, how wide its content is, and a signature that is the same for two pickers
-- that would look the same.
local function describe(bar, kind)
  local entries, widest, rows_top, content_width = {}, 0, 0, 0
  if kind == "palette" then
    for name, value in pairs(theme.palette()) do entries[#entries + 1] = {kind = "palette", label = name, value = value} end
    table.sort(entries, function(a, b) return a.label < b.label end)
    for _, entry in ipairs(entries) do widest = math.max(widest, width_of(entry.label) + 14) end
    content_width = (widest + 4) * P
  elseif kind == "filter" and bar.event_choices then
    entries = {{kind = "event_box", label = "storms from", value = "storms"}, {kind = "event_box", label = "blights", value = "blights"}}
    content_width = 205 * P
  elseif kind == "filter" then
    local multiple = #bar.filters > 1
    for group_index, group in ipairs(bar.filters) do
      if multiple then
        entries[#entries + 1] = {kind = "heading", text = group.label, label = group.label}
        widest = math.max(widest, width_of(group.label))
      end
      for _, box in ipairs(bar.boxes[group_index] or {}) do
        entries[#entries + 1] = {kind = "box", group = group_index, value = box.value, label = box.label}
        widest = math.max(widest, width_of(box.label) + 12)
      end
    end
    widest = math.max(widest, (button.measure("all")) // P)
    rows_top = 16 * P
    content_width = (widest + 4) * P
  else
    entries[1] = {kind = "sort", label = "default"}
    widest = width_of("default")
    for index, choice in ipairs(bar.sorts) do
      entries[index + 1] = {kind = "sort", sort = index, label = choice.label}
      widest = math.max(widest, width_of(choice.label))
    end
    content_width = (widest + 22) * P
  end
  local signature = {}
  for index, entry in ipairs(entries) do
    signature[index] = entry.kind .. "\0" .. tostring(entry.group) .. "\0" .. tostring(entry.value) .. "\0" .. entry.label
  end
  return {entries = entries, rows_top = rows_top, content_width = content_width, signature = table.concat(signature, "\1")}
end

local function new_picker(bar, kind)
  local self = setmetatable({}, Picker)
  local window = bar.window
  self.bar, self.kind, self.window = bar, kind, window
  self.colours = theme.kind(window.kind)
  self.view_width, self.view_height = seen_width, seen_height
  self.owned = {} -- every key of the picker
  self.rows = {} -- row index -> {entry, y, key, line, ...}
  self.pos, self.s = 0, 0
  self.closed = false

  local described = describe(bar, kind)
  local entries = described.entries
  self.entries, self.signature = entries, described.signature
  self.rows_top, self.content_width = described.rows_top, described.content_width
  self.rows_height = #entries * ROW
  self.content_height = self.rows_top + self.rows_height

  local _, _, pw, ph = self:geometry()
  self.group = ui.create_group()
  self.rows_group = ui.create_group()
  -- A picker whose rows overflow its room has the scroll bar (CK-299, `lib/scrollbar.lua`) over its rows' viewport, in the 5 UI pixels its
  -- panel grows by (`geometry`); the bar's keys are the picker's own, so a press on it does not close the picker.
  self.scroll_bar = scrollbar.new{window = window, owner = {
    scroll = function() return self.s end,
    set_scroll = function(pos) self:set_pos(pos) end,
    wheel = function(event) self:scroll(event) end,
  }}
  self.groups = {self.group, self.rows_group, self.scroll_bar.group}
  self.panel = panel.new{x = 0, y = 0, width = pw, height = ph, kind = window.kind, cut = 3, group = self.group}
  -- The panel's own region goes first, so that the "all" button's narrower one is over it. It takes the presses and the wheel over the
  -- blank parts of the panel.
  self.panel_key = ui.key("listbar_panel")
  self.owned[self.panel_key] = true
  render.set_hit(self.panel_key, {{x = 0, y = 0, width = pw, height = ph}}, self.group)
  pointer.register(self.panel_key, {
    on_event = function(_, event)
      if not self.closed and event.kind == "scroll" then self:scroll(event) end
    end,
    on_hover = function() end,
    on_overflow = function() end,
  }, window)

  if kind == "filter" and not bar.event_choices then
    self.all = button.new{x = 4 * P, y = 3 * P, text = "all", kind = window.kind, group = self.group, owner = window,
      on_click = function() bar:clear() end}
    self.owned[self.all.key] = true
  end

  -- The fills are made before the text, so that the text is over them.
  local wide = self.content_width + 6 * P
  self.hover_quad = render.create_quad{texture = ui.texture(WHITE), x = ui.HIDDEN, y = ui.HIDDEN, width = wide, height = ROW,
    group = self.rows_group, tint = self.colours.row_hover}
  if kind == "sort" then
    self.chosen_quad = render.create_quad{texture = ui.texture(WHITE), x = ui.HIDDEN, y = ui.HIDDEN, width = wide, height = ROW,
      group = self.rows_group, tint = self.colours.hot}
  end

  for index, entry in ipairs(entries) do
    local top = (index - 1) * ROW
    local row = {entry = entry, y = top}
    self.rows[index] = row
    if entry.kind == "heading" then
      row.line = text.line(P, top + P, self.rows_group, theme.colour("dim"))
      text.set(row.line, entry.text)
    else
      local key = ui.key(kind == "filter" and "listbar_box" or "listbar_sort")
      row.key = key
      self.owned[key] = true
      render.set_hit(key, {{x = -3 * P, y = top, width = wide, height = ROW}}, self.rows_group)
      local activate
      if entry.kind == "event_box" then
        row.box = checkbox(self.rows_group, top, self.colours.text)
        activate = function() bar:toggle_event(entry.value) end
        row.line = text.line(12 * P, top + P, self.rows_group, self.colours.text)
      elseif entry.kind == "box" then
        row.box = checkbox(self.rows_group, top, self.colours.text)
        activate = function() bar:toggle(entry.group, entry.value) end
        row.line = text.line(12 * P, top + P, self.rows_group, self.colours.text)
      elseif entry.kind == "palette" then
        activate = function() bar:choose(entry.value) end
        row.swatch = render.create_quad{texture = ui.texture(WHITE), x = P, y = top + 2 * P, width = 9 * P, height = 9 * P,
          group = self.rows_group, tint = entry.value}
        row.line = text.line(13 * P, top + P, self.rows_group, self.colours.text)
      else
        activate = function() bar:choose(entry.sort) end
        row.line = text.line(P, top + P, self.rows_group, self.colours.text)
      end
      text.set(row.line, entry.label)
      pointer.register(key, row_widget(self, key, index, activate), window)
    end
  end
  if kind == "filter" and bar.event_choices then
    local page = {group = self.rows_group, owner = window, x = 0, room = self.content_width}
    self.slider = slider.new({window = window, controls = {}}, page, "event strength", nil, -P, 0, 64, 1,
      bar.event_choices.threshold, nil, bar.event_choices.storms, self.colours.text,
      {x = 70 * P, no_disabled_hit = true, format = function(n) return tostring(n) .. " kn" end,
        on_change = function(n) bar.event_choices.threshold = n; if bar.on_change then bar.on_change() end end})
    self.owned[self.slider.key] = true
  end
  theme.watch(self, function(picker)
    render.set_tint(picker.hover_quad, picker.colours.row_hover)
    if picker.chosen_quad ~= nil then render.set_tint(picker.chosen_quad, picker.colours.hot) end
    picker.shown_hover = nil
    picker:refresh()
    picker:show_hover()
  end)
  self:refresh()
  return self
end

-- The rows' viewport of a panel `height` high: what is left under its fixed top part, at least a pixel.
function Picker:viewport_of(height)
  return math.max(height - 6 * P - self.rows_top, P)
end

-- Where the panel is, in content coordinates, and how big: its right edge is the content's right edge, its bottom edge is a pixel above
-- the buttons' top, and its top is never above the content's top: a panel that does not fit is as tall as that leaves. A panel whose
-- rows overflow its viewport is 5 pixels wider, growing to the left, and the scroll bar stands in that room.
function Picker:geometry()
  local window = self.window
  local width = self.content_width + 8 * P
  local limit = window.content_height - 18 * P
  local height = self.content_height + 6 * P
  if height > limit then height = math.max(limit, 9 * P) end
  if self.rows_height > self:viewport_of(height) then width = width + scrollbar.RESERVE end
  return window.content_width - width, math.max(0, limit - height), width, height
end

-- Moves the rows' group to where the panel and the scroll put it.
function Picker:place_rows()
  local px, py = self:geometry()
  render.set_group_offset(self.rows_group, self.origin_x + px + 4 * P, self.origin_y + py + 3 * P + self.rows_top - self.s)
end

-- Puts the panel, its regions and the rows' group where the window's content origin and the scroll put them.
function Picker:apply()
  local px, py, pw, ph = self:geometry()
  local ox, oy = self.origin_x + px, self.origin_y + py
  self.panel:set_rect(0, 0, pw, ph)
  render.set_hit(self.panel_key, {{x = 0, y = 0, width = pw, height = ph}}, self.group)
  render.set_group_offset(self.group, ox, oy)
  local viewport = self:viewport_of(ph)
  self.max_s = math.max(0, self.rows_height - viewport)
  self.pos = math.max(0, math.min(self.pos, self.max_s))
  self.s = ui.snap(self.pos)
  self.viewport = viewport
  self:place_rows()
  if self.slider then self.slider:place_abs(ox + 4 * P, oy + 3 * P + self.rows_top - self.s) end
  render.set_group_clip(self.rows_group, {x = ox + P, y = oy + 3 * P + self.rows_top, width = pw - 2 * P, height = viewport})
  self.scroll_bar:update(viewport, self.rows_height, self.s)
  self.scroll_bar:place(ox + pw - 4 * P, oy + 3 * P + self.rows_top, nil)
end

-- Called by the window: at attach and after every change of its position or content rectangle.
function Picker:layout(origin_x, origin_y)
  self.origin_x, self.origin_y = origin_x, origin_y
  if not self.closed then self:apply() end
end

-- A wheel event over the picker: its rows scroll, as a list's do, and never the list under it.
function Picker:scroll(event)
  local amount = event.amount or 0
  if event.unit == "lines" then
    self:set_pos(self.pos - amount * ROW)
  else
    self:set_pos(self.pos - amount)
  end
end

-- Sets the rows' scroll to `pos` points (clamped); the bar's thumb follows.
function Picker:set_pos(pos)
  if self.closed then return end
  self.pos = math.max(0, math.min(pos, self.max_s or 0))
  local s = ui.snap(self.pos)
  if s ~= self.s then
    self.s = s
    self:place_rows()
    self.scroll_bar:update(self.viewport or P, self.rows_height, s)
  end
end

function Picker:show_hover()
  local row = self.hover
  if row ~= nil and self.chosen_row == row then row = nil end
  if row == self.shown_hover then return end
  render.set_tint(self.hover_quad, self.pressed_row and self.colours.hot or self.colours.row_hover)
  if row == nil then
    render.set_position(self.hover_quad, ui.HIDDEN, ui.HIDDEN)
  else
    render.set_position(self.hover_quad, -3 * P, (row - 1) * ROW)
  end
  self.shown_hover = row
  for index, item in ipairs(self.rows) do
    if item.line ~= nil then
      local ink = index == self.chosen_row and self.colours.pressed_text
        or index == row and (self.pressed_row and self.colours.pressed_text or self.colours.title_text)
        or item.entry.kind == "heading" and theme.colour("dim") or self.colours.text
      text.set_colour(item.line, ink)
    end
  end
end

-- Shows the bar's present choices: the boxes ticked, the "all" button's look, the chosen sort row, its direction mark.
function Picker:refresh()
  local bar = self.bar
  if self.kind == "palette" then self:show_hover(); return end
  if self.kind == "filter" then
    if self.all then self.all:set_selected(bar.ticks == 0) end
    for _, row in ipairs(self.rows) do
      local entry = row.entry
      if entry.kind == "box" or entry.kind == "event_box" then
        local ticked = entry.kind == "event_box" and bar.event_choices[entry.value] or (entry.kind == "box" and bar.ticked[bar.filters[entry.group].key][entry.value] == true)
        if ticked and row.tick == nil then
          row.tick = tick_quad(self.rows_group, row.y, self.colours.text)
        elseif not ticked and row.tick ~= nil then
          render.destroy_quad(row.tick)
          row.tick = nil
        end
      end
    end
    if self.slider then self.slider:set_enabled(bar.event_choices.storms) end
    return
  end
  local chosen = bar.sort_index == nil and 1 or bar.sort_index + 1
  self.chosen_row = chosen
  render.set_position(self.chosen_quad, -3 * P, (chosen - 1) * ROW)
  for index, row in ipairs(self.rows) do
    local ink = index == chosen and self.colours.pressed_text or self.colours.text
    text.set_colour(row.line, ink)
    if row.mark ~= nil then
      render.destroy_quad(row.mark)
      row.mark = nil
    end
    if index == chosen and bar.sort_index ~= nil then
      local name = bar.direction == "ascending" and "sort_up" or "sort_down"
      row.mark = render.create_quad{texture = ui.texture("ui/theme/" .. name .. ".png"), x = self.content_width - 6 * P,
        y = row.y + 4 * P, width = 5 * P, height = 5 * P, group = self.rows_group, tint = ink}
    end
  end
  self.shown_hover = nil
  self:show_hover()
end

function Picker:owns(key)
  return self.owned[key] == true or self.scroll_bar:owns(key)
end

function Picker:destroy()
  if self.closed then return end
  self.closed = true
  theme.unwatch(self)
  for key in pairs(self.owned) do retired[key] = true end
  if self.scroll_bar.track_key ~= nil then
    retired[self.scroll_bar.track_key], retired[self.scroll_bar.thumb_key] = true, true
  end
  render.set_hit(self.panel_key, nil, self.group)
  pointer.unregister(self.panel_key)
  for _, row in ipairs(self.rows) do
    if row.key ~= nil then
      render.set_hit(row.key, nil, self.rows_group)
      pointer.unregister(row.key)
    end
  end
  if self.slider ~= nil then self.slider:destroy() end
  if self.all ~= nil then self.all:destroy() end
  self.scroll_bar:destroy()
  self.panel:destroy()
  if not self.window.closed then self.window:detach(self) end
  render.destroy_group(self.rows_group)
  render.destroy_group(self.group)
end

-- ---------------------------------------------------------------------------------------------------------------------------------
-- The bar
-- ---------------------------------------------------------------------------------------------------------------------------------

local function close_picker(bar)
  local picker = bar.picker
  if picker == nil then return end
  bar.picker = nil
  if active == bar then active = nil end
  picker:destroy()
  if bar.on_close ~= nil then bar.on_close() end
end

local function open_picker(bar, kind)
  if bar.closed or bar.window.closed then return end
  if active ~= nil then close_picker(active) end
  local picker = new_picker(bar, kind)
  bar.picker = picker
  active = bar
  bar.window:attach(picker)
end

local function toggle_picker(bar, kind)
  if bar.picker ~= nil and bar.picker.kind == kind then
    close_picker(bar)
  else
    open_picker(bar, kind)
  end
end

local function place_count(self)
  local button_x, button_y = self.filter_button.x, self.filter_button.y
  text.move(self.count, button_x - 5 * P - self.count.width * P, button_y + 2 * P)
end

local function show_count(self)
  if self.ticks > 0 or self.event_choices then
    text.set_segments(self.count, {
      {text = tostring(self.shown), colour = theme.colour("number")},
      {text = " of ", colour = theme.colour("dim")},
      {text = tostring(self.total), colour = theme.colour("number")},
    })
  else
    text.set(self.count, "")
  end
  place_count(self)
end

-- `listbar.new{window, sorts, groups, on_change}` (see the file header).
function listbar.new(spec)
  if type(spec) ~= "table" then error("listbar.new: expected one table", 2) end
  local window = spec.window
  if type(window) ~= "table" or window.attach == nil or window.closed then
    error("listbar.new: window must be an open window", 2)
  end
  local sorts, groups = spec.sorts or {}, spec.groups or {}
  for index, choice in ipairs(sorts) do
    if type(choice.key) ~= "string" or type(choice.label) ~= "string"
      or (choice.first ~= "ascending" and choice.first ~= "descending") then
      error("listbar.new: sort " .. index .. " needs a key, a label and `first` of ascending or descending", 2)
    end
  end
  for index, group in ipairs(groups) do
    if type(group.key) ~= "string" or type(group.label) ~= "string" then
      error("listbar.new: group " .. index .. " needs a key and a label", 2)
    end
    if group.fixed ~= nil then
      if type(group.fixed) ~= "table" then error("listbar.new: group " .. index .. " fixed must be a list of values", 2) end
      for _, value in ipairs(group.fixed) do
        if type(value) ~= "string" then error("listbar.new: group " .. index .. " fixed must be a list of values", 2) end
      end
    end
  end
  if spec.on_change ~= nil and type(spec.on_change) ~= "function" then
    error("listbar.new: on_change must be nil or a function", 2)
  end
  local starting = {}
  if spec.ticked ~= nil then
    if type(spec.ticked) ~= "table" then error("listbar.new: ticked must be nil or a list of {group, value}", 2) end
    local known = {}
    for _, group in ipairs(groups) do known[group.key] = true end
    for index, box in ipairs(spec.ticked) do
      if type(box) ~= "table" or type(box.group) ~= "string" or type(box.value) ~= "string" or not known[box.group] then
        error("listbar.new: ticked " .. index .. " needs the key of one of the groups and a string value", 2)
      end
      starting[#starting + 1] = {group = box.group, value = box.value}
    end
  end
  local self = setmetatable({}, Bar)
  self.window = window
  self.sorts, self.filters = sorts, groups
  self.on_change = spec.on_change
  self.event_choices = spec.event_choices
  self.ticked = {} -- group key -> value -> true
  self.group_ticks = {} -- group key -> how many boxes of it are ticked
  self.boxes = {} -- group index -> {{value, label}, ...} in label order
  for index, group in ipairs(groups) do
    self.ticked[group.key] = {}
    self.group_ticks[group.key] = 0
    self.boxes[index] = {}
  end
  self.ticks = 0
  for _, box in ipairs(starting) do
    if not self.ticked[box.group][box.value] then
      self.ticked[box.group][box.value] = true
      self.group_ticks[box.group] = self.group_ticks[box.group] + 1
      self.ticks = self.ticks + 1
    end
  end
  self.sort_index = nil -- the chosen sort; nil is the default order
  self.direction = nil
  self.shown, self.total = 0, 0
  self.groups = {} -- the window's attached-item protocol: the bar draws into the window's content group and has none of its own
  self.closed = false
  self.filter_button = button.new{x = 0, y = 0, icons = {"filter"}, icon = "filter", kind = window.kind, group = window.content,
    owner = window, tooltip = "filter", on_click = function() toggle_picker(self, "filter") end}
  self.sort_button = button.new{x = 0, y = 0, icons = {"sort"}, icon = "sort", kind = window.kind, group = window.content,
    owner = window, tooltip = "sort", on_click = function() toggle_picker(self, "sort") end}
  self.count = text.line(0, 0, window.content)
  self.filter_button:set_selected(self.event_choices and (self.event_choices.storms or self.event_choices.blights) or self.ticks > 0)
  window:attach(self)
  return self
end

function Bar:layout()
  if self.closed then return end
  local width, height = self.window.content_width, self.window.content_height
  local y = height - 17 * P
  local sort_width = self.sort_button:size()
  self.sort_button:move(width - sort_width, y)
  self.filter_button:move(width - sort_width - 16 * P, y)
  place_count(self)
end

-- The rows that pass the filter, in the chosen order, as a new array of the caller's own tables.
function Bar:view(rows)
  if self.event_choices then
    local passed = {}
    for _, row in ipairs(rows) do
      local c = self.event_choices
      if (row.kind == "storm" and (not c.storms or row.knots >= c.threshold)) or (row.kind == "blight" and c.blights) then
        passed[#passed + 1] = row
      end
    end
    if self.sort_index then
      local key, descending = self.sorts[self.sort_index].key, self.direction == "descending"
      local decorated = {}
      for index, row in ipairs(passed) do decorated[index] = {row = row, index = index, value = row.sort[key]} end
      table.sort(decorated, function(a, b)
        if (a.value == nil) ~= (b.value == nil) then return b.value == nil end
        if a.value == nil or a.value == b.value then return a.index < b.index end
        return descending and a.value > b.value or (not descending and a.value < b.value)
      end)
      passed = {}; for _, item in ipairs(decorated) do passed[#passed + 1] = item.row end
    end
    self.shown, self.total = #passed, #rows
    show_count(self)
    return passed
  end
  -- The boxes: the values the rows have, and any value still ticked that no row has now.
  local seen = {}
  for index, group in ipairs(self.filters) do
    local values = {}
    for _, row in ipairs(rows) do
      for _, value in ipairs(values_of(row, group.key)) do values[value] = true end
    end
    for value in pairs(self.ticked[group.key]) do values[value] = true end
    -- The group's fixed values come first, in their own order; the values the rows add follow in label order (CK-463).
    local list, fixed = {}, {}
    for _, value in ipairs(group.fixed or {}) do
      if not fixed[value] then
        fixed[value] = true
        list[#list + 1] = {value = value, label = label_of(value)}
      end
    end
    local added = {}
    for value in pairs(values) do
      if not fixed[value] then added[#added + 1] = {value = value, label = label_of(value)} end
    end
    table.sort(added, function(a, b)
      local c = compare(a.label, b.label)
      if c ~= 0 then return c < 0 end
      return a.value < b.value
    end)
    for _, box in ipairs(added) do list[#list + 1] = box end
    seen[index] = list
  end
  self.boxes = seen

  local passed = {}
  for _, row in ipairs(rows) do
    local ok = true
    for _, group in ipairs(self.filters) do
      if ok and self.group_ticks[group.key] > 0 then
        local match = false
        for _, value in ipairs(values_of(row, group.key)) do
          if self.ticked[group.key][value] then match = true; break end
        end
        ok = match
      end
    end
    if ok then passed[#passed + 1] = row end
  end

  if self.sort_index ~= nil then
    local key, descending = self.sorts[self.sort_index].key, self.direction == "descending"
    local decorated = {}
    for index, row in ipairs(passed) do
      local value = row.sort ~= nil and row.sort[key] or nil
      decorated[index] = {row = row, index = index, value = value, missing = value == nil}
    end
    table.sort(decorated, function(a, b)
      if a.missing ~= b.missing then return b.missing end
      if a.missing then return a.index < b.index end
      local c = compare(a.value, b.value)
      if c ~= 0 then
        if descending then return c > 0 end
        return c < 0
      end
      return a.index < b.index
    end)
    passed = {}
    for index, entry in ipairs(decorated) do passed[index] = entry.row end
  end

  self.shown, self.total = #passed, #rows
  show_count(self)
  local picker = self.picker
  if picker ~= nil then
    if picker.kind == "filter" and describe(self, "filter").signature ~= picker.signature then
      -- The boxes are not the boxes the picker was made with: it is made again, at the same scroll and for the same window size.
      local width, height, scroll = picker.view_width, picker.view_height, picker.pos
      close_picker(self)
      open_picker(self, "filter")
      self.picker.view_width, self.picker.view_height = width, height
      self.picker.pos = scroll
      self.picker:apply()
    end
    self.picker:refresh()
  end
  return passed
end

local function changed(bar)
  bar.filter_button:set_selected(bar.event_choices and (bar.event_choices.storms or bar.event_choices.blights) or bar.ticks > 0)
  bar.sort_button:set_selected(bar.sort_index ~= nil)
  if bar.picker ~= nil then bar.picker:refresh() end
  tooltip.close_all()
  if bar.on_change ~= nil then bar.on_change() end
end

function Bar:toggle_event(key)
  self.event_choices[key] = not self.event_choices[key]
  self.filter_button:set_selected(self.event_choices.storms or self.event_choices.blights)
  if self.picker then self.picker:refresh() end
  if self.on_change then self.on_change() end
end

-- Ticks or unticks the box of `value` in group number `group_index`.
function Bar:toggle(group_index, value)
  local key = self.filters[group_index].key
  if self.ticked[key][value] then
    self.ticked[key][value] = nil
    self.group_ticks[key] = self.group_ticks[key] - 1
    self.ticks = self.ticks - 1
  else
    self.ticked[key][value] = true
    self.group_ticks[key] = self.group_ticks[key] + 1
    self.ticks = self.ticks + 1
  end
  changed(self)
end

-- Unticks every box; nothing changes, and `on_change` is not called, when none is ticked.
function Bar:clear()
  if self.ticks == 0 then return end
  for _, group in ipairs(self.filters) do
    self.ticked[group.key] = {}
    self.group_ticks[group.key] = 0
  end
  self.ticks = 0
  changed(self)
end

-- Chooses sort number `index` (nil is the default order): its first direction, or the other one when it already is the chosen sort.
function Bar:choose(index)
  if index == nil then
    if self.sort_index == nil then return end
    self.sort_index, self.direction = nil, nil
  elseif self.sort_index == index then
    self.direction = self.direction == "ascending" and "descending" or "ascending"
  else
    self.sort_index, self.direction = index, self.sorts[index].first
  end
  changed(self)
end

function Bar:destroy()
  if self.closed then return end
  close_picker(self)
  self.closed = true
  self.filter_button:destroy()
  self.sort_button:destroy()
  text.destroy(self.count)
  if not self.window.closed then self.window:detach(self) end
end

function listbar.palette(spec)
  local bar = {window = spec.window, opener = spec.opener, on_close = spec.on_close}
  function bar:toggle() toggle_picker(self, "palette") end
  function bar:choose(value) spec.change(value); close_picker(self) end
  function bar:owns(key) return key == self.opener or (self.picker ~= nil and self.picker:owns(key)) end
  function bar:destroy() close_picker(self); self.closed = true end
  return bar
end

-- A two-row checkbox picker for the map bar. It shares the picker slot and
-- the same row, checkbox, hover and pointer behaviour as the list filter.
function listbar.layers(spec)
  local bar = {picker = nil, on_close = spec.on_close, opener = spec.opener}
  function bar:toggle()
    if self.picker ~= nil then close_picker(self); return end
    if active ~= nil then close_picker(active) end
    local picker = {kind = "layers", closed = false, owned = {}, rows = {}, view_width = seen_width, view_height = seen_height}
    self.picker, active = picker, self
    picker.group = ui.create_group()
    picker.rows_group = ui.create_group()
    local colours = theme.kind("places_bar")
    local width = (math.max(width_of("rivers"), width_of("roads"), width_of("expeditions")) + 20) * P
    local height = 3 * ROW + 6 * P
    local x, y = spec.position(width, height)
    picker.panel = panel.new{x = x, y = y, width = width, height = height, kind = "places_bar", cut = 3, group = picker.group}
    picker.panel_key = ui.key("layers_panel")
    picker.owned[picker.panel_key] = true
    render.set_hit(picker.panel_key, {{x = x, y = y, width = width, height = height}}, picker.group)
    pointer.register(picker.panel_key, {on_event = function() end, on_hover = function() end, on_overflow = function() end})
    render.set_group_offset(picker.rows_group, x + 4 * P, y + 3 * P)
    picker.hover_quad = render.create_quad{texture = ui.texture(WHITE), x = ui.HIDDEN, y = ui.HIDDEN, width = width - 2 * P,
      height = ROW, group = picker.rows_group, tint = colours.row_hover}
    function picker:scroll() end
    function picker:show_hover()
      local row = self.pressed_row or self.hover
      render.set_tint(self.hover_quad, self.pressed_row and colours.hot or colours.row_hover)
      if row == nil then render.set_position(self.hover_quad, ui.HIDDEN, ui.HIDDEN)
      else render.set_position(self.hover_quad, -3 * P, (row - 1) * ROW) end
      for index, item in ipairs(self.rows) do
        text.set_colour(item.line, index == row and (self.pressed_row and colours.pressed_text or colours.title_text) or colours.text)
      end
    end
    function picker:owns(key) return self.owned[key] == true end
    function picker:refresh()
      for _, row in ipairs(self.rows) do
        local ticked = spec.value(row.name)
        if ticked and row.tick == nil then row.tick = tick_quad(self.rows_group, row.y, colours.text)
        elseif not ticked and row.tick ~= nil then render.destroy_quad(row.tick); row.tick = nil end
      end
    end
    function picker:destroy()
      if self.closed then return end
      self.closed = true
      theme.unwatch(self)
      for key in pairs(self.owned) do retired[key] = true; pointer.unregister(key) end
      render.set_hit(self.panel_key, nil, self.group)
      for _, row in ipairs(self.rows) do render.set_hit(row.key, nil, self.rows_group) end
      self.panel:destroy()
      render.destroy_group(self.rows_group)
      render.destroy_group(self.group)
    end
    for index, name in ipairs({"rivers", "roads", "expeditions"}) do
      local top = (index - 1) * ROW
      local key = ui.key("layers_box")
      picker.owned[key] = true
      local row = {name = name, key = key, y = top}
      picker.rows[index] = row
      row.box = checkbox(picker.rows_group, top, colours.text)
      row.line = text.line(12 * P, top + P, picker.rows_group, colours.text)
      text.set(row.line, name)
      render.set_hit(key, {{x = -3 * P, y = top, width = width - 2 * P, height = ROW}}, picker.rows_group)
      pointer.register(key, row_widget(picker, key, index, function() spec.change(name, not spec.value(name)); picker:refresh() end))
    end
    theme.watch(picker, function(item)
      item:show_hover()
      item:refresh()
    end)
    picker:refresh()
    if spec.on_open ~= nil then spec.on_open() end
  end
  function bar:refresh() if self.picker ~= nil then self.picker:refresh() end end
  return bar
end

-- ---------------------------------------------------------------------------------------------------------------------------------
-- What closes a picker
-- ---------------------------------------------------------------------------------------------------------------------------------

-- Closes the open picker. True when there was one.
function listbar.close_open()
  if active == nil then return false end
  close_picker(active)
  return true
end

-- Called once a frame, after the pointer dispatcher: closes the open picker for a press on the map, a press on any key that is not
-- the picker's own nor the button that opened it (the press has already done what it does), and a change of the window's size. The
-- events of an overflow packet close nothing.
function listbar.update(update)
  local width, height = update.width, update.height
  local bar = active
  if bar ~= nil then
    local picker = bar.picker
    local opener = (picker.kind == "layers" or picker.kind == "palette") and bar.opener
      or (picker.kind == "filter" and bar.filter_button or bar.sort_button).key
    local resized = (picker.view_width ~= nil and width ~= nil and width ~= picker.view_width)
      or (picker.view_height ~= nil and height ~= nil and height ~= picker.view_height)
    local pointer_state = update.pointer
    local closes = resized
    if not closes and pointer_state ~= nil and not pointer_state.overflow then
      for _, event in ipairs(pointer_state.events or {}) do
        if event.kind == "map_down" then
          closes = true
        elseif event.kind == "down" and event.key and event.key ~= opener and not picker:owns(event.key)
          and not retired[event.key] then
          closes = true
        end
      end
    end
    if closes then close_picker(bar) end
  end
  seen_width, seen_height = width, height
  retired = {}
end

return listbar
