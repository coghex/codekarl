-- Full-screen contracts window opened from the pop panel's contracts arrow button (CK-476 r7 §2).
--
-- Shows every active contract for that pop as parchment tiles with a ruled border, ink text and icon, clipped other place,
-- fixed-term completion bar or "no fixed end", and red corner when in arrears, paired with the standard list bar at the bottom.
local ui = require("lib.ui")
local windows = require("lib.window")
local cards = require("lib.cards")
local listbar = require("lib.listbar")
local draw = require("lib.draw")
local theme = require("lib.theme")
local place_names = require("lib.place_names")
local pointer = require("lib.pointer")
local relations = require("lib.character_relations")
local docs = require("lib.contract_document")

local P = ui.P
local TILE_W = 68
local TILE_H = 68
local TILE_GAP = 6
local HEADER_H = 14
local BAR_RESERVE = 20

local contracts_window = {}
local env = {view = nil}
local current = nil

local SORTS = {
  {key = "kind", label = "kind", first = "ascending"},
  {key = "other_side", label = "other side", first = "ascending"},
  {key = "term_done", label = "term done", first = "descending"},
  {key = "arrears", label = "arrears", first = "descending"},
}

local GROUPS = {
  {key = "kind", label = "kind"},
  {key = "side", label = "side"},
  {key = "arrears", label = "arrears", fixed = {"in_arrears", "on_time"}},
}

local function window_geometry()
  local vw = env.view ~= nil and env.view.width or 800
  local vh = env.view ~= nil and env.view.height or 600
  return ui.snap_size(vw), ui.snap_size(vh)
end

local function fill_of(part, whole, width)
  if whole <= 0 then return 0 end
  local clamped = math.max(0, math.min(part, whole))
  return (width * clamped * 2 + whole) // (2 * whole)
end

local function kind_colour(kind)
  local ok, colour = pcall(theme.colour, "pop_" .. tostring(kind))
  if ok and colour ~= nil then return colour end
  return theme.colour("text")
end

-- Encodes fixed-term fraction above 1e10 and open-ended contracts below 1e9 (smaller value = newer made date)
-- so descending `term_done` places fixed-term contracts first and open-ended contracts after them, oldest start first.
local function term_sort_value(c)
  if not c.open_ended and type(c.duration_periods) == "number" and c.duration_periods > 0 then
    local ratio = math.max(0, math.min(1, (c.elapsed_periods or 0) / c.duration_periods))
    return 10000000000 + math.floor(ratio * 1000000 + 0.5)
  end
  local made = c.made or {year = 0, month = 1, day = 1}
  local days = (made.year * 13 + made.month) * 32 + made.day
  return 1000000000 - days
end

local function make_rows(contracts)
  local rows = {}
  for _, c in ipairs(contracts) do
    local my_side = c.parties[(c.pop_side or 0) + 1]
    local other = c.parties[(1 - (c.pop_side or 0)) + 1]
    local kind_name = docs.kind_label(c.kind)
    local other_place = docs.place_label(other.place)
    rows[#rows + 1] = {
      contract = c,
      sort = {
        kind = kind_name,
        other_side = other.side .. " " .. other.pop_kind .. " " .. other_place,
        term_done = term_sort_value(c),
        arrears = c.in_arrears and 1 or 0,
      },
      filter = {
        kind = kind_name,
        side = my_side.side,
        arrears = c.in_arrears and "in_arrears" or "on_time",
      },
    }
  end
  return rows
end

local function tile_words(title, max_w)
  if draw.width(title, "small") <= max_w then return {title} end
  local space = title:find(" ", 1, true)
  if space == nil then return {draw.clip(title, max_w, "small")} end
  local first = title:sub(1, space - 1)
  local rest = title:sub(space + 1)
  return {draw.clip(first, max_w, "small"), draw.clip(rest, max_w, "small")}
end

local function draw_tile(result, group, tx, ty, c, self, hits)
  local paper = theme.colour("parchment")
  local edge = theme.colour("parchment_edge")
  local ink = theme.colour("ink")
  local ink_dim = theme.colour("ink_dim")
  local ink_red = theme.colour("ink_red")

  draw.frame(result, group, tx, ty, TILE_W, TILE_H, paper, edge)
  -- Inner ruled border at 3 UI px inset (make_contracts_views_r2.py).
  draw.rect(result, group, tx + 3, ty + 3, TILE_W - 6, 1, edge)
  draw.rect(result, group, tx + 3, ty + TILE_H - 4, TILE_W - 6, 1, edge)
  draw.rect(result, group, tx + 3, ty + 3, 1, TILE_H - 6, edge)
  draw.rect(result, group, tx + TILE_W - 4, ty + 3, 1, TILE_H - 6, edge)

  local quad = render.create_quad{
    texture = ui.texture(docs.icon_texture(c.icon)),
    x = (tx + (TILE_W - 9) // 2) * P,
    y = (ty + 6) * P,
    width = 9 * P,
    height = 11 * P,
    group = group,
    tint = ink,
  }
  result:add({destroy = function() render.destroy_quad(quad) end})

  if c.in_arrears then
    draw.rect(result, group, tx + TILE_W - 8, ty + 5, 3, 3, ink_red)
  end

  local title = docs.kind_label(c.kind)
  local lines = tile_words(title, TILE_W - 8)
  for index, line in ipairs(lines) do
    local w = draw.width(line, "small")
    draw.text(result, group, tx + (TILE_W - w) // 2, ty + 19 + (index - 1) * 9, line, ink, "small")
  end

  local other = c.parties[(1 - (c.pop_side or 0)) + 1]
  local place_str = draw.clip(docs.place_label(other.place), TILE_W - 8, "small")
  draw.text(result, group, tx + (TILE_W - draw.width(place_str, "small")) // 2, ty + 40, place_str, ink_dim, "small")

  local by = ty + TILE_H - 12
  if c.open_ended or type(c.duration_periods) ~= "number" or c.duration_periods <= 0 then
    local label = "no fixed end"
    draw.text(result, group, tx + (TILE_W - draw.width(label, "small")) // 2, by - 1, label, ink_dim, "small")
  else
    local bar_w = TILE_W - 14
    draw.rect(result, group, tx + 7, by, bar_w, 3, edge)
    local fill = fill_of(c.elapsed_periods or 0, c.duration_periods, bar_w)
    if fill > 0 then
      draw.rect(result, group, tx + 7, by, fill, 3, ink)
    end
  end

  hits[#hits + 1] = {
    part = "tile_" .. c.number,
    x = tx,
    y = 0,
    width = TILE_W,
    height = TILE_H,
    tip = function() return docs.tooltip(c) end,
    open = function()
      pointer.defer(function()
        docs.open{
          contract = c,
          revision = self.revision,
          world = self.world,
          place = self.place,
          pop_id = self.pop_id,
        }
      end)
    end,
  }
end

local function update_header(self)
  self.header_result:destroy()
  self.header_result = draw.view()
  local place_name = docs.place_label(self.place)
  local count = #self.contracts
  local word = count == 1 and "contract" or "contracts"
  self.window:set_title(self.pop_kind .. " at " .. place_name .. " · " .. count .. " " .. word)
  draw.text(self.header_result, self.window.content, 4, 2, {
    {text = self.pop_kind, colour = kind_colour(self.pop_kind)},
    {text = " at ", colour = theme.colour("text")},
    {text = place_name, colour = theme.colour("term")},
    {text = " · ", colour = theme.colour("dim")},
    {text = tostring(count), colour = theme.colour("number")},
    {text = " " .. word, colour = theme.colour("text")},
  })
  local bar_y = self.window.content_height // P - BAR_RESERVE
  draw.rect(self.header_result, self.window.content, 0, bar_y, self.window.content_width // P, 1, theme.colour("track"))
end

local function render_tiles(self)
  if self.window == nil or self.window.closed then return end
  update_header(self)
  local rows = make_rows(self.contracts)
  local shown = self.bar:view(rows)
  local content_w = self.window.content_width // P
  local avail_w = content_w - 10
  local cols = math.max(1, (avail_w + TILE_GAP) // (TILE_W + TILE_GAP))
  local items = {}
  local kit = {
    section = function(_, draw_fn)
      return {
        height = TILE_H + 3,
        draw = function(group, _, y)
          local result = draw.view()
          draw_fn(result, group, y // P)
          return result
        end,
      }
    end,
  }
  for start_idx = 1, #shown, cols do
    local slice = {}
    for col = 0, cols - 1 do
      local entry = shown[start_idx + col]
      if entry ~= nil then slice[#slice + 1] = entry.contract end
    end
    items[#items + 1] = relations.item_of(kit, TILE_H + 3, function(result, group, y, _, hits)
      for col, c in ipairs(slice) do
        draw_tile(result, group, 4 + (col - 1) * (TILE_W + TILE_GAP), y, c, self, hits)
      end
    end)
  end
  local stack_h = math.max(24 * P, self.window.content_height - (HEADER_H + BAR_RESERVE + 2) * P)
  if self.stack ~= nil and not self.stack.closed then
    local scroll = self.stack:scroll_position()
    self.stack:set_items(items, 3)
    self.stack:set_pos(scroll)
  else
    self.stack = cards.new{
      window = self.window, x = 0, y = HEADER_H * P, width = self.window.content_width, height = stack_h, gap = 3, items = items,
    }
  end
end

-- `pop_id` is the text the host gives, or nil for no pop: then the slot is all there is to go by.
local function find_pop_in_game(pop_id, hint_place, hint_slot, revision)
  if game == nil or game.place == nil then return nil end
  if hint_place ~= nil then
    local ok, place = pcall(game.place, hint_place, revision)
    if ok and place ~= nil then
      for _, pop in ipairs(place.pops or {}) do
        if pop_id ~= nil and pop.id == pop_id then return pop, hint_place end
      end
      if hint_slot ~= nil and place.pops[hint_slot + 1] ~= nil and pop_id == nil then
        return place.pops[hint_slot + 1], hint_place
      end
    end
  end
  if game.places ~= nil and pop_id ~= nil then
    local ok, places = pcall(game.places)
    if ok and places ~= nil then
      for _, row in ipairs(places) do
        local p_ok, place = pcall(game.place, row.id, revision)
        if p_ok and place ~= nil then
          for _, pop in ipairs(place.pops or {}) do
            if pop.id == pop_id then return pop, row.id end
          end
        end
      end
    end
  end
  return nil
end

function contracts_window.init(spec)
  env.view = spec.view
end

function contracts_window.current()
  if current ~= nil and current.window ~= nil and not current.window.closed then return current end
  return nil
end

function contracts_window.close_all()
  if current ~= nil and current.window ~= nil and not current.window.closed then
    current.window:close()
  end
  current = nil
end

function contracts_window.refresh(time)
  if current == nil or current.window == nil or current.window.closed then return end
  if time == nil then return end
  local world = time.world or 0
  if current.world ~= nil and world ~= current.world then
    contracts_window.close_all()
    return
  end
  local revision = time.economy_revision
  if revision ~= nil and revision ~= current.revision then
    local pop, new_place = find_pop_in_game(current.pop_id, current.place, current.slot, revision)
    if pop ~= nil then
      current.pop_kind = pop.kind
      current.place = new_place
      current.contracts = pop.contracts or {}
      current.revision = revision
      render_tiles(current)
    elseif current.place ~= nil and pcall(game.place, current.place, revision) then
      contracts_window.close_all()
    end
  end
end

function contracts_window.relabel()
  if current ~= nil and current.window ~= nil and not current.window.closed then
    render_tiles(current)
  end
end

function contracts_window.fit()
  if current == nil or current.window == nil or current.window.closed then return end
  local w, h = window_geometry()
  local scroll = current.stack ~= nil and not current.stack.closed and current.stack:scroll_position() or 0
  if current.stack ~= nil and not current.stack.closed then current.stack:destroy() end
  current.stack = nil
  current.window:set_outer_size(w, h)
  render_tiles(current)
  if current.stack ~= nil then current.stack:set_pos(scroll) end
end

function contracts_window.open(spec)
  if current ~= nil and current.window ~= nil and not current.window.closed then
    if current.pop_id ~= nil and current.pop_id == (spec.pop and spec.pop.id or spec.pop_id)
      and current.place == spec.place and current.world == spec.world then
      current.window:raise()
      return current
    end
    current.window:close()
  end
  local pop = spec.pop or {}
  local w, h = window_geometry()
  local self = {
    pop_id = pop.id or spec.pop_id,
    pop_kind = pop.kind or spec.pop_kind or "pop",
    place = spec.place,
    slot = spec.slot,
    revision = spec.revision,
    world = spec.world,
    contracts = pop.contracts or spec.contracts or {},
    header_result = draw.view(),
  }
  local created
  created = windows.new{
    title = "",
    clip_title = true,
    draggable = false,
    kind = "social",
    outer_width = w,
    outer_height = h,
    x = 0,
    y = 0,
    on_close = function()
      self.header_result = nil
      self.stack = nil
      self.bar = nil
      if current == self then current = nil end
    end,
  }
  self.window = created
  self.bar = listbar.new{
    window = created,
    sorts = SORTS,
    groups = GROUPS,
    on_change = function() render_tiles(self) end,
  }
  current = self
  function self:close()
    if self.window ~= nil and not self.window.closed then self.window:close() end
  end
  render_tiles(self)
  windows.restack()
  return self
end

return contracts_window
