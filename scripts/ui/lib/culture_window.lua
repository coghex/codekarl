-- The culture window (CK-463, spec r4): one window for each culture, opened from the culture's name on a pop card, a pop's row or detail, or
-- the ledger. Its `goods` tab lists every good grouped by the category tree, with the culture's taste for it (a bar
-- from the floor to the ceiling with a tick at 1.0, and an arrow for what the last January did to it), the progress of a good it is
-- learning, and the date the good arrived. A list bar (CK-295) at the bottom filters by status (adopted, introduced, not present) and tag
-- and sorts by name, taste, base price and arrival, within each category branch. Its status tab shows the inherited profile and wanted levels.
--
-- **The data path.** The window reads `game.culture(id, revision)`, the immutable view of one culture at a revision `game_time` carried
-- (`culture.refresh`), and never anything live. The numbers live in the tooltips (owner r135).
local ui = require("lib.ui")
local windows = require("lib.window")
local lists = require("lib.list")
local tabs = require("lib.tabs")
local listbar = require("lib.listbar")
local text = require("lib.text")
local theme = require("lib.theme")
local tooltip = require("lib.tooltip")
local place_names = require("lib.place_names")

local P = ui.P

local culture = {}

-- The window's rows, in UI pixels.
local BAR_WIDTH = 62
local INDENT = 8
local HEADER_ROWS = 3
local ROW_PIXELS = 13
local STAGGER = 16

-- The states of a good for a culture (CK-463 sections 1.8 and 3.3a) and what the status filter shows of them: the three values are fixed.
local STATUSES = {"adopted", "introduced", "not_present"}
local SORTS = {
  {key = "name", label = "name", first = "ascending"},
  {key = "taste", label = "taste", first = "descending"},
  {key = "base_price", label = "base price", first = "ascending"},
  {key = "arrival", label = "arrival", first = "ascending"},
}
local GROUPS = {
  {key = "status", label = "status", fixed = STATUSES},
  {key = "tag", label = "tag"},
}
-- The window opens with adopted and introduced ticked, so the list stays short as goods grow (r173, CK-304's starting ticks).
local STARTING_TICKS = {{group = "status", value = "adopted"}, {group = "status", value = "introduced"}}

local SOURCES = {
  start = "at the start",
  start_by_data = "at the start (historical date)",
  introduced = "introduced",
  adopted_by_use = "adopted by use",
  adopted_by_event = "adopted by event",
}

local env = {view = nil, revision = nil, world = nil}
local open_windows = {}
local order = {}

-- ---------------------------------------------------------------------------------------------------------------------------------
-- Words and numbers
-- ---------------------------------------------------------------------------------------------------------------------------------

local GOOD_NAMES = {peas_beans = "peas and beans"}

local function title_of(id)
  local entry = glossary ~= nil and glossary.entry(id) or nil
  if entry ~= nil and entry.title ~= nil then return entry.title end
  return GOOD_NAMES[id] or (id:gsub("_", " "))
end

-- 184200 as "184,200".
local function thousands(value)
  local digits = tostring(math.floor(value))
  local out = digits:reverse():gsub("(%d%d%d)", "%1,"):reverse()
  return (out:gsub("^,", ""))
end

-- A share in parts per million as a percentage with at most one decimal ("30%", "33.3%").
local function percent(ppm)
  local tenths = math.floor(ppm / 1000 + 0.5)
  if tenths % 10 == 0 then return (tenths // 10) .. "%" end
  return string.format("%d.%d%%", tenths // 10, tenths % 10)
end

-- A taste factor in thousandths as "1.25".
local function factor_text(pm)
  return (string.format("%.2f", pm / 1000))
end

local function arrival_text(arrival)
  if arrival.prehistoric then return ">0 BC" end
  return arrival.year .. " AD"
end

-- A text cut to `width` points, keeping whole characters.
local function clip(value, width)
  if width <= 0 then return "" end
  if font.layout(value).width <= width then return value end
  local count = utf8.len(value) or 0
  while count > 0 do
    local boundary = utf8.offset(value, count + 1)
    local prefix = boundary ~= nil and value:sub(1, boundary - 1) or value
    if font.layout(prefix .. "..").width <= width then return prefix .. ".." end
    count = count - 1
  end
  return ".."
end

-- ---------------------------------------------------------------------------------------------------------------------------------
-- What a good is, and its tooltips
-- ---------------------------------------------------------------------------------------------------------------------------------

local function status_of(good)
  if good.known then return "adopted" end
  if good.arrival then return "introduced" end
  return "not_present"
end

local function place_list(ids)
  local names = {}
  for _, id in ipairs(ids) do names[#names + 1] = place_names.name_of(id) end
  return table.concat(names, ", ")
end

-- The taste tooltip (section 3.4): the factor and its limits, then the last January comparison, or why there is none.
local function taste_tip(data, good)
  local lines = {
    title_of(good.good) .. ": taste " .. factor_text(good.factor_pm),
    "from " .. factor_text(data.floor_pm) .. " to " .. factor_text(data.ceiling_pm) .. ", 1.00 is a taste neither for nor against",
  }
  local comparison = good.comparison
  if comparison then
    local verb = comparison.outcome == "rose" and "so the taste rose" or (comparison.outcome == "fell" and "so the taste fell" or "so the taste held")
    lines[#lines + 1] = "on 1 January " .. comparison.year .. ", " .. percent(comparison.use_ppm) .. " of the culture's use by value across its profiles,"
    lines[#lines + 1] = "against " .. percent(comparison.want_ppm) .. " of its want, " .. verb
    if good.skipped_year then lines[#lines + 1] = "1 January " .. good.skipped_year .. " could not be compared: it was skipped" end
  elseif good.skipped_year then
    lines[#lines + 1] = "not yet compared (1 January " .. good.skipped_year .. " was skipped)"
  else
    lines[#lines + 1] = "not yet compared"
  end
  return lines
end

local MONTHS = {"January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"}

-- When the saved sample was counted: "in September 768", or "at the opening" for the first sample before any month.
local function sample_date(sample)
  if sample.month == nil or sample.month < 1 or sample.month > 12 then return "at the opening" end
  return "in " .. MONTHS[sample.month] .. " " .. sample.year
end

-- The progress tooltip: this year's use against the target from the saved sample, the rule, and where pops are trying it now.
local function progress_tip(data, good)
  local lines = {title_of(good.good) .. ": being learned"}
  if data.sample.people == 0 then
    lines[#lines + 1] = "the culture has no people and cannot adopt it"
  else
    lines[#lines + 1] = "used this year: " .. string.format("%.1f", good.used_milli / 1000) .. " of " .. good.target_units
    lines[#lines + 1] = "the target is a share of the people (" .. thousands(data.sample.people) .. " counted " .. sample_date(data.sample)
      .. "), checked on the 1st of each month"
  end
  lines[#lines + 1] = "the next 1st counts the people again"
  if #good.trial_places > 0 then
    lines[#lines + 1] = "being tried now at " .. place_list(good.trial_places)
  else
    lines[#lines + 1] = "no pop is trying it now"
  end
  lines[#lines + 1] = "the count starts again on 1 January"
  return lines
end

-- The arrival tooltip, on the name: the date and what set it.
local function arrival_tip(good)
  if not good.arrival then
    return {title_of(good.good) .. " has not reached the culture"}
  end
  return {
    title_of(good.good) .. ": arrived " .. arrival_text(good.arrival),
    SOURCES[good.arrival.source] or good.arrival.source,
  }
end

local function branch_tip(name, stats)
  return {
    name,
    "adopted " .. stats.adopted .. ", introduced " .. stats.introduced .. ", not present " .. stats.not_present,
  }
end

-- ---------------------------------------------------------------------------------------------------------------------------------
-- The rows
-- ---------------------------------------------------------------------------------------------------------------------------------

-- The bar's rows for one culture's goods: each keeps the good and its place in the data, with the keys the bar sorts and filters by.
local function bar_rows(data)
  local rows = {}
  for index, good in ipairs(data.goods) do
    local arrival_key = nil
    if good.arrival then arrival_key = good.arrival.prehistoric and 0 or good.arrival.year end
    local status = status_of(good)
    rows[index] = {
      good = good,
      index = index,
      status = status,
      sort = {
        name = title_of(good.good),
        -- Goods being learned and goods not present have no taste: they sort below the adopted ones either way.
        taste = good.known and good.factor_pm or nil,
        base_price = good.base,
        arrival = arrival_key,
      },
      filter = {status = status, tag = good.tags},
    }
  end
  return rows
end

-- The category tree of the goods the bar lets through, each branch's goods in the bar's order, and every branch's status counts over all of
-- the culture's goods (the filter does not change what a category tooltip counts).
local function build_tree(shown, all)
  local root = {id = nil, rank = 0, children = {}, by_id = {}, goods = {}, count = 0}
  local function walk(row, visit)
    local good = row.good
    local node, key = root, ""
    for depth, id in ipairs(good.path) do
      key = depth == 1 and id or key .. "/" .. id
      local child = node.by_id[id]
      if child == nil then
        child = {id = id, key = key, rank = good.path_ranks[depth] or math.huge, children = {}, by_id = {}, goods = {}, count = 0,
          stats = {adopted = 0, introduced = 0, not_present = 0}}
        node.by_id[id] = child
        node.children[#node.children + 1] = child
      end
      node = child
      visit(node)
    end
    return node
  end
  for _, row in ipairs(all) do
    walk(row, function(node) node.stats[row.status] = node.stats[row.status] + 1 end)
  end
  for _, row in ipairs(shown) do
    local leaf = walk(row, function(node) node.count = node.count + 1 end)
    leaf.goods[#leaf.goods + 1] = row
  end
  local function order_children(node)
    table.sort(node.children, function(a, b)
      if a.rank ~= b.rank then return a.rank < b.rank end
      return a.id < b.id
    end)
    for _, child in ipairs(node.children) do order_children(child) end
  end
  order_children(root)
  return root
end

local function layout_columns(width, by_arrival)
  local right = width // P
  local bar_x = right - BAR_WIDTH - 3
  return {right = right, bar_x = bar_x, arrow_x = bar_x - 12, new_x = bar_x - 4, arrival_x = bar_x - 4}
end

local function good_row(self, data, row, depth, columns, by_arrival)
  local good = row.good
  local known, learning = good.known, (not good.known) and good.arrival
  local dim = theme.colour("dim")
  local name_x = 1 + depth * INDENT
  local cells = {{
    -- The room before the arrow, "new" and arrival: the arrival column and "new" need more of it.
    text = clip(title_of(good.good), math.max(0, columns.bar_x - name_x - (by_arrival and 58 or 30))),
    x = name_x, align = "left", colour = known and theme.colour("term") or dim,
  }}
  -- A January that could not compare the good shows no arrow (section 3.2); the tooltip keeps the earlier comparison.
  if not by_arrival and known and good.comparison and not good.skipped_year
    and (good.comparison.outcome == "rose" or good.comparison.outcome == "fell") then
    local rose = good.comparison.outcome == "rose"
    cells[#cells + 1] = {text = rose and "^" or "v", x = columns.arrow_x, align = "left",
      colour = rose and theme.colour("number") or theme.colour("over_limit")}
  end
  local arrival_x = columns.arrival_x
  if learning then
    cells[#cells + 1] = {text = "new", x = columns.new_x, align = "right", colour = theme.colour("term")}
    arrival_x = columns.new_x - font.layout("new").width // P - 4
  end
  if by_arrival and good.arrival then
    cells[#cells + 1] = {text = arrival_text(good.arrival), x = arrival_x, align = "right", colour = dim}
  end
  local item = {cells = cells, tag = {culture_good = good.good}}
  -- The rules allow either bound at 1.0 (and both, a span of nothing): the tick stays on the track and the fill inside it.
  local span = math.max(1, data.ceiling_pm - data.floor_pm)
  local function along(pm) return math.max(0, math.min(1, (pm - data.floor_pm) / span)) end
  if known then
    item.bar = {mode = "taste", x = columns.bar_x, width = BAR_WIDTH, tick = along(1000), value = along(good.factor_pm),
      colour = good.factor_pm >= 1000 and theme.colour("number") or theme.colour("over_limit")}
  elseif learning then
    local target = good.target_units * 1000
    item.bar = {mode = "progress", x = columns.bar_x, width = BAR_WIDTH,
      value = target > 0 and math.min(1, good.used_milli / target) or 0, colour = theme.colour("term")}
  end
  item.tooltip = function(_, _, cell)
    if cell == 1 or cell == nil then return arrival_tip(good), "arrival" end
    if learning and type(cell) == "number" and cells[cell] ~= nil and cells[cell].text == "new" then
      return tooltip.explanation("new"), "new"
    end
    if known then return taste_tip(data, good), "taste" end
    if learning then return progress_tip(data, good), "progress" end
    return arrival_tip(good), "arrival"
  end
  return item
end

-- The rows of the list for the tree: a header, then each branch (a caret row and, when it is open, its sub-branches and goods).
local function list_rows(self, data, tree, columns, by_arrival)
  local rows = {}
  local dim = theme.colour("dim")
  local header = {{text = "good", x = 16, align = "left", colour = dim}}
  if by_arrival then header[#header + 1] = {text = "arrival", x = columns.arrival_x, align = "right", colour = dim} end
  header[#header + 1] = {text = "taste", x = columns.bar_x, align = "left", colour = dim}
  rows[#rows + 1] = {cells = header, tooltip = function(_, _, cell)
    local text_of = cell ~= nil and type(cell) == "number" and header[cell] ~= nil and header[cell].text or nil
    if text_of == "arrival" or text_of == "taste" then return tooltip.explanation(text_of), text_of end
    return nil
  end}
  local function append(node, depth)
    local open = self.closed[node.key] ~= true
    local caret = open and "v " or "> "
    local name = title_of(node.id)
    rows[#rows + 1] = {
      cells = {{text = caret .. name .. " (" .. node.count .. ")", x = 1 + depth * INDENT, align = "left",
        colour = depth == 0 and theme.colour("lock") or dim}},
      tag = {culture_branch = node.key},
      tooltip = function() return branch_tip(name, node.stats), "branch" end,
    }
    if not open then return end
    for _, child in ipairs(node.children) do
      if child.count > 0 then append(child, depth + 1) end
    end
    for _, row in ipairs(node.goods) do rows[#rows + 1] = good_row(self, data, row, depth + 1, columns, by_arrival) end
  end
  for _, child in ipairs(tree.children) do
    if child.count > 0 then append(child, 0) end
  end
  return rows
end

-- ---------------------------------------------------------------------------------------------------------------------------------
-- The window
-- ---------------------------------------------------------------------------------------------------------------------------------

local function is_open(self)
  return self.window ~= nil and not self.window.closed
end

local function fetch(self)
  if env.revision == nil or env.revision == 0 or game.culture == nil then return nil, "economy: not published yet" end
  local ok, data = pcall(game.culture, self.id, env.revision)
  if not ok then return nil, tostring(data) end
  return data
end

local function destroy_header(self)
  for _, line in ipairs(self.header) do text.destroy(line) end
  for _, quad in ipairs(self.header_quads) do render.destroy_quad(quad) end
  self.header, self.header_quads = {}, {}
  if self.header_list ~= nil and not self.header_list.closed then self.header_list:destroy() end
  self.header_list = nil
end

-- The header (section 2.3): the culture's name in gold and its superculture, then its language, people and places; and the "goods"
-- heading. Three rows of a small list that does not scroll, so that every term gives its explanation tooltip on hover.
local function header_items(data, heading)
  local dim, term, gold = theme.colour("dim"), theme.colour("term"), theme.colour("lock")
  local function width(value) return font.layout(value).width end
  local function explain(key)
    return function() return tooltip.explanation(key), key end
  end
  local function cell(content, x, colour) return {text = content, x = x, align = "left", colour = colour} end
  local name, of = title_of(data.id), "culture of the"
  local top = {cell(name, 1, gold), cell(of, 1 + width(name) + 4, dim),
    cell(title_of(data.superculture), 1 + width(name) + 4 + width(of) + 4, term)}
  local second_x = 1 + width(title_of(data.language)) + 5
  local people = thousands(data.people) .. " people"
  local places = data.places .. (data.places == 1 and " place" or " places")
  local second = {cell(title_of(data.language), 1, term), cell("·", second_x - 4, dim), cell(people, second_x + 3, dim),
    cell("at", second_x + 3 + width(people) + 4, dim), cell(places, second_x + 3 + width(people) + 4 + width("at") + 4, dim)}
  return {
    {cells = top, tooltip = function(_, _, index)
      if index == 1 then return tooltip.explanation(data.id), "culture_name" end
      if index == 2 then return tooltip.explanation("culture"), "culture" end
      if index == 3 then return tooltip.explanation(data.superculture), "superculture" end
    end},
    {cells = second, tooltip = function(_, _, index)
      if index == 1 then return tooltip.explanation(data.language), "language" end
      if index == 3 then
        return {thousands(data.people) .. " people", "the people of every pop of the culture, at all its places"}, "people"
      end
      if index == 5 then
        return {data.places .. (data.places == 1 and " place has" or " places have") .. " a pop of the culture"}, "places"
      end
    end},
    {cells = {cell(heading, 1, gold)}},
  }
end

local function draw_header(self, data)
  local heading_text = self.tab == "status" and "status" or "goods"
  local items = header_items(data, heading_text)
  local header_rows = self.tab == "status" and HEADER_ROWS + 1 or HEADER_ROWS
  if header_rows > HEADER_ROWS then items[#items + 1] = {cells = {}} end
  if self.header_list ~= nil and not self.header_list.closed and self.header_list.rows ~= header_rows then
    self.header_list:destroy(); self.header_list = nil
  end
  if self.header_list ~= nil and not self.header_list.closed then
    self.header_list:set_items(items)
  else
    self.header_list = lists.new{
      window = self.window, x = 0, y = 0, width = self.window.content_width, rows = header_rows, items = items,
      tooltips = true, numbers = true,
    }
  end
  -- The rule after the heading runs to the window's right edge, so it is made again for the width the window has now.
  for _, quad in ipairs(self.header_quads) do render.destroy_quad(quad) end
  local heading = font.layout(heading_text).width
  self.header_quads = {render.create_quad{texture = ui.texture("ui/theme/white.png"), x = (heading + 5) * P,
    y = (2 * ROW_PIXELS + 6) * P, width = math.max(P, self.window.content_width - (heading + 7) * P), height = P,
    group = self.window.content, tint = theme.colour("term")}}
  if self.tab == "status" and data.status then
    local colours = {cattle = "#bb8b54", horses = "#819dd0", land = "#80ad70", luxuries = "#bd85b9"}
    local start = 1
    local width = math.max(1, self.window.content_width // P - 2)
    local used = 0
    for _, part in ipairs(data.status.components) do
      local next_used = used + part.share_pm
      local x = width * used // 1000
      local size = width * next_used // 1000 - x
      if size > 0 then self.header_quads[#self.header_quads + 1] = render.create_quad{
        texture = ui.texture("ui/theme/white.png"), x = (start + x) * P, y = (3 * ROW_PIXELS + 3) * P,
        width = size * P, height = 3 * P, group = self.window.content, tint = colours[part.kind] or theme.colour("text")}
      end
      used = next_used
    end
  end
end

local STATUS_COLOURS = {cattle = "#bb8b54", horses = "#819dd0", land = "#80ad70", luxuries = "#bd85b9"}

local function status_rows(data, width)
  local function cell(content, x, colour) return {text = content, x = x, align = "left", colour = colour} end
  if not data.status then return {{cells = {cell("no status profile", 1, theme.colour("dim"))}}} end
  local status, rows = data.status, {}
  local dim, term, number = theme.colour("dim"), theme.colour("term"), theme.colour("number")
  for _, part in ipairs(status.components) do
    rows[#rows + 1] = {cells = {cell(part.kind, 1, STATUS_COLOURS[part.kind] or theme.colour("text")),
      cell(text.points_text(part.share_pm) .. "%", 55, theme.colour("number"))},
      tooltip = function() return {part.kind .. ": " .. text.points_text(part.share_pm) .. "% of full status",
        "profile from " .. status.source, table.concat(status.sources, ", ")}, "status_component" end}
  end
  local cattle, horses, land = width - 72, width - 48, width - 20
  rows[#rows + 1] = {cells = {cell("type", 1, dim), cell("wanted", 40, dim),
    cell("cattle", cattle, dim), cell("horses", horses, dim), cell("land", land, dim)}}
  for _, kind in ipairs(status.types) do
    local amounts = {}
    for _, amount in ipairs(kind.amounts) do amounts[amount.kind] = amount.value or "-" end
    local function shown(name) return kind.tracked and (amounts[name] or "-") or "-" end
    rows[#rows + 1] = {cells = {cell(kind.kind, 1, term), cell(shown("cattle"), cattle, number),
      cell(shown("horses"), horses, number), cell(shown("land"), land, number)},
      bar = {mode = "progress", x = 40, width = 30, value = kind.wanted_pm / 1000, colour = "#e0b84f"},
      tooltip = function() return {kind.kind .. " wants " .. text.points_text(kind.wanted_pm) .. "/100 status",
        kind.tracked and ("per person: cattle " .. shown("cattle") .. ", horses " .. shown("horses") ..
          ", land " .. shown("land")) or "status is not tracked for this type"}, "status_type" end}
  end
  return rows
end

local function ensure_bar(self)
  if self.bar ~= nil and not self.bar.closed then return end
  self.bar = listbar.new{
    window = self.window,
    sorts = SORTS,
    groups = GROUPS,
    ticked = STARTING_TICKS,
    on_change = function() culture.render(self, false) end,
  }
end

-- Makes the window show the data it has: the header, the bar and the list, keeping the scroll when `keep_scroll`.
function culture.render(self, keep_scroll)
  if not is_open(self) then return end
  local data, reason = fetch(self)
  if self.tab ~= "status" then ensure_bar(self) end
  if data == nil then
    destroy_header(self)
    local line = text.line(P, P, self.window.content, theme.colour("text"))
    text.set(line, reason)
    self.header[#self.header + 1] = line
    if self.list ~= nil and not self.list.closed then self.list:destroy(); self.list = nil end
    return
  end
  draw_header(self, data)
  if self.tab == "status" then
    if self.bar ~= nil then self.bar:destroy(); self.bar = nil end
    local rows = status_rows(data, self.window.content_width // P)
    local top = ((HEADER_ROWS + 1) * ROW_PIXELS + 2) * P
    local count = math.min(lists.MAX_ROWS, math.max(1, (self.window.content_height - top) // lists.ROW))
    if self.list ~= nil and not self.list.closed then
      self.list:set_items(rows)
      if not keep_scroll then self.list:set_pos(0) end
    else
      self.list = lists.new{window = self.window, x = 0, y = top, width = self.window.content_width,
        rows = count, items = rows, tooltips = true, numbers = true}
    end
    return
  end
  local all = bar_rows(data)
  local shown = self.bar:view(all)
  local tree = build_tree(shown, all)
  local choice = self.bar.sort_index ~= nil and self.bar.sorts[self.bar.sort_index] or nil
  local by_arrival = choice ~= nil and choice.key == "arrival"
  local top = (HEADER_ROWS * ROW_PIXELS + 2) * P
  local available = math.max(lists.ROW, self.window.content_height - listbar.HEIGHT - top)
  local count = math.min(lists.MAX_ROWS, math.max(1, available // lists.ROW))
  if self.list ~= nil and not self.list.closed then count = self.list.rows end
  local full = self.window.content_width
  local function laid_out(width)
    return list_rows(self, data, tree, layout_columns(width, by_arrival), by_arrival)
  end
  local rows = laid_out(full)
  local row_width = lists.row_width(full, count, #rows)
  if row_width ~= full then rows = laid_out(row_width) end
  if self.list ~= nil and not self.list.closed then
    self.list:set_items(rows)
    if not keep_scroll then self.list:set_pos(0) end
  else
    self.list = lists.new{
      window = self.window, x = 0, y = top, width = full, rows = count, items = rows,
      tooltips = true, numbers = true,
      can_select = function(index)
        local item = self.list ~= nil and self.list.items[index]
        return item ~= nil and type(item.tag) == "table" and item.tag.culture_branch ~= nil
      end,
      on_select = function(index)
        local item = self.list ~= nil and self.list.items[index]
        local key = item ~= nil and type(item.tag) == "table" and item.tag.culture_branch or nil
        if key ~= nil then
          self.closed[key] = not self.closed[key] or nil
          culture.render(self, true)
        end
      end,
    }
  end
end

local function geometry()
  local view = env.view
  local width = ui.snap_size(math.max(150 * P, math.min(view.width // 3, 200 * P)))
  local height = ui.snap_size(math.max(120 * P, math.floor(view.height * 0.7)))
  return width, height
end

local function forget(self)
  open_windows[self.id] = nil
  for index, id in ipairs(order) do
    if id == self.id then table.remove(order, index); break end
  end
end

-- Takes the view of the UI (`init{view = view}`), as the other windows do.
function culture.init(spec)
  env.view = spec.view
end

-- Opens the window of the culture `id`, or brings it to the front when it is open (one window for each culture, section 2.1).
function culture.open(id)
  if env.view == nil then error("culture.open: init was not called", 2) end
  local existing = open_windows[id]
  if existing ~= nil and is_open(existing) then
    existing.window:raise()
    return existing
  end
  if game.culture == nil then return nil end
  local self = {id = id, tab = "goods", closed = {}, header = {}, header_quads = {}, header_list = nil}
  local width, height = geometry()
  local x = ui.snap((env.view.width - width) / 2) + #order * STAGGER * P
  local y = ui.snap((env.view.height - height) / 2) + #order * STAGGER * P
  local created
  created = windows.new{
    title = "", kind = "place", outer_width = width, outer_height = height, clip_title = true, x = x, y = y,
    on_close = function()
      if self.bar ~= nil then self.bar:destroy() end
      if self.list ~= nil and not self.list.closed then self.list:destroy() end
      -- Window:close has already destroyed the content group and its attached header list.
      self.header, self.header_quads, self.header_list = {}, {}, nil
      self.window, self.list, self.bar, self.tabs = nil, nil, nil, nil
      forget(self)
    end,
  }
  self.window = created
  self.tabs = tabs.new{
    window = created,
    items = {{key = "goods", label = "goods", short = "goods", tiny = "g"},
      {key = "status", label = "status", short = "status", tiny = "s"}},
    align = "left",
    selected = "goods",
    on_select = function(key)
      self.tab = key
      if self.list ~= nil and not self.list.closed then self.list:destroy(); self.list = nil end
      culture.render(self, false)
    end,
  }
  open_windows[id] = self
  order[#order + 1] = id
  culture.render(self, false)
  return self
end

-- Follows `game_time`: a new economy revision or world shows every open window afresh.
function culture.refresh(time)
  local revision = time.economy_revision
  local world = time.world
  local changed = revision ~= env.revision or world ~= env.world
  env.revision, env.world = revision, world
  if not changed then return end
  for _, id in ipairs(order) do
    local self = open_windows[id]
    if self ~= nil then culture.render(self, true) end
  end
end

-- The place names show differently (CK-423): the tooltips read them when they open, so only the header's names are redrawn.
function culture.relabel()
  for _, id in ipairs(order) do
    local self = open_windows[id]
    if self ~= nil then culture.render(self, true) end
  end
end

-- Closes every open window (a load replaces the world). Closing one takes it out of `order`, so this walks a copy.
function culture.close_all()
  for _, id in ipairs({table.unpack(order)}) do
    local self = open_windows[id]
    if self ~= nil and is_open(self) then self.window:close() end
  end
end

-- Lays every open window out again for the window's current size.
function culture.fit()
  if env.view == nil then return end
  local width, height = geometry()
  for _, id in ipairs(order) do
    local self = open_windows[id]
    if self ~= nil and is_open(self) then
      local scroll = self.list ~= nil and not self.list.closed and self.list:scroll_position() or 0
      if self.list ~= nil and not self.list.closed then self.list:destroy() end
      self.list = nil
      destroy_header(self)
      self.window:set_outer_size(width, height)
      culture.render(self, true)
      if self.list ~= nil then self.list:set_pos(scroll) end
    end
  end
end

-- The window of the culture `id` when it is open (for the tests and the callers that follow it).
function culture.window_of(id)
  local self = open_windows[id]
  if self ~= nil and is_open(self) then return self end
  return nil
end

return culture
