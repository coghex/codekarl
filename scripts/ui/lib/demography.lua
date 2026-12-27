-- Population and health sections, rendered from the immutable economy view.
local draw = require('lib.draw')
local text = require('lib.text')
local theme = require('lib.theme')
local relations = require('lib.character_relations')
local food_display = require('lib.food')
local ui = {}

local function sum(month)
  local n = 0
  for _, cause in ipairs(month.deaths or {}) do n = n + cause.men + cause.women end
  return n
end
local function monthly_tip(month)
  local lines = {month.label or 'month', 'births: ' .. month.birth_men .. ' men, ' .. month.birth_women .. ' women',
    'stillbirths: ' .. month.still_men .. ' men, ' .. month.still_women .. ' women',
    'mothers lost: ' .. month.mothers_lost}
  for _, row in ipairs(month.deaths or {}) do
    lines[#lines + 1] = row.cause:gsub('_', ' ') .. ': ' .. (row.men + row.women)
  end
  return lines
end
local function bar(result, group, x, y, width, value, maximum, colour)
  draw.rect(result, group, x, y, width, 3, theme.colour('track'))
  draw.rect(result, group, x, y, draw.bar_fill(value, math.max(1, maximum), width), 3, theme.colour(colour or 'number'))
end

function ui.people(pop, width, kit)
  local d = pop.demography or {stages = {}, months = {}, employed_men = 0, employed_women = 0, free_men = 0, free_women = 0}
  local stages, months = d.stages or {}, d.months or {}
  local items = {}
  items[#items + 1] = relations.item_of(kit, 160, function(result, group, y, _, hits)
    kit.heading(result, group, 0, y, width, 'people')
    local middle = width // 2
    local side = math.max(1, middle - 25)
    local maximum = 1
    for _, stage in ipairs(stages) do maximum = math.max(maximum, stage.men, stage.women) end
    for index, stage in ipairs(stages) do
      local row_y = 12 + (index - 1) * 14
      local men = draw.bar_fill(stage.men, maximum, side)
      local women = draw.bar_fill(stage.women, maximum, side)
      draw.rect(result, group, middle - 22 - men, y + row_y + 4, men, 4, theme.colour('pop_men'))
      draw.rect(result, group, middle + 22, y + row_y + 4, women, 4, theme.colour('pop_women'))
      draw.text(result, group, middle - draw.width(stage.stage, 'small') // 2, y + row_y, stage.stage, theme.colour('dim'), 'small')
      hits[#hits + 1] = {x = middle - 22 - side, y = row_y, width = side, height = 11,
        content = {stage.stage .. ' men ' .. stage.men}}
      hits[#hits + 1] = {x = middle + 22, y = row_y, width = side, height = 11,
        content = {stage.stage .. ' women ' .. stage.women}}
    end
    local men, women = 0, 0
    for _, stage in ipairs(stages) do men, women = men + stage.men, women + stage.women end
    local adult = stages[3] or {men = 0, women = 0}
    local rows = {
      {'people', men, women}, {'employed', d.employed_men or 0, d.employed_women or 0},
      {'free to hire', d.free_men or 0, d.free_women or 0},
      {'workers', adult.men + adult.women, men + women - adult.men - adult.women},
    }
    for index, row in ipairs(rows) do
      local yy = 84 + (index - 1) * 17
      draw.text(result, group, 0, y + yy, row[1], theme.colour('term'), 'small')
      local total = row[2] + row[3]
      local bx = 70; local bw = math.max(1, width - bx)
      draw.rect(result, group, bx, y + yy + 4, bw, 3, theme.colour('track'))
      local first = draw.bar_fill(row[2], math.max(total, 1), bw)
      draw.rect(result, group, bx, y + yy + 4, first, 3, theme.colour('pop_men'))
      draw.rect(result, group, bx + first, y + yy + 4, total > 0 and bw - first or 0, 3, theme.colour('pop_women'))
      hits[#hits + 1] = {x = 0, y = yy, width = width, height = 11,
        content = row[1] == 'workers' and {'able workers ' .. row[2], 'dependents ' .. row[3]}
          or {'men ' .. row[2], 'women ' .. row[3]}}
    end
  end)
  items[#items + 1] = relations.item_of(kit, 67, function(result, group, y, _, hits)
    kit.heading(result, group, 0, y, width, 'births and deaths')
    local peak, seen = 1, {}
    for _, month in ipairs(months) do
      peak = math.max(peak, sum(month), month.birth_men + month.birth_women)
      for _, cause in ipairs(month.deaths or {}) do seen[cause.cause] = true end
    end
    local names, order = {}, {}
    for name in pairs(seen) do names[#names + 1] = name end
    table.sort(names); for index, name in ipairs(names) do order[name] = index end
    local step = width / 12
    for index = 1, 12 do
      local month = months[13 - index]
      if month then
        local x = math.floor((index - 1) * step); local w = math.max(1, math.floor(step) - 2)
        local accumulated, previous = 0, 0
        for _, cause in ipairs(month.deaths or {}) do
          accumulated = accumulated + cause.men + cause.women
          local top = math.floor(38 * accumulated / peak)
          draw.rect(result, group, x, y + 51 - top, w, top - previous,
            theme.colour('cause_' .. ((order[cause.cause] - 1) % 6 + 1)))
          previous = top
        end
        local birth_y = y + 51 - math.floor(38 * (month.birth_men + month.birth_women) / peak)
        draw.rect(result, group, x, birth_y, w, 1, theme.colour('text'))
        hits[#hits + 1] = {x = x, y = 12, width = w, height = 40, content = monthly_tip(month)}
      end
    end
  end)
  return items
end

function ui.health(pop, width, kit)
  local d = pop.demography or {stages = {}, diseases = {}, months = {}, current = {deaths = {}}}
  local stages, diseases = d.stages or {}, d.diseases or {}
  local items = {}
  items[#items + 1] = relations.item_of(kit, 67, function(result, group, y, _, hits)
    kit.heading(result, group, 0, y, width, 'health')
    local f = pop.food_energy or {}
    local eaten, burn = f.eaten_kcal or 0, f.burn_kcal or 0
    draw.text(result, group, 0, y + 13, 'eating', theme.colour('term'), 'small')
    local eating_w = width - 65
    draw.rect(result, group, 65, y + 17, eating_w, 3, theme.colour('track'))
    draw.rect(result, group, 65, y + 17, food_display.eating_bar_fill(eaten, burn, eating_w, f.meal_recorded), 3, theme.colour('number'))
    draw.rect(result, group, 65 + eating_w // 2, y + 15, 1, 7, theme.colour('text'))
    local food_tip = {}
    if f.meal_recorded == false then
      local reason = f.no_meal_reason or 'opening'
      local detail = reason == 'nobody_home' and 'nobody at home to feed'
        or (reason == 'not_recorded' and 'none recorded at the last supper' or 'no meal yet')
      if reason ~= 'nobody_home' and burn > 0 then detail = detail .. '; daily need ' .. food_display.format_int(burn) .. ' kcal' end
      food_tip[#food_tip + 1] = {'Last meal: ', {text = detail, colour = theme.colour('dim')}}
      -- The saved protein share is an earlier meal's.
      food_tip[#food_tip + 1] = {
        {text = 'protein: ', colour = theme.colour('term')},
        {text = reason == 'opening' and '— (no meal yet)' or '—', colour = theme.colour('dim')},
      }
    else
      if burn > 0 then
        local pct, pcol = food_display.meal_readout(eaten, burn)
        food_tip[#food_tip + 1] = {
          'Last meal: ',
          {text = food_display.format_int(eaten) .. ' / ' .. food_display.format_int(burn) .. ' kcal (' .. pct .. ')', colour = theme.colour(pcol)},
        }
      else
        food_tip[#food_tip + 1] = {
          'Last meal: ',
          {text = food_display.format_int(eaten) .. ' / 0 kcal', colour = theme.colour('dim')},
        }
      end
      food_tip[#food_tip + 1] = {
        {text = 'protein: ', colour = theme.colour('term')},
        {text = ((f.protein_pm or 0) // 10) .. '%', colour = theme.colour('number')},
        {text = ' of energy', colour = theme.colour('dim')},
      }
    end
    local names = {'vitamin C', 'vitamin A', 'iron', 'iodine', 'vitamin D & calcium'}
    local effects = {
      'scurvy & infection deaths',
      'death from infection',
      'anaemia (work & birth)',
      'stillbirth & disability',
      'rickets & infection deaths',
    }
    local limits = f.nutrient_thresholds_pm or {300, 400, 500, 500, 400}
    for index, value in ipairs(f.nutrients_pm or {}) do
      if names[index] ~= nil then
        local limit = limits[index] or 400
        local pct_s = (value // 10) .. '%'
        if value < limit then
          food_tip[#food_tip + 1] = {
            {text = names[index] .. ': ', colour = theme.colour('term')},
            {text = pct_s .. ' — ' .. effects[index], colour = theme.colour('over_limit')},
          }
        else
          food_tip[#food_tip + 1] = {
            {text = names[index] .. ': ', colour = theme.colour('term')},
            {text = pct_s, colour = theme.colour('number')},
          }
        end
      end
    end
    for _, good in ipairs(pop.food or {}) do
      food_tip[#food_tip + 1] = {{text = good.good:gsub('_', ' ') .. ': ' .. good.units .. ' ' .. good.unit, colour = theme.colour('dim')}}
    end
    hits[#hits + 1] = {x = 0, y = 13, width = width, height = 11, content = food_tip}
    local weighted, people, tip = 0, 0, {}
    for _, stage in ipairs(stages) do
      weighted = weighted + stage.men * stage.men_weight + stage.women * stage.women_weight
      people = people + stage.men + stage.women
      tip[#tip + 1] = stage.stage .. ' men ' .. (stage.men_weight // 10000) .. '%, women ' .. (stage.women_weight // 10000) .. '%'
    end
    tip[#tip + 1] = 'Nutrition and unmet necessities change weight over time.'
    -- The body of the adults (CK-459 §5): kilograms and height by sex, and strength against its baseline with why it moved.
    local body = d.body
    if body and body.mass_g then
      local function kg(cell) return string.format('%.1f', (body.mass_g[cell] or 0) / 1000) end
      local function cm(cell) return string.format('%.1f', (body.height_mm[cell] or 0) / 10) end
      local function points(value) return string.format('%.2f', (value or 0) / 1000) end
      tip[#tip + 1] = 'adults ' .. kg(5) .. ' kg men, ' .. kg(6) .. ' kg women; height ' .. cm(5) .. ' cm men, ' .. cm(6) .. ' cm women'
      for cell, name in ipairs({'men', 'women'}) do
        local now, base = body.strength_milli[4 + cell] or 0, body.strength_base_milli[cell] or 0
        local why = now > base and 'raised by heavy work and a well fed table' or (now < base and 'lowered by idleness or thin weight' or 'at its baseline')
        tip[#tip + 1] = 'strength ' .. name .. ' ' .. points(now) .. ' against ' .. points(base) .. ': ' .. why
      end
      if body.obese then tip[#tip + 1] = 'Obesity at ' .. ((body.obese_pm or 0) // 10) .. '%: childbirth deaths x1.3, heavy work output -10%, more heart disease and gout.' end
    end
    local weight = people == 0 and 0 or math.floor(weighted / people / 1000)
    draw.text(result, group, 0, y + 30, 'weight', theme.colour('term'), 'small')
    bar(result, group, 65, y + 34, width - 65, weight, 1500, weight > 1250 and 'lock' or nil)
    draw.rect(result, group, 65 + (width - 65) * 2 // 3, y + 32, 1, 7, theme.colour('text'))
    hits[#hits + 1] = {x = 0, y = 30, width = width, height = 11, content = tip}
    draw.text(result, group, 0, y + 47, 'clothing', theme.colour('term'), 'small')
    bar(result, group, 65, y + 51, width - 65, d.clothing_pm or 0, 1000)
    local condition = d.clothing_pm or 0
    hits[#hits + 1] = {x = 0, y = 47, width = width, height = 11,
      content = {'condition ' .. (condition // 10) .. '%',
        'annual coverage ' .. (d.clothing_days and ((d.clothing_days * 100 // 365) .. '%') or '—'),
        'cold exposure factor ' .. text.hundredths_text(3000 - 2 * condition)}}
  end)
  items[#items + 1] = relations.item_of(kit, 16 + #diseases * 22, function(result, group, y, _, hits)
    kit.heading(result, group, 0, y, width, 'disease and immunity')
    draw.text(result, group, width, y, 'sick / immune', theme.colour('dim'), 'small', 'right')
    local people = pop.workers + pop.dependents
    for index, disease in ipairs(diseases) do
      local yy = 13 + (index - 1) * 22
      draw.text(result, group, 0, y + yy, disease.id:gsub('_', ' '), theme.colour('term'), 'small')
      bar(result, group, 95, y + yy + 3, width - 95, disease.sick, people, 'number')
      bar(result, group, 95, y + yy + 11, width - 95, disease.immune, people, 'text')
      local deaths = 0
      for _, cause in ipairs((d.current or {}).deaths or {}) do if cause.cause == disease.id then deaths = cause.men + cause.women end end
      hits[#hits + 1] = {x = 0, y = yy, width = width, height = 20, content = {
        'cases ' .. disease.sick, 'deaths this month ' .. deaths, 'immune ' .. disease.immune,
        'work penalty ' .. (disease.work_penalty_pm // 10) .. '%', 'introduction ' .. (disease.introduction_ppm // 10000) .. '%'}}
    end
  end)
  local causes, total = {}, 0
  for _, month in ipairs(d.months or {}) do
    for _, cause in ipairs(month.deaths or {}) do
      local n = cause.men + cause.women; causes[cause.cause] = (causes[cause.cause] or 0) + n; total = total + n
    end
  end
  local names = {}; for id in pairs(causes) do names[#names + 1] = id end; table.sort(names)
  items[#items + 1] = relations.item_of(kit, 30 + #names * 11, function(result, group, y, _, hits)
    kit.heading(result, group, 0, y, width, 'deaths by cause')
    local lines, left, used = {}, 0, 0
    draw.rect(result, group, 0, y + 15, width, 4, theme.colour('track'))
    for index, id in ipairs(names) do
      used = used + causes[id]; local right = math.floor(width * used / math.max(1, total))
      local colour = theme.colour('cause_' .. ((index - 1) % 6 + 1))
      draw.rect(result, group, left, y + 15, right - left, 4, colour)
      draw.rect(result, group, 0, y + 26 + (index - 1) * 11, 6, 6, colour)
      draw.text(result, group, 9, y + 24 + (index - 1) * 11, id:gsub('_', ' '), theme.colour('term'), 'small')
      lines[#lines + 1] = id:gsub('_', ' ') .. ': ' .. causes[id]; left = right
    end
    if #lines == 0 then lines[1] = 'no deaths' end
    hits[#hits + 1] = {x = 0, y = 12, width = width, height = 12, content = lines}
  end)

  local f = pop.food_energy or {}
  local conditions, thresholds = {}, f.nutrient_thresholds_pm or {300, 400, 500, 500, 400}
  local t = f.status_thresholds_pm or {900, 600, 1100, 20, 100, 500, 850, 500, 250}
  local function condition(text, colour) conditions[#conditions + 1] = {text = text, colour = colour} end
  local nutrient_names = {'vitamin C', 'vitamin A', 'iron', 'iodine', 'vitamin D and calcium'}
  for index, value in ipairs(f.nutrients_pm or {}) do
    if value < thresholds[index] then condition(nutrient_names[index] .. ' shortage: ' .. (value // 10) .. '%', 'over_limit') end
  end
  -- Rationing is what a supper did. An estimate made before one is not evidence of it (CK-641).
  if f.meal_recorded ~= false and type(f.sustainability_pm) == 'number' and f.sustainability_pm < t[1] then condition('rationing', f.sustainability_pm < t[2] and 'over_limit' or 'lock') end
  if food_display.is_gorging(f) then condition('gorging', 'number') end
  if type(f.cold_pm) == 'number' and f.cold_pm > t[5] then condition('cold exposure', f.cold_pm > t[6] and 'over_limit' or 'lock') end
  if type(f.adult_weight_pm) == 'number' and f.adult_weight_pm < t[7] then condition('thin', 'over_limit') end
  local body = d.body or {}
  if body.obese then condition('obese', 'lock') end
  if body.gout_men then condition('gout among the men', 'over_limit') end
  if body.tall_and_strong then condition('tall and strong', 'number') end
  if body.stunted then condition('stunted', 'lock') end
  if (d.clothing_pm or 1000) < t[8] then condition('ragged clothing', 'lock') end
  local people = pop.workers + pop.dependents
  if people > 0 and math.max(0, people - (pop.basic_housing or 0)) * 1000 > people * t[9] then condition('makeshift shelter or none', 'lock') end
  for _, disease in ipairs(diseases) do if people > 0 and disease.sick * 1000 > people * t[4] then condition('epidemic: ' .. disease.id:gsub('_', ' '), 'over_limit') end end
  items[#items + 1] = relations.item_of(kit, 17 + math.max(1, #conditions) * 11, function(result, group, y)
    kit.heading(result, group, 0, y, width, 'conditions')
    if #conditions == 0 then draw.text(result, group, 0, y + 13, 'none', theme.colour('dim'), 'small') end
    for index, item in ipairs(conditions) do draw.text(result, group, 0, y + 13 + (index - 1) * 11, item.text, theme.colour(item.colour), 'small') end
  end)
  return items
end

function ui.goods(pop, width, kit)
  local d, food = pop.demography or {}, pop.food_energy or {}
  local rows = {{'fuel', d.fuel_days}, {'clothing', d.clothing_days}}
  return relations.item_of(kit, 68, function(result, group, y, _, hits)
    kit.heading(result, group, 0, y, width, 'food and stores')
    draw.text(result, group, 0, y + 12, 'food for the year', theme.colour('term'), 'small')
    local score = type(food.sustainability_pm) == 'number' and food.sustainability_pm or nil
    local prev = type(food.previous_sustainability_pm) == 'number' and food.previous_sustainability_pm or nil
    local main_text, delta_text, delta_text_colour = food_display.readout(score, prev)
    local label_end = draw.width('food for the year', 'small')
    local main_w = draw.width(main_text, 'small')
    local delta_w_text = delta_text and draw.width(delta_text, 'small') or 0
    local start = label_end + 4
    local show_delta = delta_text ~= nil and (width - start - main_w - 3 - delta_w_text - 4) >= 16
    local readout_w = show_delta and (main_w + 3 + delta_w_text) or main_w
    local bar_w = width - start - readout_w - 4
    local fill_colour = food_display.status_colour(score, food.status_thresholds_pm)
    if bar_w >= 3 then
      local base_w, delta_x, delta_w, delta_bar_colour = food_display.delta_segments(score, prev, bar_w)
      draw.rect(result, group, start, y + 16, bar_w, 3, theme.colour('track'))
      if base_w > 0 then draw.rect(result, group, start, y + 16, base_w, 3, theme.colour(fill_colour)) end
      if delta_w > 0 and delta_bar_colour ~= nil then
        draw.rect(result, group, start + delta_x, y + 16, delta_w, 3, theme.colour(delta_bar_colour))
      end
      draw.rect(result, group, start + bar_w // 2, y + 14, 1, 7, theme.colour('text'))
    end
    if show_delta then
      draw.text(result, group, width - delta_w_text - 3 - main_w, y + 12,
        {{text = main_text, colour = theme.colour('text')}}, theme.colour('text'), 'small')
      draw.text(result, group, width - delta_w_text, y + 12,
        {{text = delta_text, colour = theme.colour(delta_text_colour)}}, theme.colour(delta_text_colour), 'small')
    else
      local main_col = theme.colour(score and 'text' or 'dim')
      draw.text(result, group, width - main_w, y + 12, {{text = main_text, colour = main_col}}, main_col, 'small')
    end
    hits[#hits + 1] = {x = 0, y = 12, width = width, height = 11, content = food_display.year_tooltip(food)}
    for index, row in ipairs(rows) do
      local yy = 12 + index * 17
      draw.text(result, group, 0, y + yy, row[1], theme.colour('term'), 'small')
      if row[2] then bar(result, group, 65, y + yy + 4, width - 65, row[2], 365) end
      hits[#hits + 1] = {x = 0, y = yy, width = width, height = 11,
        content = {row[1] .. ' annual coverage: ' .. (row[2] and ((row[2] * 100 // 365) .. '%') or 'not available')}}
    end
  end)
end

return ui
