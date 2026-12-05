-- Shared food-for-the-year tooltip, with twelve monthly columns.
local theme = require("lib.theme")
local food = {}

function food.label(value)
  return type(value) == 'number' and string.format('%.2f', value / 1000) or '—'
end

function food.year_tooltip(data)
  local score = data.sustainability_pm
  if type(score) ~= 'number' then return {title = 'food for the year', 'Food balance is not available yet.'} end
  local lines = {title = 'food for the year', 'Current: ' .. (score / 1000)}
  local months = data.year or {}
  local thresholds = data.status_thresholds_pm or {900, 600}
  if #months == 0 then return lines end
  for level = 4, 1, -1 do
    local row = {}
    for _, month in ipairs(months) do
      local colour = month.score_pm < thresholds[2] and 'over_limit' or (month.score_pm < thresholds[1] and 'lock' or 'number')
      local filled = month.score_pm >= level * 500
      local mark = level == 2 and '-' or ' '
      row[#row + 1] = {text = filled and (level == 2 and '-| ' or '|| ') or (mark .. mark .. ' '), colour = theme.colour(filled and colour or 'dim')}
    end
    lines[#lines + 1] = row
  end
  local labels = {}
  for _, month in ipairs(months) do labels[#labels + 1] = string.format('%02d ', month.month) end
  lines[#lines + 1] = table.concat(labels)
  lines[#lines + 1] = 'Each column is the start of the coming month; - marks one year.'
  return lines
end


return food
