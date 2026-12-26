-- Contract document popups and shared contract text, icon and tooltip formatting (CK-476 r7).
--
-- Each opened document draws as a parchment card with a double ruled border, wax seal, two side-by-side halves and a term
-- timeline across the foot. Documents form a z-ordered stack above ordinary windows: clicking a document raises it and stops
-- clicks from reaching anything beneath; only its own close button closes it (no outside-click dismissal). Reopening an already
-- open contract raises the existing document instead of opening a second copy.
local ui = require("lib.ui")
local windows = require("lib.window")
local frame = require("lib.frame")
local button = require("lib.button")
local draw = require("lib.draw")
local theme = require("lib.theme")
local pointer = require("lib.pointer")
local place_names = require("lib.place_names")
local points_text = require("lib.text").points_text

local P = ui.P
local DOC_W = 360
local MIN_DOC_H = 252
local STAGGER = 14
local YEAR_WORDS = {"one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"}
local MONTHS = {
  "January", "February", "March", "April", "May", "June",
  "July", "August", "September", "October", "November", "December",
}
local VALID_ICONS = {cow_head = true, sack = true, scroll = true}

local contract_document = {}
local env = {view = nil}
local open_docs = {}
local Document = {}
Document.__index = Document

-- ---------------------------------------------------------------------------------------------------------------------------------
-- Shared formatting helpers
-- ---------------------------------------------------------------------------------------------------------------------------------

function contract_document.kind_label(id)
  return (tostring(id):gsub("_", " "))
end

function contract_document.icon_texture(icon)
  local key = VALID_ICONS[icon] and icon or "scroll"
  return "ui/theme/icon_" .. key .. ".png"
end

function contract_document.culture_label(id)
  if type(id) ~= "string" or id == "" then return "" end
  local entry = glossary ~= nil and glossary.entry(id) or nil
  if entry ~= nil and entry.title ~= nil then return entry.title end
  return (id:gsub("_", " "):gsub("(%a)([%w']*)", function(first, rest)
    return string.upper(first) .. rest
  end))
end

function contract_document.date_text(d)
  if type(d) ~= "table" then return "" end
  return string.format("%d %s %d", d.day, MONTHS[d.month] or tostring(d.month), d.year)
end

function contract_document.place_label(place_id)
  if type(place_id) ~= "string" or place_id == "" then return "unknown" end
  return place_names.name_of(place_id)
end

function contract_document.term_text(c)
  if c.open_ended or c.duration_periods == false or c.duration_periods == nil then
    return "no fixed end"
  end
  local n = c.duration_periods
  if c.period_kind == "monthly" and n % 12 == 0 then
    local years = n // 12
    local word = YEAR_WORDS[years] or tostring(years)
    return "for " .. word .. (years == 1 and " year" or " years")
  elseif c.period_kind == "monthly" then
    return "for " .. n .. (n == 1 and " month" or " months")
  end
  local days = n * (c.period_days or 1)
  return "for " .. days .. (days == 1 and " day" or " days")
end

function contract_document.amount_text(item)
  if item.resource_kind == "herd" then
    if item.id == "cattle" then
      if item.fractional then return item.amount_text .. " cows" end
      if item.exact_one then return "1 cow" end
      return item.amount_text .. " cattle"
    end
    return item.amount_text .. " " .. item.id
  end
  local unit = item.unit or ""
  if not item.exact_one and unit ~= "" and unit ~= "head" and not unit:find(" ", 1, true) and unit:sub(-1) ~= "s" then
    unit = unit .. "s"
  end
  local good_name = tostring(item.id):gsub("_", " ")
  if unit == "" then return item.amount_text .. " " .. good_name end
  return item.amount_text .. " " .. unit .. " " .. good_name
end

function contract_document.bundle_text(items)
  local parts = {}
  for _, item in ipairs(items or {}) do
    parts[#parts + 1] = contract_document.amount_text(item)
  end
  return table.concat(parts, ", ")
end

local function all_arrears_items(c)
  local out = {}
  for _, dir in ipairs(c.directions or {}) do
    for _, item in ipairs(dir.arrears or {}) do
      out[#out + 1] = item
    end
  end
  return out
end

local function side_items(c, side_idx, field)
  local out = {}
  for _, dir in ipairs(c.directions or {}) do
    if dir.payer == side_idx then
      for _, item in ipairs(dir[field] or {}) do
        out[#out + 1] = item
      end
    end
  end
  return out
end

local function single(items)
  return #items == 1 and items[1].exact_one == true
end

-- What the client's half says of the fief at the end of the full term (CK-710).
local function fief_end_text(c, items)
  local amount = contract_document.bundle_text(items)
  if c.fief_end == "kept" then return "keeps " .. amount .. ", not owed back" end
  if c.fief_end == "given_back" then
    return amount .. (single(items) and ", unless kept under a new contract" or ", less those kept under a new contract")
  end
  return amount
end

local function consequence_text(party, other_party, fief)
  local forced = party.forced_end
  if type(forced) ~= "table" or #(forced.triggers or {}) == 0 then return nil end
  local clauses = {}
  for _, trigger in ipairs(forced.triggers) do
    if trigger == "range" then
      clauses[#clauses + 1] = "he moves out of his " .. other_party.side .. "'s range"
    elseif trigger == "active_limit" then
      clauses[#clauses + 1] = "a merge leaves him with more " .. other_party.side .. "s than he may have"
    elseif trigger == "breakable" then
      clauses[#clauses + 1] = "he breaks the contract"
    end
  end
  local body = forced.kind == "forfeit"
    and "he forfeits the contract and what he gave"
    or "each due is settled by whoever owes it, and what cannot be paid becomes a loan or is written off"
  if #fief > 0 then
    body = contract_document.bundle_text(fief) .. (single(fief) and " is" or " are") .. " owed back, " .. body
  end
  return "if " .. table.concat(clauses, ", or ") .. ": " .. body
end

-- ---------------------------------------------------------------------------------------------------------------------------------
-- Icon and tile tooltip (r7 §1.4 & §1.5)
-- ---------------------------------------------------------------------------------------------------------------------------------

function contract_document.tooltip(c)
  local my_side = c.parties[(c.pop_side or 0) + 1]
  local other = c.parties[(1 - (c.pop_side or 0)) + 1]
  local kind_name = contract_document.kind_label(c.kind)
  local other_place = contract_document.place_label(other.place)
  local dim, text_colour, red = theme.colour("dim"), theme.colour("text"), theme.colour("over_limit")
  local lines = {}
  if type(c.debt) == "table" then
    lines[#lines + 1] = {
      {text = kind_name, colour = text_colour},
      {text = " · you are the " .. my_side.side, colour = dim},
    }
    lines[#lines + 1] = "the " .. other.side .. ": " .. other.pop_kind .. " at " .. other_place
    lines[#lines + 1] = "owed now " .. c.debt.owes_text .. ", repaid so far " .. c.debt.repaid_text
    lines[#lines + 1] = "since " .. contract_document.date_text(c.made) .. ", no fixed end"
  else
    local custom = type(c.culture) == "string" and c.culture ~= ""
      and (" (" .. contract_document.culture_label(c.culture) .. ")") or ""
    lines[#lines + 1] = {
      {text = kind_name, colour = text_colour},
      {text = custom .. " · you are the " .. my_side.side, colour = dim},
    }
    lines[#lines + 1] = other.side .. " " .. other.pop_kind .. " at " .. other_place
    local first_parts = {}
    local init_all, prin_all, term_all = {}, {}, {}
    for _, dir in ipairs(c.directions or {}) do
      for _, item in ipairs(dir.initial or {}) do init_all[#init_all + 1] = item end
      for _, item in ipairs(dir.principal or {}) do prin_all[#prin_all + 1] = item end
      for _, item in ipairs(dir.term or {}) do term_all[#term_all + 1] = item end
    end
    if #init_all > 0 then
      first_parts[#first_parts + 1] = "initially " .. contract_document.bundle_text(init_all)
    elseif #prin_all > 0 then
      first_parts[#first_parts + 1] = "loan " .. contract_document.bundle_text(prin_all)
    end
    if not c.open_ended and type(c.duration_periods) == "number" then
      if c.period_kind == "monthly" and c.duration_periods >= 12 then
        local total_years = math.max(1, c.duration_periods // 12)
        local year_now = math.min(total_years, math.max(1, (c.elapsed_periods // 12) + 1))
        first_parts[#first_parts + 1] = "year " .. year_now .. " of " .. total_years
      else
        first_parts[#first_parts + 1] = (c.elapsed_periods or 0) .. " of " .. c.duration_periods .. " periods"
      end
    else
      first_parts[#first_parts + 1] = "since " .. contract_document.date_text(c.made) .. ", no fixed end"
    end
    lines[#lines + 1] = table.concat(first_parts, ", ")
    local fourth = {}
    if #term_all > 0 then fourth[#fourth + 1] = "each period: " .. contract_document.bundle_text(term_all) end
    local protected_pm = c.parties[1].protection_pm or c.parties[2].protection_pm
    if type(protected_pm) == "number" and protected_pm > 0 then
      fourth[#fourth + 1] = "protection +" .. points_text(protected_pm)
    end
    if c.winter_hospitality then fourth[#fourth + 1] = (c.winter_hospitality_days or 10) .. " days hospitality" end
    if c.harvest_labour then fourth[#fourth + 1] = "harvest labour" end
    if #fourth > 0 then lines[#lines + 1] = table.concat(fourth, "; ") end
  end
  if c.in_arrears then
    local owed = all_arrears_items(c)
    local detail = #owed > 0 and contract_document.bundle_text(owed) or "payment overdue"
    lines[#lines + 1] = {{text = "in arrears: " .. detail, colour = red}}
  end
  return lines
end

-- ---------------------------------------------------------------------------------------------------------------------------------
-- Document popup rendering & stack management
-- ---------------------------------------------------------------------------------------------------------------------------------

local function wrap_lines(value, max_width, font_name)
  if type(value) ~= "string" or value == "" then return {} end
  local out, current = {}, ""
  for word in value:gmatch("%S+") do
    local candidate = current == "" and word or (current .. " " .. word)
    if font.layout(candidate, font_name).width <= max_width or current == "" then
      current = candidate
    else
      out[#out + 1] = current
      current = word
    end
  end
  if current ~= "" then out[#out + 1] = current end
  return out
end

local function build_half_sections(c, side_idx, col_w)
  local party = c.parties[side_idx + 1]
  local other = c.parties[(1 - side_idx) + 1]
  local sections = {}
  local function push_section(title, raw_lines)
    local wrapped = {}
    for _, line in ipairs(raw_lines) do
      for _, row in ipairs(wrap_lines(line, col_w - 6, "small")) do
        wrapped[#wrapped + 1] = row
      end
    end
    if #wrapped > 0 then sections[#sections + 1] = {title = title, lines = wrapped} end
  end

  if type(c.debt) == "table" then
    if side_idx == 1 then
      push_section("owed", {"owes now " .. c.debt.owes_text})
      push_section("at death", {
        "if he dies, a living creditor collects what his estate can pay; the rest is written off, and nothing is paid if both have died",
      })
    else
      push_section("repaid", {
        "repaid so far " .. c.debt.repaid_text,
        "wages booked in all " .. c.debt.booked_text,
      })
      push_section("at death", {"if he dies, the debt is cancelled"})
    end
    return sections
  end

  local principal = side_items(c, side_idx, "principal")
  if #principal > 0 then
    push_section("the loan", {"the loan: " .. contract_document.bundle_text(principal)})
  end
  local initial = side_items(c, side_idx, "initial")
  if #initial > 0 then
    push_section("at the start", {contract_document.bundle_text(initial)})
  end
  local term = side_items(c, side_idx, "term")
  if #term > 0 then
    local period_heading = c.period_kind == "monthly" and "each month"
      or ("every " .. (c.period_days or 1) .. " days")
    push_section(period_heading, {contract_document.bundle_text(term)})
  end
  local gives_effects = type(other.protection_pm) == "number" or side_idx == 1
  if side_idx == 1 and c.winter_hospitality then
    push_section("each winter", {(c.winter_hospitality_days or 10) .. " days' hospitality"})
  end
  if side_idx == 1 and c.harvest_labour then
    local days = c.harvest_labour_days
    local text = days ~= nil and days ~= false and days > 0
      and ("labour on the demesne (" .. days .. " worker-days each in Aug and Sep)")
      or "labour on the demesne"
    push_section("each harvest", {text})
  end
  local final_items = side_items(c, side_idx, "final_payment")
  if #final_items > 0 then
    push_section("at the end", {fief_end_text(c, final_items)})
  end
  if type(other.protection_pm) == "number" and other.protection_pm > 0 and gives_effects then
    push_section("throughout", {"protection: +" .. points_text(other.protection_pm) .. " security"})
  end
  local has_fief = c.fief_end == "kept" or c.fief_end == "given_back"
  local fails = consequence_text(party, other, has_fief and final_items or {})
  if fails ~= nil then
    push_section("if he fails", {fails})
  end
  return sections
end

local function half_height(sections)
  local h = 23
  for _, sec in ipairs(sections) do
    h = h + 12 + #sec.lines * 9 + 3
  end
  return h
end

local function clamp_doc_position(self, x, y)
  local vw = env.view ~= nil and env.view.width or 800
  local vh = env.view ~= nil and env.view.height or 600
  local max_x = math.max(0, vw - self.outer_w)
  local max_y = math.max(0, vh - self.outer_h)
  return ui.snap(math.max(0, math.min(x, max_x))), ui.snap(math.max(0, math.min(y, max_y)))
end

local function clear_visuals(self)
  self.result:destroy()
  self.result = draw.view()
  if self.close_button ~= nil then self.close_button:destroy(); self.close_button = nil end
  if self.bg_frame ~= nil then self.bg_frame:destroy(); self.bg_frame = nil end
  if self.body_key ~= nil then
    pointer.unregister(self.body_key)
    render.set_hit(self.body_key, nil, self.group)
    self.body_key = nil
  end
end

local function paying_party(c)
  for _, dir in ipairs(c.directions or {}) do
    if type(dir.term) == "table" and #dir.term > 0 then
      return c.parties[(dir.payer or 0) + 1] or c.parties[2]
    end
  end
  for _, dir in ipairs(c.directions or {}) do
    if type(dir.principal) == "table" and #dir.principal > 0 then
      return c.parties[(dir.payer or 0) + 1] or c.parties[2]
    end
  end
  return c.directions[1] ~= nil and c.parties[c.directions[1].payer + 1] or c.parties[2]
end

local function render_doc(self)
  if self.closed then return end
  clear_visuals(self)
  local c = self.contract
  local col_w = (DOC_W - 36) // 2
  local left_sections = build_half_sections(c, 0, col_w)
  local right_sections = build_half_sections(c, 1, col_w)
  local halves_h = math.max(half_height(left_sections), half_height(right_sections))
  local footer_y = math.max(198, 38 + halves_h + 6)
  local owed = all_arrears_items(c)
  local footer_h = (#owed > 0 and c.in_arrears) and 56 or 46
  local doc_h = math.max(MIN_DOC_H, footer_y + footer_h)

  self.outer_w, self.outer_h = DOC_W * P, doc_h * P
  self.x, self.y = clamp_doc_position(self, self.x, self.y)
  render.set_group_offset(self.group, self.x, self.y)

  local paper = theme.colour("parchment")
  local edge = theme.colour("parchment_edge")
  local ink = theme.colour("ink")
  local ink_dim = theme.colour("ink_dim")
  local ink_red = theme.colour("ink_red")
  local ink_green = theme.colour("ink_green")
  local seal = theme.colour("seal")

  self.bg_frame = frame.new{
    x = 0, y = 0, width = self.outer_w, height = self.outer_h, cut = 3, corners = "tl_br",
    fill = paper, line = edge, group = self.group,
  }
  -- Double ruled inner border (make_contracts_views_r3.py).
  for _, inset in ipairs({4, 6}) do
    local rw, rh = DOC_W - 2 * inset, doc_h - 2 * inset
    draw.rect(self.result, self.group, inset, inset, rw, 1, edge)
    draw.rect(self.result, self.group, inset, inset + rh - 1, rw, 1, edge)
    draw.rect(self.result, self.group, inset, inset, 1, rh, edge)
    draw.rect(self.result, self.group, inset + rw - 1, inset, 1, rh, edge)
  end

  -- Wax seal in the top-right corner inside the ruled border.
  local sx, sy = DOC_W - 32, 10
  draw.rect(self.result, self.group, sx + 1, sy, 7, 9, seal)
  draw.rect(self.result, self.group, sx, sy + 1, 9, 7, seal)
  draw.rect(self.result, self.group, sx + 2, sy + 2, 5, 5, edge)
  draw.rect(self.result, self.group, sx + 3, sy + 3, 3, 3, seal)

  -- Heading (§3.1): kind + custom, then date and term (no place).
  local custom = type(c.culture) == "string" and c.culture ~= ""
    and (", by " .. contract_document.culture_label(c.culture) .. " custom") or ""
  local title = contract_document.kind_label(c.kind) .. custom
  local sub = "made " .. contract_document.date_text(c.made) .. ", " .. contract_document.term_text(c)
  draw.text(self.result, self.group, (DOC_W - draw.width(title)) // 2, 10, title, ink)
  draw.text(self.result, self.group, (DOC_W - draw.width(sub, "small")) // 2, 22, sub, ink_dim, "small")

  -- Two halves side by side with centre divider.
  local mid = DOC_W // 2
  draw.rect(self.result, self.group, mid, 36, 1, footer_y - 40, edge)

  local function draw_half(x, side_idx, sections)
    local party = c.parties[side_idx + 1]
    local heading = type(c.debt) == "table" and ("the " .. party.side) or ("the " .. party.side .. " gives")
    local who = (party.pop_kind ~= "" and party.pop_kind or "unknown") .. " at " .. contract_document.place_label(party.place)
    draw.text(self.result, self.group, x, 38, heading, ink)
    draw.text(self.result, self.group, x, 49, draw.clip(who, col_w, "small"), ink_dim, "small")
    local yy = 61
    for _, sec in ipairs(sections) do
      draw.text(self.result, self.group, x, yy, sec.title, ink, "small")
      local tw = draw.width(sec.title, "small")
      draw.rect(self.result, self.group, x + tw + 3, yy + 4, math.max(1, col_w - tw - 3), 1, edge)
      yy = yy + 12
      for _, line in ipairs(sec.lines) do
        draw.text(self.result, self.group, x + 3, yy, line, ink, "small")
        yy = yy + 9
      end
      yy = yy + 3
    end
  end

  draw_half(12, 0, left_sections)
  draw_half(mid + 6, 1, right_sections)

  -- Footer timeline (§3.3 & §3a).
  local tx, tw = 16, DOC_W - 32
  draw.text(self.result, self.group, tx, footer_y, "the term", ink, "small")
  if type(c.debt) == "table" then
    draw.text(self.result, self.group, tx, footer_y + 12,
      "since " .. contract_document.date_text(c.made) .. ", no fixed end", ink_dim, "small")
  elseif c.open_ended or type(c.duration_periods) ~= "number" or type(c.end_date) ~= "table" then
    draw.text(self.result, self.group, tx, footer_y + 12,
      "since " .. contract_document.date_text(c.made) .. ", no fixed end", ink_dim, "small")
    local elapsed = c.elapsed_periods or 0
    draw.text(self.result, self.group, tx, footer_y + 23,
      "elapsed " .. elapsed .. (elapsed == 1 and " period" or " periods"), ink, "small")
  else
    local range_str = contract_document.date_text(c.made) .. " - " .. contract_document.date_text(c.end_date)
    draw.text(self.result, self.group, tx + tw, footer_y, range_str, ink_dim, "small", "right")
    local by = footer_y + 12
    -- Track border
    draw.rect(self.result, self.group, tx, by, tw, 1, edge)
    draw.rect(self.result, self.group, tx, by + 4, tw, 1, edge)
    draw.rect(self.result, self.group, tx, by, 1, 5, edge)
    draw.rect(self.result, self.group, tx + tw - 1, by, 1, 5, edge)
    local total = math.max(1, c.duration_periods)
    local elapsed = math.min(total, math.max(0, c.elapsed_periods or 0))
    local fill = (tw * elapsed * 2 + total) // (2 * total)
    if fill > 0 then
      draw.rect(self.result, self.group, tx, by + 1, fill, 3, ink_green)
    end
    local step = c.period_kind == "monthly" and 12 or math.max(1, 365 // (c.period_days or 1))
    for p = 0, total, step do
      local tick_x = math.min(tx + tw - 1, tx + (tw * p * 2 + total) // (2 * total))
      draw.rect(self.result, self.group, tick_x, by - 1, 1, 7, ink)
    end
    -- Today marker (+ single aggregate red mark if in arrears).
    local today_x = math.min(tx + tw - 1, tx + fill)
    if c.in_arrears then
      draw.rect(self.result, self.group, math.max(tx, today_x - 1), by - 1, 2, 7, ink_red)
    else
      draw.rect(self.result, self.group, today_x, by - 1, 1, 7, ink)
    end
    local today_w = draw.width("today", "small")
    local label_x = math.max(tx, math.min(tx + tw - today_w, today_x - today_w // 2))
    draw.text(self.result, self.group, label_x, by + 8, "today", ink, "small")

    local line_y = by + 19
    if c.in_arrears and #owed > 0 then
      draw.text(self.result, self.group, tx, line_y, "owed now: " .. contract_document.bundle_text(owed), ink_red, "small")
      line_y = line_y + 10
    end
    local unit = c.period_kind == "monthly" and "months" or "periods"
    local paying = paying_party(c)
    local summary = "elapsed " .. elapsed .. " of " .. total .. " " .. unit .. "  ·  credit " .. points_text(paying.credit_pm)
    draw.text(self.result, self.group, tx, line_y, summary, ink, "small")
  end

  -- Register body hit BEFORE close button so close button takes top priority inside this group.
  self.body_key = ui.key("contract_doc_body")
  render.set_hit(self.body_key, {{x = 0, y = 0, width = self.outer_w, height = self.outer_h}}, self.group)
  pointer.register(self.body_key, self, self)

  local close_w = button.measure("x")
  self.close_button = button.new{
    x = self.outer_w - close_w - 8 * P,
    y = 8 * P,
    text = "x",
    kind = "window",
    group = self.group,
    owner = self,
    on_click = function() self:close() end,
  }
end

function Document:on_child_down()
  self:raise()
end

function Document:on_event(event, eligible)
  if self.closed or eligible == false then return end
  if event.kind == "down" and event.key == self.body_key then
    self:raise()
    self.drag = {x = event.x, y = event.y, left = self.x, top = self.y}
    pointer.pressed(self.body_key, true)
  elseif (event.kind == "move" or event.kind == "up") and self.drag ~= nil then
    local nx, ny = clamp_doc_position(self, self.drag.left + event.x - self.drag.x, self.drag.top + event.y - self.drag.y)
    self.x, self.y = nx, ny
    render.set_group_offset(self.group, self.x, self.y)
    if event.kind == "up" then
      self.drag = nil
      pointer.pressed(self.body_key, false)
    end
  elseif event.kind == "cancel" then
    self.drag = nil
    pointer.pressed(self.body_key, false)
  end
end

function Document:on_hover() end
function Document:on_overflow()
  self.drag = nil
  if self.body_key ~= nil then pointer.pressed(self.body_key, false) end
end
function Document:functional() return false end

function Document:raise()
  if self.closed then return end
  for index, candidate in ipairs(open_docs) do
    if candidate == self then
      table.remove(open_docs, index)
      open_docs[#open_docs + 1] = self
      break
    end
  end
  windows.restack()
end

function Document:close()
  if self.closed then return end
  self.closed = true
  clear_visuals(self)
  pointer.unregister_owner(self)
  if self.group ~= nil then render.destroy_group(self.group); self.group = nil end
  for index, candidate in ipairs(open_docs) do
    if candidate == self then table.remove(open_docs, index); break end
  end
  windows.restack()
end

function Document:is_open()
  return not self.closed
end

-- ---------------------------------------------------------------------------------------------------------------------------------
-- Public lifecycle
-- ---------------------------------------------------------------------------------------------------------------------------------

function contract_document.init(spec)
  env.view = spec.view
end

function contract_document.groups()
  local out = {}
  for _, doc in ipairs(open_docs) do
    if doc.group ~= nil then out[#out + 1] = doc.group end
  end
  return out
end

function contract_document.documents()
  return open_docs
end

function contract_document.open_count()
  return #open_docs
end

function contract_document.is_open(contract_number)
  for _, doc in ipairs(open_docs) do
    if doc.contract.number == contract_number then return true end
  end
  return false
end

function contract_document.close_all()
  local copy = {table.unpack(open_docs)}
  for _, doc in ipairs(copy) do doc:close() end
end

local function find_contract(number, hint_place, pop_id, revision)
  if game == nil or game.place == nil then return nil end
  if hint_place ~= nil then
    local ok, place = pcall(game.place, hint_place, revision)
    if ok and place ~= nil then
      for _, pop in ipairs(place.pops or {}) do
        if pop.id == pop_id then
          for _, c in ipairs(pop.contracts or {}) do
            if c.number == number then return c, hint_place end
          end
        end
      end
    end
  end
  if game.places ~= nil then
    local ok, places = pcall(game.places)
    if ok and places ~= nil then
      for _, row in ipairs(places) do
        local p_ok, place = pcall(game.place, row.id, revision)
        if p_ok and place ~= nil then
          for _, pop in ipairs(place.pops or {}) do
            if pop.id == pop_id then
              for _, c in ipairs(pop.contracts or {}) do
                if c.number == number then return c, row.id end
              end
            end
          end
        end
      end
    end
  end
  return nil
end

function contract_document.refresh(revision, world)
  if #open_docs == 0 then return end
  local copy = {table.unpack(open_docs)}
  for _, doc in ipairs(copy) do
    if world ~= nil and doc.world ~= world then
      doc:close()
    elseif revision ~= nil and revision ~= doc.revision and doc.pop_id ~= nil then
      local updated, new_place = find_contract(doc.contract.number, doc.place, doc.pop_id, revision)
      if updated ~= nil then
        doc.contract = updated
        doc.place = new_place
        doc.revision = revision
        render_doc(doc)
      elseif doc.place ~= nil then
        local ok = pcall(game.place, doc.place, revision)
        if ok then doc:close() end
      end
    end
  end
end

function contract_document.relabel()
  for _, doc in ipairs(open_docs) do
    render_doc(doc)
  end
end

function contract_document.fit()
  for _, doc in ipairs(open_docs) do
    local nx, ny = clamp_doc_position(doc, doc.x, doc.y)
    doc.x, doc.y = nx, ny
    render.set_group_offset(doc.group, doc.x, doc.y)
  end
end

function contract_document.open(spec)
  local c = spec.contract
  if type(c) ~= "table" then error("contract_document.open: missing contract", 2) end
  for _, existing in ipairs(open_docs) do
    if existing.contract.number == c.number and (spec.world == nil or existing.world == spec.world) then
      existing:raise()
      return existing
    end
  end
  local vw = env.view ~= nil and env.view.width or 800
  local vh = env.view ~= nil and env.view.height or 600
  local offset = (#open_docs % 6) * STAGGER * P
  local base_x = ui.snap((vw - DOC_W * P) / 2)
  if type(spec.avoid_right) == "number" and spec.avoid_right + 8 * P + DOC_W * P <= vw then
    base_x = ui.snap(spec.avoid_right + 8 * P)
  end
  local self = setmetatable({
    contract = c,
    revision = spec.revision,
    world = spec.world,
    place = spec.place,
    pop_id = spec.pop_id,
    x = base_x + offset,
    y = ui.snap((vh - MIN_DOC_H * P) / 2) + offset,
    group = ui.create_group(),
    result = draw.view(),
    closed = false,
  }, Document)
  open_docs[#open_docs + 1] = self
  render_doc(self)
  windows.restack()
  return self
end

return contract_document
