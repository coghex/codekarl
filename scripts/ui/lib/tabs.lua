-- Tabs in a window's title bar (milestone 9, slice 3; docs/economy-design.md §3.11): one title-style button for each tab, aligned
-- left on panels on the left of the screen and right on panels on the right, in the room before the close button. The selected tab
-- is drawn pressed. A tab has a label, a short label and a tiny
-- one; the tabs use the longest set that fits the room together, and the tiny set (drawn over the title's end) when none does.
--
-- **In the body (CK-375).** With `body = {x, y, width}` (points, in the window's content) the buttons are not in the title bar but in a row
-- in the window's body, left-aligned at (x, y), panel-style, using the longest labels that fit `width`. Selection, tooltips and what a click
-- does are the same. The tabs are then the caller's to place (`tabs:place_in_body`) and to destroy (`tabs:destroy`).
local ui = require("lib.ui")
local button = require("lib.button")

local P = ui.P
local GAP = P
local TITLE_X = 8 * P -- where a window's title starts (window.lua: the cut of 7 and a pixel)

local tabs = {}
tabs.__index = tabs

-- Creates the tabs of `spec.window` (an open window):
--   items     a sequence of `{key, label, short, tiny}` or `{key, icon}`; text labels get full-label tooltips by default;
--             `label_tooltip = false` leaves a tooltip attached by the caller in place across label tiers;
--   selected  the key of the tab showing first (the first item's by default);
--   align     "left" or "right"; defaults to "right" (a title-bar row only);
--   body      `{x, y, width}`: a row in the window's body instead of the title bar (see above);
--   on_select called as `on_select(key)` when a tab other than the selected one is clicked.
function tabs.new(spec)
  if type(spec) ~= "table" then
    error("tabs.new: expected one table", 2)
  end
  local window = spec.window
  if type(window) ~= "table" or window.add_title_item == nil or window.closed then
    error("tabs.new: window must be an open window", 2)
  end
  if type(spec.items) ~= "table" or #spec.items == 0 then
    error("tabs.new: items must be a non-empty array", 2)
  end
  if spec.align ~= nil and spec.align ~= "left" and spec.align ~= "right" then
    error("tabs.new: align must be `left` or `right`", 2)
  end
  local body = spec.body
  if body ~= nil then
    if type(body) ~= "table" or type(body.x) ~= "number" or type(body.y) ~= "number" or type(body.width) ~= "number"
      or body.width <= 0 or body.x ~= body.x or body.y ~= body.y then
      error("tabs.new: body must be `{x, y, width}` in points, with a positive width", 2)
    end
  end
  local self = setmetatable({}, tabs)
  self.window = window
  self.align = spec.align or "right"
  self.on_select = spec.on_select
  self.body = body
  self.items = {}
  self.buttons = {}
  self.tier = 1
  local seen = {}
  for index, item in ipairs(spec.items) do
    if type(item.key) ~= "string" or (item.icon == nil and type(item.label) ~= "string")
      or (item.icon ~= nil and type(item.icon) ~= "string") then
      error("tabs.new: item " .. index .. " needs a key and a label or icon", 2)
    end
    if seen[item.key] then
      error("tabs.new: key `" .. item.key .. "` is used twice", 2)
    end
    seen[item.key] = true
    local short = item.short or item.label
    self.items[index] = {
      key = item.key,
      icon = item.icon,
      tooltip = item.tooltip,
      label_tooltip = item.label_tooltip ~= false,
      labels = item.label ~= nil and {item.label, short, item.tiny or short} or nil,
    }
  end
  self.selected = spec.selected or self.items[1].key
  if not seen[self.selected] then
    error("tabs.new: selected must be the key of an item", 2)
  end
  for index, item in ipairs(self.items) do
    local button_spec = {
      x = 0, -- placed by `place_in_title` as soon as the tabs are added
      y = 0,
      kind = window.kind,
      style = body ~= nil and "panel" or "title",
      group = body ~= nil and window.content or window.chrome,
      owner = window,
      on_click = function() self:select(item.key, true) end,
      tooltip = item.tooltip,
    }
    if item.icon ~= nil then
      button_spec.icons, button_spec.icon = {item.icon}, item.icon
    else
      button_spec.text = item.labels[1]
    end
    self.buttons[index] = button.new(button_spec)
    self.buttons[index]:set_selected(item.key == self.selected)
  end
  if body ~= nil then
    self:place_in_body(body.x, body.y, body.width)
  else
    window:add_title_item(self)
  end
  return self
end

-- Whether the tabs, with the labels of `tier`, are narrower than `room` points.
local function fits(self, room, tier)
  local total = -GAP
  for _, item in ipairs(self.items) do
    local width = item.icon ~= nil and button.measure_icon(item.icon) or button.measure(item.labels[tier])
    total = total + width + GAP
  end
  return total <= room
end

-- Called by the window: lays the buttons out with the longest labels that fit, aligned to the selected side.
function tabs:place_in_title(window)
  local left, right = window:title_bounds()
  local tier = 3
  for candidate = 1, 2 do
    if fits(self, right - left, candidate) then
      tier = candidate
      break
    end
  end
  if tier ~= self.tier then
    self.tier = tier
    for index, item in ipairs(self.items) do
      if item.labels ~= nil then self.buttons[index]:set_text(item.labels[tier]) end
      if item.labels ~= nil and item.label_tooltip then
        self.buttons[index]:set_tooltip(item.labels[tier] ~= item.labels[1] and item.labels[1] or nil)
      end
    end
  end
  -- The buttons end at the right edge of the room and never start before the title bar's own start: a window narrower than
  -- `window.min_outer_width` has no room for them, and they then run on from that start (over the title, past the close button's side).
  local total = -GAP
  for index = 1, #self.items do
    total = total + (self.buttons[index]:size()) + GAP
  end
  local x = self.align == "left" and TITLE_X or math.max(right - total, TITLE_X)
  for index = 1, #self.items do
    local width = self.buttons[index]:size()
    self.buttons[index]:move(x, 0)
    x = x + width + GAP
  end
end

-- A tab row in the body: the labels of the longest tier that fits `width` points, the buttons left-aligned at (x, y).
function tabs:place_in_body(x, y, width)
  if self.body == nil then error("tabs:place_in_body: these tabs are in the title bar", 2) end
  self.body = {x = x, y = y, width = width}
  local tier = 3
  for candidate = 1, 2 do
    if fits(self, width, candidate) then
      tier = candidate
      break
    end
  end
  if tier ~= self.tier then
    self.tier = tier
    for index, item in ipairs(self.items) do
      if item.labels ~= nil then self.buttons[index]:set_text(item.labels[tier]) end
      if item.labels ~= nil and item.label_tooltip then
        self.buttons[index]:set_tooltip(item.labels[tier] ~= item.labels[1] and item.labels[1] or nil)
      end
    end
  end
  local at = x
  for index = 1, #self.items do
    local button_width = self.buttons[index]:size()
    self.buttons[index]:move(at, y)
    at = at + button_width + GAP
  end
end

-- Takes a row in the body away, buttons and all.
function tabs:destroy()
  if self.closed then return end
  self.closed = true
  for _, tab_button in ipairs(self.buttons) do tab_button:destroy() end
end

-- Replaces a text tab's label tiers and immediately lays out the changed label.
function tabs:set_labels(key, full, short, tiny)
  if type(full) ~= "string" or full == "" then
    error("tabs:set_labels: full label must be a non-empty string", 2)
  end
  local index
  for candidate, item in ipairs(self.items) do
    if item.key == key then
      index = candidate
      break
    end
  end
  if index == nil then error("tabs:set_labels: `" .. tostring(key) .. "` is not a tab", 2) end
  local item = self.items[index]
  if item.labels == nil then error("tabs:set_labels: `" .. tostring(key) .. "` is not a text tab", 2) end
  short = short or full
  tiny = tiny or short
  if type(short) ~= "string" or short == "" or type(tiny) ~= "string" or tiny == "" then
    error("tabs:set_labels: short and tiny labels must be non-empty strings", 2)
  end
  item.labels = {full, short, tiny}
  self.buttons[index]:set_text(item.labels[self.tier])
  if item.label_tooltip then
    self.buttons[index]:set_tooltip(item.labels[self.tier] ~= full and full or nil)
  end
  if self.body ~= nil then
    self:place_in_body(self.body.x, self.body.y, self.body.width)
  else
    self:place_in_title(self.window)
  end
end

-- The room, in points, a title bar must keep for tabs of `items` (as `tabs.new` takes them): the buttons with their tiny labels and
-- the gaps, and a gap before them.
function tabs.reserved(items)
  local total = GAP
  for _, item in ipairs(items) do
    local width = item.icon ~= nil and button.measure_icon(item.icon) or button.measure(item.tiny or item.short or item.label)
    total = total + width + GAP
  end
  return total
end

-- The same, for these tabs.
function tabs:reserved_width()
  local total = GAP
  for _, item in ipairs(self.items) do
    local width = item.icon ~= nil and button.measure_icon(item.icon) or button.measure(item.labels[3])
    total = total + width + GAP
  end
  return total
end

-- The key of the tab showing.
function tabs:current()
  return self.selected
end

-- Shows the tab `key`; `notify` also calls `on_select` when it was another tab (a click does, a program's choice does not).
function tabs:select(key, notify)
  local found = false
  for index, item in ipairs(self.items) do
    if item.key == key then
      found = true
      self.buttons[index]:set_selected(true)
    else
      self.buttons[index]:set_selected(false)
    end
  end
  if not found then
    error("tabs:select: `" .. tostring(key) .. "` is not a tab", 2)
  end
  local changed = self.selected ~= key
  self.selected = key
  if changed and notify and self.on_select ~= nil then
    self.on_select(key)
  end
end

return tabs
