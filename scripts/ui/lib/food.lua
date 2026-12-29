-- Shared food-for-the-year bar layout, readout, and detailed tooltip with twelve measured monthly columns.
local theme = require("lib.theme")
local time = require("lib.time")
local food = {}

local MAX_PM = 2000
local GAIN_BAR_COLOUR = 'term'
local LOSS_BAR_COLOUR = 'ink_red'
local GAIN_TEXT_COLOUR = 'term'
local LOSS_TEXT_COLOUR = 'over_limit'
local MONTHS = {'Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'}

local function format_month_pair(pair)
  if type(pair) ~= 'table' or type(pair.year) ~= 'number' or type(pair.month) ~= 'number' then
    return nil
  end
  local name = MONTHS[pair.month] or string.format('%02d', pair.month)
  return name .. ' ' .. tostring(pair.year)
end

local function format_kcal(value)
  local f = value + 0.0
  local abs = math.abs(f)
  local sign = f < 0 and '-' or ''
  if abs >= 1000000.0 then return string.format('%s%.2fM', sign, abs / 1000000.0) end
  if abs >= 1000.0 then return string.format('%s%.1fk', sign, abs / 1000.0) end
  return string.format('%s%.0f', sign, math.floor(abs + 0.5))
end

local function format_signed_kcal(value)
  local f = value + 0.0
  if f > 0.0 then return '+' .. format_kcal(f) end
  if f < 0.0 then return format_kcal(f) end
  return '0'
end

-- Overflow-safe whole-number formatting for float quantities that can exceed signed 64-bit integer range.
local function format_whole(value)
  local f = math.floor((value + 0.0) + 0.5)
  return string.format('%.0f', f)
end

-- One shared half-up hundredths rounding convention across main readout, previous value, tooltip, delta, and bar.
local function hundredths(pm)
  return math.floor((pm + 0.0) / 10.0 + 0.5)
end

local function format_hundredths(h)
  return string.format('%.2f', (h + 0.0) / 100.0)
end

function food.label(value)
  return type(value) == 'number' and format_hundredths(hundredths(value)) or '—'
end

-- Whole kcal of any size (CK-642): these never multiply two large numbers, so nothing overflows and results are exact.
-- floor(part * factor / whole) and what is left over, for 0 <= part < whole and a factor below 2^20.
local function mul_div(part, factor, whole)
  local quotient, left = 0, 0
  local function add(value)
    if left >= whole - value then
      left = left - (whole - value)
      quotient = quotient + 1
    else
      left = left + value
    end
  end
  for bit = 19, 0, -1 do
    quotient = quotient * 2
    add(left)
    if (factor >> bit) & 1 == 1 then add(part) end
  end
  return quotient, left
end

function food.format_int(value)
  return math.type(value) == 'integer' and tostring(value) or string.format('%.0f', value)
end

-- The meal as a whole percentage of the burn, half up; 1000 for anything above 999, which no supper reaches.
function food.meal_pct(eaten, burn)
  if burn <= 0 then return nil end
  if eaten // burn >= 10 then return 1000 end
  local pct, left = mul_div(eaten % burn, 100, burn)
  pct = eaten // burn * 100 + pct + (left >= burn - left and 1 or 0)
  return pct > 999 and 1000 or pct
end

-- How every tooltip shows a meal's percentage: its text and its colour's name.
function food.meal_readout(eaten, burn)
  local pct = food.meal_pct(eaten, burn)
  if pct == nil then return nil end
  return (pct > 999 and '>999' or food.format_int(pct)) .. '%', pct >= 95 and 'number' or (pct >= 75 and 'lock' or 'over_limit')
end

function food.is_gorging(f)
  local eaten, burn = f.eaten_kcal or 0, f.burn_kcal or 0
  if f.meal_recorded == false or burn <= 0 then return false end
  local threshold = (f.status_thresholds_pm or {})[3] or 1100
  local times = eaten // burn
  if times ~= threshold // 1000 then return times > threshold // 1000 end
  local above, left = mul_div(eaten % burn, 1000, burn)
  return above > threshold % 1000 or (above == threshold % 1000 and left > 0)
end

-- The eating bar's fill: full at twice the burn.
function food.eating_bar_fill(eaten, burn, width, meal_recorded)
  if meal_recorded == false or burn <= 0 or eaten <= 0 or width <= 0 then return 0 end
  if eaten // burn >= 2 then return width end
  -- A figure past Lua's integers is a float; the fill is a whole number of pixels either way.
  return math.floor((eaten // burn * width + mul_div(eaten % burn, width, burn)) // 2)
end

function food.status_colour(score_pm, thresholds)
  if type(score_pm) ~= 'number' then return 'dim' end
  local t = thresholds or {900, 600}
  return score_pm < t[2] and 'over_limit' or (score_pm < t[1] and 'lock' or 'number')
end

function food.status_word(score_pm, thresholds)
  local t = thresholds or {900, 600}
  return score_pm < t[2] and 'shortage' or (score_pm < t[1] and 'caution' or 'sufficient')
end

function food.readout(score_pm, prev_pm)
  local main = food.label(score_pm)
  if type(score_pm) == 'number' and type(prev_pm) == 'number' then
    local delta_h = hundredths(score_pm) - hundredths(prev_pm)
    if delta_h > 0 then
      return main, '+' .. format_hundredths(delta_h), GAIN_TEXT_COLOUR
    elseif delta_h < 0 then
      return main, '-' .. format_hundredths(-delta_h), LOSS_TEXT_COLOUR
    end
    return main, '0.00', 'dim'
  end
  return main, nil, nil
end

-- Option A two-color bar geometry in whole font pixels on a 0..2.00 track:
--   base segment: current status level (green / amber / red)
--   gain (+delta): base fills 0..prev, cyan cap fills prev..cur (whenever prev_pm < 2000)
--   loss (-delta): base fills 0..cur, rust tail fills cur..prev (whenever score_pm < 2000, reserving the final pixel if both round to width)
--   both >= 2000: bar stays full (base = width, no delta quad); the signed readout carries the off-scale change.
-- Guarantees a visible pixel outside the opaque center tick at `width // 2` whenever an on-scale rounded delta is non-zero.
function food.delta_segments(score_pm, prev_pm, width)
  if type(score_pm) ~= 'number' or type(width) ~= 'number' or width <= 0 then
    return 0, 0, 0, nil
  end
  local function px(pm)
    if pm <= 0 then return 0 end
    local n = math.floor(math.min(1.0, (pm + 0.0) / MAX_PM) * width + 0.5)
    return math.max(1, math.min(width, n))
  end
  local cur_px = px(score_pm)
  if type(prev_pm) ~= 'number' then
    return cur_px, 0, 0, nil
  end
  local delta_h = hundredths(score_pm) - hundredths(prev_pm)
  local tick_px = math.floor(width / 2)
  if delta_h > 0 then
    if prev_pm >= MAX_PM then
      return cur_px, 0, 0, nil
    end
    local prev_px = px(prev_pm)
    local base_w = math.min(prev_px, cur_px)
    local delta_w = cur_px - base_w
    if delta_w == 0 and cur_px > 0 then
      base_w = cur_px - 1
      delta_w = 1
    end
    -- Keep a 1-px gain cap from disappearing completely under the opaque 1-px center tick.
    if delta_w == 1 and base_w == tick_px then
      if base_w > 0 then
        base_w = base_w - 1
        delta_w = 2
      elseif base_w + 1 < width then
        delta_w = 2
      end
    end
    return base_w, base_w, delta_w, delta_w > 0 and GAIN_BAR_COLOUR or nil
  elseif delta_h < 0 then
    if score_pm >= MAX_PM then
      return cur_px, 0, 0, nil
    end
    local prev_px = px(prev_pm)
    local base_w = cur_px
    local delta_x = cur_px
    local delta_w = math.max(0, prev_px - cur_px)
    if delta_w == 0 then
      if cur_px < width then
        delta_w = 1
      elseif width > 0 then
        -- Both endpoints rounded to the right edge (e.g. 1994 vs 2000): reserve the final pixel for the loss.
        base_w = width - 1
        delta_x = width - 1
        delta_w = 1
      end
    end
    -- Keep a 1-px loss tail from disappearing completely under the opaque 1-px center tick.
    if delta_w == 1 and delta_x == tick_px and delta_x + 1 < width then
      delta_w = 2
    end
    return base_w, delta_x, delta_w, delta_w > 0 and LOSS_BAR_COLOUR or nil
  end
  return cur_px, 0, 0, nil
end

function food.place_data(place)
  local summary = type(place.food_summary) == 'table' and place.food_summary or {}
  return {
    kind = 'place',
    sustainability_pm = place.sustainability_pm,
    year = place.food_year,
    status_thresholds_pm = place.food_status_thresholds_pm,
    meal_recorded = summary.meal_recorded,
    no_meal_reason = summary.no_meal_reason,
    burn_kcal = summary.burn_kcal,
    meal_burn_kcal = summary.meal_burn_kcal,
    eaten_kcal = summary.eaten_kcal,
    supper_at = summary.supper_at,
    counted_at = summary.counted_at,
    live_failed = summary.live_failed,
    coverage_now_pm = summary.coverage_now_pm,
    held_kcal = summary.held_kcal,
    inbound_kcal = summary.inbound_kcal,
    expected_in_kcal = summary.expected_in_kcal,
    expected_out_kcal = summary.expected_out_kcal,
    net_expected_kcal = summary.net_expected_kcal,
    shortfall_kcal = summary.shortfall_kcal,
    need_kcal = summary.need_kcal,
    produced_kcal = summary.produced_kcal,
    used_kcal = summary.used_kcal,
    lost_kcal = summary.lost_kcal,
    month_closed = summary.month_closed,
    month_date = summary.month_date,
    previous_sustainability_pm = summary.previous_sustainability_pm,
    previous_month = summary.previous_month,
  }
end

-- Measured column geometry in the `small` tooltip font so proportional glyphs align across all 12 columns.
function food.chart_metrics()
  local axis_w = 0
  for _, label in ipairs({'2.0 |', '1.5 |', '1.0 |', '0.5 |'}) do
    axis_w = math.max(axis_w, font.layout(label, 'small').width)
  end
  axis_w = axis_w + 3
  local col_w = 0
  for _, sample in ipairs({'00', '--', '-|', '||'}) do
    col_w = math.max(col_w, font.layout(sample, 'small').width)
  end
  col_w = col_w + 3
  return axis_w, col_w
end

local function append_chart(lines, months, thresholds)
  local axis_w, col_w = food.chart_metrics()
  for level = 4, 1, -1 do
    local row = {{text = string.format('%.1f |', level * 0.5), colour = theme.colour('dim'), width = axis_w, align = 'left'}}
    for index = 1, 12 do
      local month = months[index]
      if month ~= nil then
        local colour = food.status_colour(month.score_pm, thresholds)
        local filled = month.score_pm >= level * 500
        local mark = level == 2 and '--' or ' '
        row[#row + 1] = {
          text = filled and (level == 2 and '-|' or '||') or mark,
          colour = theme.colour(filled and colour or 'dim'),
          width = col_w,
          align = 'center',
        }
      else
        row[#row + 1] = {
          text = level == 2 and '--' or ' ',
          colour = theme.colour('dim'),
          width = col_w,
          align = 'center',
        }
      end
    end
    lines[#lines + 1] = row
  end
  local labels = {{text = ' ', colour = theme.colour('dim'), width = axis_w, align = 'left'}}
  for index = 1, 12 do
    local month = months[index]
    labels[#labels + 1] = {
      text = month ~= nil and string.format('%02d', month.month) or '--',
      colour = theme.colour('dim'),
      width = col_w,
      align = 'center',
    }
  end
  lines[#lines + 1] = labels
  lines[#lines + 1] = 'Each column is the start of the coming month; - marks the full need.'
end

local function uncounted_line()
  return {{text = 'Current stores could not be counted.', colour = theme.colour('dim')}}
end

-- What the household or place can count on by its leanest day (CK-786). These amounts add up to `In all`, never to the last supper's
-- headline (CK-641). A place's are its households' own, each to its own leanest day.
local function append_counted_now(lines, data)
  if type(data.burn_kcal) ~= 'number' or data.burn_kcal <= 0 then return end
  if type(data.need_kcal) ~= 'number' or data.need_kcal <= 0 then return end
  local burn, need = data.burn_kcal + 0.0, data.need_kcal + 0.0
  local function share(kcal) return string.format('%.2f of need', (kcal + 0.0) / need) end
  local days = data.kind == 'place' and '' or (', ' .. format_whole(need / burn) .. ' days')
  lines[#lines + 1] = {'Need to the leanest day: ', format_kcal(need), ' kcal (', format_kcal(burn), '/day' .. days .. ')'}
  if type(data.counted_at) == 'table' then
    lines[#lines + 1] = {{text = 'Counted ' .. time.date(data.counted_at), colour = theme.colour('dim')}}
  end
  if type(data.held_kcal) ~= 'number' then return end
  lines[#lines + 1] = {
    'In stores: ', format_kcal(data.held_kcal), ' kcal (' .. share(data.held_kcal) .. ' · ',
    format_whole((data.held_kcal + 0.0) / burn) .. ' days)',
  }
  local all = data.held_kcal + 0.0
  if type(data.expected_in_kcal) == 'number' and type(data.expected_out_kcal) == 'number' then
    local net = type(data.net_expected_kcal) == 'number' and data.net_expected_kcal
      or (data.expected_in_kcal + 0.0) - (data.expected_out_kcal + 0.0)
    all = all + net
    lines[#lines + 1] = {
      'Expected by then: ', format_signed_kcal(net),
      ' kcal (+', format_kcal(data.expected_in_kcal), ' in / -', format_kcal(data.expected_out_kcal), ' out)',
    }
  end
  if type(data.inbound_kcal) == 'number' then
    all = all + data.inbound_kcal
    lines[#lines + 1] = {'Cargo home by then: ', format_kcal(data.inbound_kcal), ' kcal (' .. share(data.inbound_kcal) .. ')'}
  end
  if type(data.shortfall_kcal) == 'number' and data.shortfall_kcal > 0 then
    all = all + data.shortfall_kcal
    lines[#lines + 1] = {
      'Shortfall counted as zero: +', format_kcal(data.shortfall_kcal), ' kcal (' .. share(data.shortfall_kcal) .. ')',
    }
  end
  lines[#lines + 1] = {'In all: ', format_kcal(all), ' kcal (' .. share(all) .. ')'}
end

local function append_last_meal(lines, data, recorded)
  if not recorded then
    local text = data.no_meal_reason == 'not_recorded' and 'none recorded at the last supper' or 'no meal yet'
    lines[#lines + 1] = {'Last meal: ', {text = text, colour = theme.colour('dim')}}
    return
  end
  -- A table without the supper's own burn has one burn for both.
  local burn = type(data.meal_burn_kcal) == 'number' and data.meal_burn_kcal or data.burn_kcal
  if type(data.eaten_kcal) ~= 'number' or type(burn) ~= 'number' or burn <= 0 then return end
  local pct, colour = food.meal_readout(data.eaten_kcal, burn)
  lines[#lines + 1] = {
    'Last meal: ',
    {text = format_kcal(data.eaten_kcal) .. ' / ' .. format_kcal(burn) .. ' kcal (' .. pct .. ')',
      colour = theme.colour(colour)},
  }
end

function food.year_tooltip(data)
  data = data or {}
  local score = data.sustainability_pm
  local thresholds = data.status_thresholds_pm or {900, 600}
  local months = type(data.year) == 'table' and data.year or {}
  local lines = {title = 'food for the year'}

  if type(score) ~= 'number' then
    if data.live_failed == true then
      lines[#lines + 1] = uncounted_line()
    elseif data.no_meal_reason == 'nobody_home' then
      lines[#lines + 1] = 'Nobody is at home to feed.'
    else
      lines[#lines + 1] = 'No food coverage recorded yet.'
    end
    append_chart(lines, months, thresholds)
    return lines
  end

  local recorded = data.meal_recorded ~= false
  local st_colour = food.status_colour(score, thresholds)
  local basis = 'Estimate now: '
  if recorded then
    local at = data.supper_at
    basis = type(at) == 'table' and string.format('Last supper, %d %s: ', at.day, MONTHS[at.month]) or 'Last supper: '
  end
  lines[#lines + 1] = {
    basis,
    {text = food.label(score) .. ' of need', colour = theme.colour(st_colour)},
    ' · ',
    {text = food.status_word(score, thresholds), colour = theme.colour(st_colour)},
  }

  local prev = data.previous_sustainability_pm
  if type(prev) == 'number' then
    local _, dtext, dcol = food.readout(score, prev)
    local ref = format_month_pair(data.previous_month) or 'prior month'
    lines[#lines + 1] = {
      'vs. ' .. ref .. ': ',
      {text = dtext, colour = theme.colour(dcol)},
      ' (from ' .. food.label(prev) .. ')',
    }
  else
    lines[#lines + 1] = {
      'Month-over-month: ',
      {text = '— (no prior month yet)', colour = theme.colour('dim')},
    }
  end

  if data.live_failed == true then
    lines[#lines + 1] = uncounted_line()
  else
    append_counted_now(lines, data)
  end
  append_last_meal(lines, data, recorded)

  local month_label = format_month_pair(data.month_date)
  if data.kind == 'place' and type(data.produced_kcal) == 'number' then
    local used = data.used_kcal or 0
    local lost = data.lost_kcal or 0
    local local_net = (data.produced_kcal + 0.0) - (used + 0.0) - (lost + 0.0)
    local month_head = (data.month_closed and 'Last closed month' or 'Month in progress')
      .. (month_label and (' (' .. month_label .. ')') or '')
    lines[#lines + 1] = {
      month_head .. ': ',
      {text = '+' .. format_kcal(data.produced_kcal), colour = theme.colour('number')},
      ' prod · ',
      {text = '-' .. format_kcal(used), colour = theme.colour('lock')},
      ' used · ',
      {text = '-' .. format_kcal(lost), colour = theme.colour('over_limit')},
      ' lost (' .. format_signed_kcal(local_net) .. ')',
    }
  elseif data.kind ~= 'place' and type(data.last_month_in_kcal) == 'number' then
    local out = data.last_month_out_kcal or 0
    local pop_net = (data.last_month_in_kcal + 0.0) - (out + 0.0)
    local seeded = data.month_includes_seed == true or not data.month_closed
    local base_head = data.month_closed and 'Last closed month' or 'Month in progress'
    local detail
    if month_label and seeded then detail = ' (' .. month_label .. ', includes opening seed)'
    elseif month_label then detail = ' (' .. month_label .. ')'
    elseif seeded then detail = ' (includes opening seed)'
    else detail = '' end
    lines[#lines + 1] = {
      base_head .. detail .. ': Receipts ',
      {text = '+' .. format_kcal(data.last_month_in_kcal), colour = theme.colour('number')},
      ' · Payouts ',
      {text = '-' .. format_kcal(out), colour = theme.colour('over_limit')},
      ' (net ' .. format_signed_kcal(pop_net) .. ')',
    }
  end

  append_chart(lines, months, thresholds)
  return lines
end

return food
