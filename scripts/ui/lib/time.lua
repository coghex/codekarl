-- The time bar's date text. Transport state is shown by its pause/play icon and speed boxes.
local MONTHS = {"Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"}

local time = {}

function time.date(value)
  return string.format("%d %s %d · %02d:00", value.day, MONTHS[value.month], value.year, value.hour)
end

-- The width, in UI pixels, of the widest date of any year with as many digits as `year`: a two-digit day in the widest month.
-- The font's digits all have one width, so any two-digit day, any hour and any such year will do.
function time.widest(year)
  local width = 0
  for month = 1, #MONTHS do
    width = math.max(width, font.layout(time.date({day = 28, month = month, year = year, hour = 0})).width)
  end
  return width
end

return time
