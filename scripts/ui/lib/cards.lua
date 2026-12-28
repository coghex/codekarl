-- A clipped, variable-height stack for the place panel's pop and building cards/rows (M9 s12e).
-- Items use UI-pixel heights and draw(group, x, y, width) in window points. `draw` returns a view with `destroy()`.
--
-- **The scroll bar** (CK-299, `lib/scrollbar.lua`). While the items and their gaps are taller than the view the stack has a bar at the
-- view's right edge, and `draw` is given the row width, `row_w`: the stack's width less the bar's 5 UI pixels (its 3 and a gap of 2). Each
-- item's hit region is as wide. Width-dependent items are measured again when the bar appears.
--
-- **Widgets over an item (CK-305).** An item's hit region is made after its `draw`, so it is above any widget the draw made. A view
-- that has `raise_hits()` is called after the item's region is set (at each sync, scrolled or not) and puts its widgets' regions above it.
--
-- **What an item stands for.** An item may carry `identity`, a string or a finite number. At a sync (new items, a scroll, a theme) a visible item
-- keeps the hit key of its position when the item there at the sync before had the same identity and lay in the same place (its top and the
-- stack's scroll), and with the key a press held on it and its tooltip. Any other item gets a new key at every sync. The identity is never
-- written into a key.
--
-- **The stack's own copy.** The items given to `cards.new` and `set_items` are plain tables (no metatable). They are copied, one level deep,
-- and the stack reads (and measures) only its copies: a change a caller makes to its own table afterwards has no effect until it gives items again.
local ui = require("lib.ui")
local pointer = require("lib.pointer")
local theme = require("lib.theme")
local tooltip = require("lib.tooltip")
local scrollbar = require("lib.scrollbar")

local P = ui.P
local MAX_ITEMS = 65536
local cards = {}
cards.__index = cards

local function finite(value)
  return type(value) == "number" and value == value and value ~= math.huge and value ~= -math.huge
end

-- The stack's own copies of the items, checked.
local function checked_items(items)
  if type(items) ~= "table" then error("cards: items must be an array", 3) end
  local count, entries = #items, 0
  if count > MAX_ITEMS then error("cards: too many items", 3) end
  for _ in pairs(items) do entries = entries + 1 end
  if entries ~= count then error("cards: items must be a dense array", 3) end
  local copies = {}
  for index = 1, count do
    local given = items[index]
    local item = {}
    if type(given) == "table" then
      if getmetatable(given) ~= nil then error("cards: item " .. index .. " must be a plain table", 3) end
      for field, value in pairs(given) do item[field] = value end
    end
    if not finite(item.height) or item.height < 1 or item.height ~= math.floor(item.height)
      or type(item.draw) ~= "function" or (item.measure ~= nil and type(item.measure) ~= "function")
      or (item.on_click ~= nil and type(item.on_click) ~= "function") then
      error("cards: item " .. index .. " needs a positive integer height, draw, and optional on_click", 3)
    end
    if item.identity ~= nil and type(item.identity) ~= "string" and not finite(item.identity) then
      error("cards: item " .. index .. " needs a string or a finite number for its identity", 3)
    end
    copies[index] = item
  end
  return copies
end

local function gap_points(self)
  return self.gap * P
end

local function top_of(self, index)
  return self.tops[index]
end

local function measure(self)
  local function at_width(width)
    local total, tops = 0, {}
    for index, item in ipairs(self.items) do
      if item.measure ~= nil then
        local height = item.measure(width)
        if not finite(height) or height < 1 or height ~= math.floor(height) then error("cards: invalid measured height", 2) end
        item.height = height
      end
      tops[index] = total
      total = total + item.height * P
      if index < #self.items then total = total + gap_points(self) end
    end
    return total, tops
  end
  local total, tops = at_width(self.width)
  local row_w = scrollbar.row_width(self.width, self.height, total)
  if row_w < self.width then total, tops = at_width(row_w) end
  self.tops = tops
  self.content_height = total
  self.row_w = row_w
end

local function max_scroll(self)
  return math.max(0, self.content_height - self.height)
end

local function destroy_views(self)
  for index, view in pairs(self.views) do
    if view.destroy ~= nil then view:destroy() end
    self.views[index] = nil
  end
end

-- Retires the items' keys but those in `kept`.
local function clear_hits(self, kept)
  local keys = {}
  for key in pairs(self.item_keys) do
    if not kept[key] then keys[#keys + 1] = key end
  end
  table.sort(keys)
  for _, key in ipairs(keys) do
    render.set_hit(key, nil, self.group)
    tooltip.detach(key)
    local retired = pointer.widget(key)
    pointer.defer(function()
      if pointer.widget(key) == retired then pointer.unregister(key) end
    end)
    self.item_keys[key] = nil
  end
end

local function visible(self)
  local first, last = nil, nil
  local bottom = self.scroll_offset + self.height
  for index, item in ipairs(self.items) do
    local top = top_of(self, index)
    local end_y = top + item.height * P
    if end_y > self.scroll_offset and top < bottom then
      first = first or index
      last = index
    end
  end
  return first, last
end

-- The point (x, y), in window points, as UI pixels from the top-left of the item at `index`: what an item's `tooltip` and `on_click` are given.
local function item_point(self, index, x, y)
  if top_of(self, index) == nil then return nil, nil end
  local left = self.origin_x + self.x
  local top = self.origin_y + self.y - ui.snap(self.scroll_offset) + top_of(self, index)
  return (x - left) / P, (y - top) / P
end

-- The widget of the item at `index`. It keeps the item it stands for: a refresh (`set_items`) can replace the array between the press and a
-- release that was routed against the old frame, and the release must act for the item that was pressed, never for whatever moved into its row.
-- Only a sync that keeps the key gives it another item, one of the same identity in the same place.
local function item_widget(self, index, key)
  -- `top` and `scroll` are where the item lay when its hit region was published: a release routed against that frame is read in it, never in
  -- the stack's later geometry (a refresh may have removed the item or moved it, and the release's point means the old place).
  local item = self.items[index]
  local widget = {key = key, pressed = false, represented = item, top = top_of(self, index), scroll = self.scroll_offset}
  function widget:on_event(event, eligible)
    if self.cards.closed then return end
    if event.kind == "scroll" then
      self.cards:scroll(event)
    elseif event.kind == "down" then
      self.pressed = true
      pointer.pressed(key, true)
    elseif event.kind == "up" then
      local was_pressed = self.pressed
      self.pressed = false
      pointer.pressed(key, false)
      local item = self.represented
      if was_pressed and eligible ~= false and event.inside == true and item ~= nil and item.on_click ~= nil then
        -- The item is told where in itself the release was (UI pixels), for an item with several places to press; most ignore it.
        local at_x, at_y = nil, nil
        local cards_now = self.cards
        local unmoved = cards_now.items[index] == item and top_of(cards_now, index) == self.top
          and cards_now.scroll_offset == self.scroll
        if unmoved and type(event.x) == "number" and type(event.y) == "number" then
          at_x, at_y = item_point(cards_now, index, event.x, event.y)
        end
        item.on_click(at_x, at_y)
      end
    elseif event.kind == "cancel" then
      self.pressed = false
      pointer.pressed(key, false)
    end
  end
  function widget:functional()
    local item = self.represented
    return item ~= nil and item.on_click ~= nil
  end
  function widget:on_overflow()
    if self.pressed then
      self.pressed = false
      pointer.pressed(key, false)
    end
  end
  function widget:on_hover() end
  tooltip.attach(key, function(x, y)
    if self.closed then return nil end
    local item = self.items[index]
    if item == nil or type(item.tooltip) ~= "function" then return nil end
    local at_x, at_y = item_point(self, index, x, y)
    if at_x == nil then return nil end
    -- An item may give `tooltip_pinned`: its tooltip as it is wherever the stack has put the item later, or whether the stack is still there
    -- (`tooltip.refresh` reads it for a tooltip opened over the item).
    local content, part = item.tooltip(at_x, at_y)
    local pinned = item.tooltip_pinned
    if pinned == nil then return content, part end
    return content, part, function() return pinned(at_x, at_y) end, item.subject
  end)
  widget.cards = self
  return widget
end

local function sync(self, redraw)
  if self.closed then return end
  if redraw then destroy_views(self) end
  self.generation = self.generation + 1
  local first, last = visible(self)
  local before, kept = self.widgets, {}
  self.widgets = {}
  if first ~= nil then
    for index = first, last do
      local widget, identity = before[index], self.items[index].identity
      if widget ~= nil and identity ~= nil and widget.represented.identity == identity
        and widget.top == top_of(self, index) and widget.scroll == self.scroll_offset then
        self.widgets[index] = widget
        kept[widget.key] = true
      end
    end
  end
  clear_hits(self, kept)
  local wanted = {}
  if first ~= nil then
    for index = first, last do
      wanted[index] = true
      if self.views[index] == nil then
        local item = self.items[index]
        local top = top_of(self, index)
        local view = item.draw(self.group, 0, top, self.row_w)
        if view ~= nil and type(view) ~= "table" then error("cards: draw must return a view or nil", 2) end
        self.views[index] = view or {}
      end
      local widget = self.widgets[index]
      local key = widget ~= nil and widget.key or self.base .. "_item_" .. self.generation .. "_" .. index
      self.item_keys[key] = true
      render.set_hit(key, {{x = 0, y = top_of(self, index), width = self.row_w, height = self.items[index].height * P}}, self.group)
      -- What the item stood for when it was drawn (CK-381): hung on its region, so a button event routed against it keeps it.
      if (widget ~= nil or self.items[index].tag ~= nil) and not pcall(render.set_hit_tag, key, self.items[index].tag) then
        pcall(render.set_hit_tag, key, nil)
      end
      if widget ~= nil then
        widget.represented = self.items[index]
      else
        self.widgets[index] = item_widget(self, index, key)
        pointer.register(key, self.widgets[index], self.window)
      end
      -- An item's view may hold widgets drawn over the item (`raise_hits`, CK-305): their regions go above the item's own.
      local view = self.views[index]
      if view.raise_hits ~= nil then view:raise_hits() end
    end
  end
  local stale = {}
  for index in pairs(self.views) do if not wanted[index] then stale[#stale + 1] = index end end
  table.sort(stale)
  for _, index in ipairs(stale) do
    local view = self.views[index]
    if view ~= nil and view.destroy ~= nil then view:destroy() end
    self.views[index] = nil
  end
end

local function place(self)
  if self.closed or self.origin_x == nil then return end
  self.bar:place(self.origin_x + self.x + math.max(0, self.width - scrollbar.WIDTH), self.origin_y + self.y, self.content_clip)
  local x, y = self.origin_x + self.x, self.origin_y + self.y - ui.snap(self.scroll_offset)
  if x ~= self.shown_x or y ~= self.shown_y then
    render.set_group_offset(self.group, x, y)
    self.shown_x, self.shown_y = x, y
  end
  local left = math.max(self.origin_x + self.x, self.content_clip.x)
  local top = math.max(self.origin_y + self.y, self.content_clip.y)
  local right = math.min(self.origin_x + self.x + self.width, self.content_clip.x + self.content_clip.width)
  local bottom = math.min(self.origin_y + self.y + self.height, self.content_clip.y + self.content_clip.height)
  if right <= left or bottom <= top then
    if self.shown_visible ~= false then render.set_group_visible(self.group, false); self.shown_visible = false end
    return
  end
  if left ~= self.clip_left or top ~= self.clip_top or right ~= self.clip_right or bottom ~= self.clip_bottom then
    render.set_group_clip(self.group, {x = left, y = top, width = right - left, height = bottom - top})
    self.clip_left, self.clip_top, self.clip_right, self.clip_bottom = left, top, right, bottom
  end
  if self.shown_visible ~= true then render.set_group_visible(self.group, true); self.shown_visible = true end
end

function cards.new(spec)
  if type(spec) ~= "table" then error("cards.new: expected one table", 2) end
  local window = spec.window
  if type(window) ~= "table" or window.attach == nil or window.closed then error("cards.new: window must be open", 2) end
  for _, key in ipairs({"x", "y", "width", "height"}) do
    if not finite(spec[key]) or ((key == "width" or key == "height") and spec[key] < 0) then
      error("cards.new: " .. key .. " must be a finite non-negative number", 2)
    end
  end
  if spec.width <= 0 then error("cards.new: width must be positive", 2) end
  if spec.gap ~= 1 and spec.gap ~= 3 then error("cards.new: gap must be 1 or 3 UI pixels", 2) end
  local self = setmetatable({
    window = window, x = ui.snap(spec.x), y = ui.snap(spec.y), width = ui.snap_size(spec.width), height = ui.snap_size(spec.height),
    gap = spec.gap, items = checked_items(spec.items), scroll_offset = 0, views = {}, item_keys = {}, widgets = {}, generation = 0, closed = false,
    base = ui.key("cards"),
  }, cards)
  self.group = ui.create_group()
  self.bar = scrollbar.new{window = window, owner = {
    scroll = function() return ui.snap(self.scroll_offset) end,
    set_scroll = function(pos) self:set_pos(pos) end,
    wheel = function(event) self:scroll(event) end,
  }}
  measure(self)
  self.area_key = self.base .. "_area"
  self.groups = {self.group, self.bar.group}
  self.area_widget = {}
  function self.area_widget:on_event(event)
    if event.kind == "scroll" then self.cards:scroll(event) end
  end
  function self.area_widget:on_hover() end
  self.area_widget.cards = self
  render.set_hit(self.area_key, {{x = self.x, y = self.y, width = self.width, height = self.height}}, window.content)
  pointer.register(self.area_key, self.area_widget, window)
  window:attach(self)
  self.theme_outline = theme.kind(window.kind).outline
  theme.watch(self, function(item)
    local outline = theme.kind(item.window.kind).outline
    if outline ~= item.theme_outline then
      item.theme_outline = outline
      sync(item, true)
    end
  end)
  self.bar:update(self.height, self.content_height, ui.snap(self.scroll_offset))
  sync(self, false)
  return self
end

function cards:layout(origin_x, origin_y, content_clip)
  self.origin_x, self.origin_y, self.content_clip = origin_x, origin_y, content_clip
  place(self)
end

function cards:scroll(event)
  if self.closed then return end
  local amount = event.amount or 0
  local step = event.unit == "lines" and 13 * P or 1
  self:set_pos(self.scroll_offset - amount * step)
end

function cards:set_pos(position)
  if not finite(position) then error("cards:set_pos: position must be finite", 2) end
  local next_scroll = math.max(0, math.min(position, max_scroll(self)))
  if next_scroll ~= self.scroll_offset then
    self.scroll_offset = next_scroll
    place(self)
    self.bar:update(self.height, self.content_height, ui.snap(self.scroll_offset))
    sync(self, false)
  end
end

function cards:scroll_position()
  return self.scroll_offset
end

-- Whether the stack is scrolled as far as it goes (a stack that fits is at its end).
function cards:at_end()
  return self.scroll_offset >= max_scroll(self)
end

-- Scrolls as far as the stack goes.
function cards:scroll_to_end()
  self:set_pos(max_scroll(self))
end

function cards:set_items(items, gap)
  if self.closed then return end
  if gap ~= nil then
    if gap ~= 1 and gap ~= 3 then error("cards:set_items: gap must be 1 or 3", 2) end
    self.gap = gap
  end
  self.items = checked_items(items)
  measure(self)
  self.scroll_offset = math.max(0, math.min(self.scroll_offset, max_scroll(self)))
  place(self)
  self.bar:update(self.height, self.content_height, ui.snap(self.scroll_offset))
  sync(self, true)
end

function cards:destroy()
  if self.closed then return end
  self.closed = true
  theme.unwatch(self)
  clear_hits(self, {})
  destroy_views(self)
  render.set_hit(self.area_key, nil, self.window.content)
  pointer.unregister(self.area_key)
  self.bar:destroy()
  render.destroy_group(self.group)
  self.window:detach(self)
end

return cards
