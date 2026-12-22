-- The character screen's pop tab (CK-378 §1): the pop the character belongs to in the revision the screen shows, from
-- `game.character_pop(id, revision)` (its exact place and slot, and its live characters) and that slot of that revision's economy view
-- (`game.place(place, revision).pops[slot + 1]`), never another pop of the same kind and never a newer revision.
--
-- The sections show identity ("<kind> at <place>" with the culture and religion terms, and the open-location button at the right), the people
-- (workers, dependents and food for the year), the satisfaction (a bar on the game's -100..+100 scale with a tick at the pop's equilibrium and
-- "value/equilibrium", then the three needs met as the location panel's pops tab shows them), status where tracked, and characters as portraits. Politics
-- is left out until the desired-laws model exists, and so is wealth: pops hold none yet.
--
-- The screen owns the window and the card stack; it gives this module the `kit` of its helpers and calls `sections(record, inner, kit)`. Every number
-- takes the location panel's tooltip for it, called with the tab's revision and the pop's slot.
local ui = require("lib.ui")
local theme = require("lib.theme")
local tooltip = require("lib.tooltip")
local draw = require("lib.draw")
local pointer = require("lib.pointer")
local relations = require("lib.character_relations")
local docs = require("lib.contract_document")
local contracts_window = require("lib.contracts_window")

local pop_tab = {}

local P = ui.P
local CELL, UNDER = relations.CELL, relations.UNDER
local ROW = 10

local function signed(value)
  if value > 0 then return "+" .. value end
  return tostring(value)
end

-- A bar `width` wide with `part` of `whole` filled, to the nearest pixel.
local function fill_of(part, whole, width)
  local clamped = math.max(0, math.min(part, whole))
  return (width * clamped * 2 + whole) // (2 * whole)
end

-- The words of a glossary key: its title, or the key itself when the glossary has none.
local function title_of(key)
  local entry = glossary.entry(key)
  if entry ~= nil and entry.title ~= nil then return entry.title end
  return key
end

local function kind_colour(kind)
  local ok, colour = pcall(theme.colour, "pop_" .. tostring(kind))
  if ok and colour ~= nil then return colour end
  return theme.colour("text")
end

local function character_title(card)
  if card.epithet ~= "" then return card.name .. " " .. card.epithet end
  return card.name
end

-- The tip of a portrait: the name, the house line and the role line, nothing more.
local function portrait_tip(card)
  return {
    title = character_title(card),
    card.house ~= "" and card.house or "no house",
    card.role,
  }
end

-- The identity: the kind in its colour at the place in the term colour, the culture and religion as glossary terms, and the open-location button.
local function identity_section(data, inner, kit)
  local pop, place_name, place = data.pop, data.place_name, data.place
  local label = "open location"
  local button_width = 9 + 3 + draw.width(label, "small") + 8
  return relations.item_of(kit, 24, function(result, group, y, spots, hits)
    local kind = pop.kind
    local used = draw.text(result, group, 0, y + 1, kind, kind_colour(pop.kind))
    local at = draw.text(result, group, used + 4, y + 1, "at", theme.colour("dim"))
    local room = inner - (kit.standalone and 0 or button_width + 4) - used - at - 8
    draw.text(result, group, used + at + 8, y + 1, draw.clip(place_name, room), theme.colour("term"))
    hits[#hits + 1] = {part = "kind", x = 0, y = 0, width = used, height = 12, content = tooltip.explanation(kind)}
    local culture_used = draw.text(result, group, 0, y + 13, title_of(pop.culture), theme.colour("term"), "small")
    local dot = draw.width(" · ", "small")
    draw.text(result, group, culture_used, y + 13, " · ", theme.colour("dim"), "small")
    draw.text(result, group, culture_used + dot, y + 13, title_of(pop.religion), theme.colour("term"), "small")
    -- A click on the culture's name opens that culture's window (CK-463 section 2.1).
    hits[#hits + 1] = {part = "culture", x = 0, y = 12, width = culture_used, height = 11, content = tooltip.explanation(pop.culture),
      open = function() require("lib.location").open_culture(pop.culture) end}
    hits[#hits + 1] = {
      part = "religion", x = culture_used + dot, y = 12, width = draw.width(title_of(pop.religion), "small"), height = 11,
      content = tooltip.explanation(pop.religion),
    }
    if kit.standalone then return end
    -- The button: a frame, the ledger's location icon and the words.
    local left = inner - button_width
    draw.frame(result, group, left, y, button_width, 13, theme.colour("tile"), theme.kind("social").outline)
    local icon = render.create_quad{
      texture = ui.texture("ui/theme/icon_location.png"), x = (left + 3) * P, y = (y + 1) * P, width = 9 * P, height = 11 * P,
      group = group, tint = theme.colour("text"),
    }
    result:add({destroy = function() render.destroy_quad(icon) end})
    draw.text(result, group, left + 3 + 9 + 3, y + 3, label, theme.colour("text"), "small")
    hits[#hits + 1] = {
      part = "open_location", x = left, y = 0, width = button_width, height = 13, content = {"open " .. place_name},
      open = function() kit.open_place(place, place_name) end,
    }
  end)
end

-- A hit whose content is made when it is hovered, from the location panel's class for this pop in the revision the tab shows.
local function class_spot(data, part, class, x, y, width, height)
  return {
    part = part, x = x, y = y, width = width, height = height,
    tip = function() return tooltip.content(class, {place = data.place, pop = data.slot + 1, revision = data.revision}) end,
  }
end

local function people_section(data, inner, kit)
  local pop = data.pop
  local half = inner // 2
  return relations.item_of(kit, 10 + 2 * ROW, function(result, group, y, _, hits)
    kit.heading(result, group, 0, y, inner, "people")
    local function figure(x, row, value, word, class, part)
      local top = y + 10 + row * ROW
      local used = draw.text(result, group, x, top + 1, tostring(value), theme.colour("number"), "small")
      local words = draw.text(result, group, x + used + 3, top + 1, word, theme.colour("text"), "small")
      hits[#hits + 1] = class_spot(data, part, class, x, 10 + row * ROW, used + 3 + words, ROW)
    end
    figure(0, 0, pop.workers, "workers", "pop_size", "workers")
    figure(half, 0, pop.dependents, "dependents", "pop_size", "dependents")
    figure(0, 1, require("lib.food").label((pop.food_energy or {}).sustainability_pm), "food for the year", "pop_food", "food_for_year")
    hits[#hits].tip = function() return require("lib.food").year_tooltip(pop.food_energy or {}) end
  end)
end

local NEEDS = {{key = "necessities", field = "necessities"}, {key = "niceties", field = "niceties"}, {key = "luxuries", field = "luxuries"}}

-- The satisfaction: its bar on -100..+100 with the equilibrium's tick and "value/equilibrium", then the three needs, each a bar and a percentage.
local function satisfaction_section(data, inner, kit)
  local pop = data.pop
  return relations.item_of(kit, 10 + 12 + 3 * ROW, function(result, group, y, _, hits)
    kit.heading(result, group, 0, y, inner, "satisfaction")
    local row = y + 11
    local label = signed(pop.satisfaction) .. "/" .. signed(pop.equilibrium)
    local label_width = draw.width(label, "small")
    local bar = inner - label_width - 8
    local function place(value) return fill_of(value + 100, 200, bar) end
    draw.rect(result, group, 0, row + 2, bar, 3, theme.colour("track"))
    draw.rect(result, group, 0, row + 2, place(pop.satisfaction), 3, theme.colour("text"))
    draw.rect(result, group, math.min(bar - 1, place(pop.equilibrium)), row, 1, 7, theme.colour("dim"))
    draw.text(result, group, bar + 6, row, {
      {text = signed(pop.satisfaction), colour = theme.colour("number")},
      {text = "/", colour = theme.colour("dim")},
      {text = signed(pop.equilibrium), colour = theme.colour("number")},
    }, theme.colour("number"), "small")
    hits[#hits + 1] = {part = "satisfaction", x = 0, y = 10, width = inner, height = 11, content = tooltip.explanation("satisfaction")}
    -- The three needs, as the pops tab of the location panel shows them: per mille to whole percent by floor division, the bar clamped to 0..1000.
    local label_x = 0
    local widest = 0
    for _, need in ipairs(NEEDS) do widest = math.max(widest, draw.width(need.key, "small")) end
    local bar_x = widest + 6
    local need_bar = inner - bar_x - 30
    for index, need in ipairs(NEEDS) do
      local top = y + 10 + 12 + (index - 1) * ROW
      local per_mille = pop[need.field]
      draw.text(result, group, label_x, top, need.key, theme.colour("dim"), "small")
      draw.rect(result, group, bar_x, top + 2, need_bar, 3, theme.colour("track"))
      -- Filled by the location panel's rule (floor), not the satisfaction bar's nearest pixel.
      draw.rect(result, group, bar_x, top + 2, draw.bar_fill(math.max(0, math.min(per_mille, 1000)), 1000, need_bar), 3, theme.colour("text"))
      draw.text(result, group, bar_x + need_bar + 5, top, (per_mille // 10) .. "%", theme.colour("number"), "small")
      hits[#hits + 1] = {
        part = need.key, x = 0, y = 10 + 12 + (index - 1) * ROW, width = inner, height = ROW, content = tooltip.explanation("needs"),
      }
    end
  end)
end

local STATUS_COLOURS = {cattle = "#bb8b54", horses = "#819dd0", land = "#80ad70", luxuries = "#bd85b9"}

local function points_text(pm)
  if pm % 10 == 0 then return tostring(pm // 10) end
  return string.format("%.1f", pm / 10)
end

local function signed_points(pm)
  if pm > 0 then return "+" .. points_text(pm) end
  if pm < 0 then return "-" .. points_text(-pm) end
  return "0"
end

local function security_tooltip(sec)
  local lines = {
    "security " .. points_text(sec.value_pm) .. "/100; wanted " .. points_text(sec.wanted_pm),
    "base " .. points_text(sec.base_pm),
  }
  for _, entry in ipairs(sec.modifiers or {}) do
    local delta = signed_points(entry.amount_pm)
    if entry.source == "protection" then
      local kind_name = entry.contract_kind and docs.kind_label(entry.contract_kind) or "contract"
      local protector = (entry.protector_kind and entry.protector_kind ~= false and entry.protector_kind ~= "") and entry.protector_kind or "protector"
      local place_name = (entry.protector_place and entry.protector_place ~= false and entry.protector_place ~= "")
        and docs.place_label(entry.protector_place) or "unknown"
      lines[#lines + 1] = delta .. " protection (" .. kind_name .. " from " .. protector .. " at " .. place_name .. ")"
    elseif entry.source == "protector_strength" then
      local status_str = entry.protector_status_pm and points_text(entry.protector_status_pm) or "0"
      local place_name = (entry.protector_place and entry.protector_place ~= false and entry.protector_place ~= "")
        and docs.place_label(entry.protector_place) or "unknown"
      lines[#lines + 1] = delta .. " protector strength (status " .. status_str .. " at " .. place_name .. ")"
    elseif entry.source == "home_strength" then
      lines[#lines + 1] = delta .. " strength at home (>1,000 people)"
    elseif entry.source == "retinue" then
      lines[#lines + 1] = delta .. " retinue"
    elseif entry.source == "violence" then
      lines[#lines + 1] = delta .. " local violence"
    end
  end
  return lines
end

local function credit_tooltip(credit)
  local lines = {
    "credit " .. points_text(credit.value_pm) .. "/100",
    "trustworthiness for keeping terms on time",
  }
  local mins = {}
  for _, entry in ipairs(credit.minimums or {}) do
    mins[#mins + 1] = docs.kind_label(entry.kind) .. " " .. points_text(entry.minimum_pm)
  end
  if #mins > 0 then
    lines[#lines + 1] = "minimum to seek: " .. table.concat(mins, ", ")
  end
  return lines
end

-- The monthly sample remains fixed even when herds change later in the month.
-- Security and credit follow status components; pops with no status profile still show status heading with security and credit.
local function status_section(data, inner, kit)
  local status = type(data.pop.status) == "table" and data.pop.status or nil
  local sec = type(data.pop.security) == "table" and data.pop.security or nil
  local credit = type(data.pop.credit) == "table" and data.pop.credit or nil
  local comp_count = status ~= nil and #status.components or 0
  local extra_rows = (sec ~= nil and 1 or 0) + (credit ~= nil and 1 or 0)
  local status_h = status ~= nil and (10 + comp_count * ROW) or 0
  return relations.item_of(kit, 12 + status_h + extra_rows * ROW, function(result, group, y, _, hits)
    kit.heading(result, group, 0, y, inner, "status")
    local top, width = y + 11, inner - 2
    if status ~= nil then
      draw.rect(result, group, 0, top + 2, width, 3, theme.colour("track"))
      local total, used, largest = 0, 0, 1
      for _, part in ipairs(status.components) do total = total + part.share_pm * part.fill_pm end
      local filled_width = fill_of(status.value_pm, 1000, width)
      for _, part in ipairs(status.components) do
        local offset = total > 0 and fill_of(used, total, filled_width) or 0
        used = used + part.share_pm * part.fill_pm
        local last = total > 0 and fill_of(used, total, filled_width) or 0
        draw.rect(result, group, offset, top + 2, last - offset, 3, STATUS_COLOURS[part.kind] or theme.colour("text"))
        largest = math.max(largest, part.share_pm)
      end
      draw.rect(result, group, math.min(width - 1, fill_of(status.wanted_pm, 1000, width)), top, 1, 7, "#e0b84f")
      hits[#hits + 1] = {part = "status", x = 0, y = 10, width = inner, height = 10,
        content = {"status " .. (status.value_pm / 10) .. "/100; wanted " .. (status.wanted_pm / 10),
          "gap " .. (math.max(0, status.wanted_pm - status.value_pm) / 10) .. "; satisfaction cost " .. status.cost,
          "no bonus above the wanted level", "profile: " .. status.culture}}
      for index, part in ipairs(status.components) do
        local row = top + 10 + (index - 1) * ROW
        local bar_x, bar_width = 55, math.max(1, inner - 56)
        local length = fill_of(part.share_pm, largest, bar_width)
        draw.text(result, group, 0, row, part.kind, theme.colour("dim"), "small")
        draw.rect(result, group, bar_x, row + 2, length, 3, theme.colour("track"))
        draw.rect(result, group, bar_x, row + 2, fill_of(part.fill_pm, 1000, length), 3, STATUS_COLOURS[part.kind] or theme.colour("text"))
        local tip = {part.kind .. ": " .. part.held .. " of " .. part.full,
          "share " .. (part.share_pm / 10) .. "% of status"}
        if part.per_person then tip[#tip + 1] = part.per_person .. " a person" end
        if part.kind == "cattle" or part.kind == "horses" then
          if not status.orders then
            tip[#tip + 1] = "not yet read today"
          else
            local found = false
            for _, order in ipairs(status.orders) do
              if order.species == part.kind then
                found = true
                tip[#tip + 1] = "ordering " .. order.heads .. " at the " .. order.building .. ", as of today's market"
              end
            end
            if not found and not part.targeted then
              tip[#tip + 1] = "no status target this month"
            elseif not found and status.unmet and not status.unmet[part.kind] then
              tip[#tip + 1] = "status target already met"
            elseif not found and status.room and not status.room[part.kind] then
              tip[#tip + 1] = "no building has room"
            elseif not found then
              tip[#tip + 1] = "no status heads funded at the latest market read"
            end
          end
        end
        hits[#hits + 1] = {part = "status_" .. part.kind, x = 0, y = 21 + (index - 1) * ROW, width = inner, height = ROW, content = tip}
      end
    end
    local row_y = top + status_h
    local bar_x, bar_width = 55, math.max(1, inner - 56)
    if sec ~= nil then
      draw.text(result, group, 0, row_y, "security", theme.colour("dim"), "small")
      draw.rect(result, group, bar_x, row_y + 2, bar_width, 3, theme.colour("track"))
      draw.rect(result, group, bar_x, row_y + 2, fill_of(sec.value_pm, 1000, bar_width), 3, theme.colour("security"))
      draw.rect(result, group, bar_x + math.min(bar_width - 1, fill_of(sec.wanted_pm, 1000, bar_width)), row_y, 1, 7, "#e0b84f")
      hits[#hits + 1] = {part = "security", x = 0, y = row_y - y, width = inner, height = ROW, content = security_tooltip(sec)}
      row_y = row_y + ROW
    end
    if credit ~= nil then
      draw.text(result, group, 0, row_y, "credit", theme.colour("dim"), "small")
      draw.rect(result, group, bar_x, row_y + 2, bar_width, 3, theme.colour("track"))
      draw.rect(result, group, bar_x, row_y + 2, fill_of(credit.value_pm, 1000, bar_width), 3, theme.colour("credit"))
      hits[#hits + 1] = {part = "credit", x = 0, y = row_y - y, width = inner, height = ROW, content = credit_tooltip(credit)}
    end
  end)
end

-- Active contracts icon row in creation order, filling the width up to the arrow button before showing "…" (CK-476 §1.2).
local function contracts_section(data, inner, kit)
  local contracts = data.pop.contracts
  local SQUARE, STEP, ARROW_W = 13, 15, 13
  return relations.item_of(kit, 10 + 15, function(result, group, y, _, hits)
    kit.heading(result, group, 0, y, inner, "contracts")
    local row_y = y + 11
    local bx = math.max(0, inner - ARROW_W)
    local avail = math.max(0, bx - 3)
    local max_without_dots = (avail + 2) // STEP
    local overflow = #contracts > max_without_dots
    local dots_w = overflow and (draw.width("…", "small") + 2) or 0
    local shown_count = overflow and math.max(0, (avail - dots_w + 2) // STEP) or #contracts
    local ix = 0
    for idx = 1, shown_count do
      local c = contracts[idx]
      draw.frame(result, group, ix, row_y, SQUARE, SQUARE, theme.colour("parchment"), theme.colour("parchment_edge"))
      local quad = render.create_quad{
        texture = ui.texture(docs.icon_texture(c.icon)),
        x = (ix + 2) * P,
        y = (row_y + 1) * P,
        width = 9 * P,
        height = 11 * P,
        group = group,
        tint = theme.colour("ink"),
      }
      result:add({destroy = function() render.destroy_quad(quad) end})
      if c.in_arrears then
        draw.rect(result, group, ix + SQUARE - 4, row_y + 2, 2, 2, theme.colour("ink_red"))
      end
      hits[#hits + 1] = {
        part = "contract_" .. c.number,
        x = ix,
        y = row_y - y,
        width = SQUARE,
        height = SQUARE,
        tip = function() return docs.tooltip(c) end,
        open = function()
          pointer.defer(function()
            docs.open{
              contract = c,
              revision = data.revision,
              world = kit.world,
              place = data.place,
              pop_id = data.pop.id,
              avoid_right = kit.panel_right,
            }
          end)
        end,
      }
      ix = ix + STEP
    end
    if overflow then
      draw.text(result, group, ix, row_y + 3, "…", theme.colour("dim"), "small")
    end
    draw.frame(result, group, bx, row_y, ARROW_W, SQUARE, theme.colour("tile"), theme.kind("social").outline)
    local gw = draw.width(">", "small")
    draw.text(result, group, bx + (ARROW_W - gw) // 2, row_y + 3, ">", theme.colour("text"), "small")
    hits[#hits + 1] = {
      part = "contracts_arrow",
      x = bx,
      y = row_y - y,
      width = ARROW_W,
      height = SQUARE,
      content = {"open all contracts (" .. #contracts .. ")"},
      open = function()
        pointer.defer(function()
          contracts_window.open{
            pop = data.pop,
            place = data.place,
            slot = data.slot,
            revision = data.revision,
            world = kit.world,
          }
        end)
      end,
    }
  end)
end

-- The characters of the pop: portraits seven to a row and two rows, then a "+N" chip listing the rest. The viewed character is framed.
local function characters_section(data, inner, kit)
  local people = data.characters
  local pitch, columns = relations.pitch_of(inner)
  local capacity = 2 * columns
  local shown, rest = {}, {}
  if #people <= capacity then
    shown = people
  else
    -- Past two rows the last place is the "+N" chip. The viewed character always has a portrait: the first places go to the most important, but when the
    -- viewed one is not among them it takes the last of them, and the portraits keep their importance order.
    local places = capacity - 1
    local viewed = kit.subject and kit.subject.id
    local viewed_at
    for index, card in ipairs(people) do
      if card.id == viewed then viewed_at = index end
    end
    for index, card in ipairs(people) do
      local visible = index <= places
      if viewed_at ~= nil and viewed_at > places then visible = index < places or index == viewed_at end
      if visible then shown[#shown + 1] = card else rest[#rest + 1] = card end
    end
  end
  local slots = #shown + (#rest > 0 and 1 or 0)
  local rows = math.max(1, (slots + columns - 1) // columns)
  return relations.item_of(kit, 10 + rows * (CELL + UNDER) - UNDER + 2, function(result, group, y, _, hits)
    kit.heading(result, group, 0, y, inner, "characters")
    for index, card in ipairs(shown) do
      local column, row = (index - 1) % columns, (index - 1) // columns
      local x, top = column * pitch, y + 10 + row * (CELL + UNDER)
      local current = kit.subject ~= nil and card.id == kit.subject.id
      if current then
        draw.frame(result, group, x - 1, top - 1, CELL + 2, CELL + 2, theme.colour("tile"), theme.kind("social").hot)
      end
      draw.frame(result, group, x, top, CELL, CELL, theme.colour("tile"), theme.kind("social").outline)
      draw.image(result, group, "unknown_card", x, top, CELL, CELL, theme.colour("dim"))
      hits[#hits + 1] = {
        part = "portrait", x = x, y = top - y, width = CELL, height = CELL, content = portrait_tip(card),
        open = (not current) and function() kit.open(card.id) end or nil,
      }
    end
    if #rest > 0 then
      local index = #shown
      local column, row = index % columns, index // columns
      local x, top = column * pitch, y + 10 + row * (CELL + UNDER)
      draw.frame(result, group, x, top, CELL, CELL, theme.colour("tile"), theme.kind("social").outline)
      local label = "+" .. #rest
      draw.text(result, group, x + (CELL - draw.width(label, "small")) // 2, top + (CELL - 7) // 2, label, theme.colour("text"), "small")
      local lines = {title = label .. " more"}
      for _, card in ipairs(rest) do lines[#lines + 1] = character_title(card) end
      hits[#hits + 1] = {part = "chip", x = x, y = top - y, width = CELL, height = CELL, content = lines}
    end
  end)
end

-- The sections of the pop tab. `data` = `{pop, place, place_name, slot, revision, characters}` where `pop` is the economy view's pop of that
-- revision and slot; `kit` = `{section, heading, open, open_place, subject}`.
function pop_tab.sections(data, inner, kit)
  local sections = {
    identity_section(data, inner, kit),
    people_section(data, inner, kit),
    satisfaction_section(data, inner, kit),
  }
  if type(data.pop.status) == "table" or type(data.pop.security) == "table" or type(data.pop.credit) == "table" then
    sections[#sections + 1] = status_section(data, inner, kit)
  end
  if type(data.pop.contracts) == "table" and #data.pop.contracts > 0 then
    sections[#sections + 1] = contracts_section(data, inner, kit)
  end
  sections[#sections + 1] = characters_section(data, inner, kit)
  return sections
end

return pop_tab
