//! Demography cards, food-year bar UI, food kcal view, and past-64-bit tooltip tests.

use ck_lua::ConfigValue;

use super::food_kcal_checks::FOOD_KCAL_VIEW_CHECKS;
use super::{notes, rig};

/// A value as the Lua source that makes it.
fn lua_source(value: &ConfigValue) -> String {
    match value {
        ConfigValue::Table(fields) => {
            let fields: Vec<String> = fields
                .iter()
                .map(|(name, value)| format!("[{name:?}]={}", lua_source(value)))
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        ConfigValue::Array(values) => {
            let values: Vec<String> = values.iter().map(lua_source).collect();
            format!("{{{}}}", values.join(","))
        }
        ConfigValue::String(value) => format!("{value:?}"),
        ConfigValue::Integer(value) => value.to_string(),
        ConfigValue::Float(value) => format!("{value:e}"),
        ConfigValue::Bool(value) => value.to_string(),
    }
}

/// What the tooltip says of two places past 64 bits, from the figures the game sends it (CK-641): the amounts are in the
/// proportions of the coverage shown with them.
fn past_64_bits_checks() -> String {
    let [stores, burns] = crate::game::view::tests::places_past_64_bits()
        .map(|place| lua_source(&crate::game_api::place_table(&place)));
    format!(
        r"
local food_lib = require('lib.food')
local function said(data)
  local out = {{}}
  for _, line in ipairs(food_lib.year_tooltip(data)) do out[#out + 1] = tip_text(line) end
  return table.concat(out, '\n')
end
local stores, burns = {stores}, {burns}
for _, data in ipairs({{food_lib.place_data(stores), stores.pops[1].food_energy}}) do
  local text = said(data)
  local headline = tonumber(text:match('Estimate now: ([%d.]+) of need'))
  local held = tonumber(text:match('In stores: %S+ kcal %(([%d.]+) of need'))
  assert(headline > 1e13 and math.abs(held / headline - 1) < 1e-12, 'stores account for the headline: ' .. text)
end
local text = said(food_lib.place_data(burns))
assert(text:find('Last supper: 0.70 of need', 1, true) and text:find('(20000000000000.00M/day)', 1, true), text)
assert(text:find('In stores: 0 kcal (0.00 of need', 1, true) and text:find('In all: 0 kcal (0.00 of need)', 1, true), text)
assert(text:find('(100%)', 1, true) and not text:find('could not be counted', 1, true), text)
note('past_64_bits_ok')
"
    )
}

const DEMO_MAIN_CHECKS: &str = r"
local pop = VIEWS[1].cards.pops[1]
pop.food_energy = {sustainability_pm=500, eaten_kcal=800, burn_kcal=1000, need_kcal=365000, protein_pm=120,
  nutrients_pm={250, 1000, 1000, 1000, 1000}, cold_pm=200, adult_weight_pm=800,
  necessity_parts_pm={900, 1000, 700, 1000}, necessity_weights_pm={500, 100, 150, 250},
  nicety_parts_pm={400, 600}, year={}}
for month=1,12 do pop.food_energy.year[month] = {year=768, month=month, score_pm=month*100} end
pop.demography = {
  stages = {
    {stage='infant', men=2, women=3, men_weight=1000000, women_weight=1000000},
    {stage='child', men=5, women=6, men_weight=990000, women_weight=980000},
    {stage='adult', men=12, women=15, men_weight=960000, women_weight=950000},
    {stage='disabled', men=1, women=2, men_weight=900000, women_weight=900000},
    {stage='elder', men=3, women=4, men_weight=940000, women_weight=930000},
  }, employed_men=8, employed_women=9, free_men=3, free_women=4,
  clothing_pm=800, clothing_tenths=1000, clothing_days=15, fuel_days=30,
  diseases={{id='measles', sick=2, immune=8, introduction_ppm=500000, work_penalty_pm=600}},
  current={birth_men=1, birth_women=2, still_men=0, still_women=1, mothers_lost=0,
    deaths={{cause='measles', men=1, women=0}}},
  months={{label='0768-09', birth_men=2, birth_women=1, still_men=0, still_women=1, mothers_lost=1,
    deaths={{cause='measles', men=1, women=1}}}},
}
time(1, 1); select_place('cards', 'Cards'); tabs_by_title.Cards:select('pops', true)
local card = card_object.items[1]
local age, part = card.tooltip(10, 27)
note('demo_card ' .. card.height .. ' ' .. part .. ' ' .. table.concat(age, ';'))
local status, status_part = card.tooltip(21 + font.layout(pop.kind).width, 5)
note('demo_status ' .. status_part .. ' ' .. status[1])
local function tip_text(line)
  if type(line) == 'string' then return line end
  local out = {}
  for _, sp in ipairs(line) do out[#out + 1] = type(sp) == 'string' and sp or sp.text end
  return table.concat(out)
end
local needs, needs_part = card.tooltip(40, 36)
note('demo_needs ' .. needs_part .. ' ' .. tip_text(needs[1]))
panel_detail = require('lib.location_detail').new{view={width=1800,height=900}, top=function() return 0 end,
  open_character=function() end, on_go=function() end}
panel_detail:open('pop', 'cards', 'Cards', 1, 1, 1, 0)
note('demo_first ' .. panel_detail.tabs.selected .. ' ' .. #panel_detail.stack.items)
panel_detail.tabs:select('people', true)
local item = panel_detail.stack.items[1]
local width = panel_detail.window.content_width // require('lib.ui').P - require('lib.scrollbar').RESERVE // require('lib.ui').P
local middle = width // 2
local tip = item.tooltip(middle - 23, 41)
note('demo_people ' .. panel_detail.tabs.selected .. ' ' .. table.concat(tip or {}, '|'))
local chart = panel_detail.stack.items[2]
local month = chart.tooltip(math.floor(11 * width / 12), 20)
note('demo_month ' .. table.concat(month or {}, '|'))
pop.demography.clothing_pm = 331
panel_detail.tabs:select('health', true)
pop.demography.clothing_pm = 800
local eating = panel_detail.stack.items[1].tooltip(5, 14)
note('demo_eating ' .. tip_text(eating[1]))
local disease = panel_detail.stack.items[2].tooltip(5, 14)
note('demo_health ' .. panel_detail.tabs.selected .. ' ' .. table.concat(disease or {}, '|'))
local clothing = panel_detail.stack.items[1].tooltip(5, 48)
assert(table.concat(clothing, '|'):find('annual coverage') and not table.concat(clothing, '|'):find('days'))
assert(clothing[3] == 'cold exposure factor 2.34', clothing[3])
panel_detail.tabs:select('goods', true)
local goods = panel_detail.stack.items[1]
for _, y in ipairs({30, 47}) do
  local tip = table.concat(goods.tooltip(5, y), '|')
  assert(tip:find('annual coverage') and not tip:find('days'), tip)
end
note('demo_goods ' .. panel_detail.tabs.selected)
";

const FOOD_YEAR_BAR_UI_CHECKS: &str = r"
local food_lib = require('lib.food')
local theme = require('lib.theme')
local ui = require('lib.ui')
local function tip_text(line)
  if type(line) == 'string' then return line end
  local out = {}
  for _, span in ipairs(line) do out[#out + 1] = type(span) == 'string' and span or span.text end
  return table.concat(out)
end
local pop = VIEWS[1].cards.pops[1]
local forecast = food_lib.year_tooltip(pop.food_energy)
assert(forecast.title == 'food for the year', 'food tooltip title')
assert(tip_text(forecast[1]) == 'Last supper: 0.50 of need · shortage', 'headline status')
assert(tip_text(forecast[2]):find('no prior month yet', 1, true), 'no prior month line')
assert(tip_text(forecast[3]):find('Need to the leanest day:', 1, true), 'need line')
assert(tip_text(forecast[4]):find('Last meal: 800 / 1.0k kcal (80%)', 1, true), 'last meal pct')
-- 12 measured columns on full, partial (4-month), and empty projections with identical column widths.
local axis_w, col_w = food_lib.chart_metrics()
assert(#forecast == 10 and #forecast[5] == 13 and forecast[5][1].width == axis_w and forecast[5][2].width == col_w,
  'full chart has measured axis plus 12 equal-width columns')
local partial_tip = food_lib.year_tooltip({
  sustainability_pm = 800,
  year = {{year = 768, month = 11, score_pm = 900}, {year = 768, month = 12, score_pm = 700}},
})
assert(#partial_tip == 8 and #partial_tip[3] == 13 and partial_tip[7][4].text == '--' and partial_tip[7][13].width == col_w,
  'partial projection still pads to 12 aligned columns')
-- Option A segments: cyan gain, rust loss, rounded-hundredth consistency (996 vs 994 -> +0.01), center-tick visibility (1020 vs 1000).
local bw, dx, dw, dc = food_lib.delta_segments(1140, 1020, 100)
assert(bw == 51 and dx == 51 and dw == 6 and dc == 'term', 'gain cap uses cyan term')
local bw2, dx2, dw2, dc2 = food_lib.delta_segments(780, 920, 100)
assert(bw2 == 39 and dx2 == 39 and dw2 == 7 and dc2 == 'ink_red', 'loss tail uses rust ink_red')
local bw3, dx3, dw3, dc3 = food_lib.delta_segments(1000, nil, 100)
assert(bw3 == 50 and dx3 == 0 and dw3 == 0 and dc3 == nil, 'no prior month draws only base')
local bwt, dxt, dwt, dct = food_lib.delta_segments(1020, 1000, 100)
assert(dwt == 2 and dxt == 49 and bwt == 49 and dct == 'term', '1-px gain at center tick expands so a cyan pixel stays visible')
local bwlt, dxlt, dwlt, dclt = food_lib.delta_segments(1000, 1020, 100)
assert(dwlt == 2 and dxlt == 50 and bwlt == 50 and dclt == 'ink_red', '1-px loss at center tick expands so a rust pixel stays visible')
-- Single rounding convention across main readout, previous value, tooltip, delta, and bar (including 1125/1124 and 1126/1125).
local m1, d1, c1 = food_lib.readout(1140, 1020)
assert(m1 == '1.14' and d1 == '+0.12' and c1 == 'term', 'gain readout')
local m2, d2, c2 = food_lib.readout(780, 920)
assert(m2 == '0.78' and d2 == '-0.14' and c2 == 'over_limit', 'loss readout')
local m3, d3, c3 = food_lib.readout(996, 994)
assert(m3 == '1.00' and d3 == '+0.01' and c3 == 'term', 'rounded hundredths agree with delta')
local m4, d4, c4 = food_lib.readout(1000, 998)
assert(m4 == '1.00' and d4 == '0.00' and c4 == 'dim', 'equal rounded hundredths format as neutral 0.00')
local m5, d5, c5 = food_lib.readout(1125, 1124)
assert(m5 == '1.13' and food_lib.label(1124) == '1.12' and d5 == '+0.01' and c5 == 'term', '1125 vs 1124 agrees across endpoints and delta')
local m6, d6, c6 = food_lib.readout(1126, 1125)
assert(m6 == '1.13' and food_lib.label(1125) == '1.13' and d6 == '0.00' and c6 == 'dim', '1126 vs 1125 agrees across endpoints and delta')
-- Right-edge loss visibility (1994 vs 2000 reserves final pixel) and off-scale both>=2000 behavior.
local bwr, dxr, dwr, dcr = food_lib.delta_segments(1994, 2000, 100)
assert(bwr == 99 and dxr == 99 and dwr == 1 and dcr == 'ink_red', 'right-edge loss reserves final pixel')
local bwo, dxo, dwo, dco = food_lib.delta_segments(2100, 2250, 100)
assert(bwo == 100 and dxo == 0 and dwo == 0 and dco == nil, 'off-scale both>=2000 keeps bar full without delta segment')
-- Overflow-safe Lua 5.4 display arithmetic (including math.maxinteger / 1) & opening/first-closed seeded pop labels.
local huge_tip = food_lib.year_tooltip({
  sustainability_pm = 1000, burn_kcal = 30000000000000000, eaten_kcal = 30000000000000000,
  need_kcal = math.maxinteger, held_kcal = 30000000000000000, expected_in_kcal = 100, expected_out_kcal = 50,
  last_month_in_kcal = 5000, last_month_out_kcal = 1000, month_closed = false, month_includes_seed = true,
  month_date = {year = 768, month = 10},
})
assert(not tip_text(huge_tip[3]):find('-', 1, true), 'a large need does not wrap negative')
local huge_blob = {}
for _, ln in ipairs(huge_tip) do huge_blob[#huge_blob + 1] = tip_text(ln) end
assert(table.concat(huge_blob, '\n'):find('Month in progress (Oct 768, includes opening seed)', 1, true), 'unclosed pop month warns opening seed')
local maxint_tip = food_lib.year_tooltip({
  sustainability_pm = 1000, burn_kcal = 1, eaten_kcal = 1, need_kcal = 365, held_kcal = math.maxinteger,
  last_month_in_kcal = 100, last_month_out_kcal = 0, month_closed = true, month_includes_seed = true,
  month_date = {year = 768, month = 10},
})
local maxint_blob = {}
for _, ln in ipairs(maxint_tip) do maxint_blob[#maxint_blob + 1] = tip_text(ln) end
local maxint_str = table.concat(maxint_blob, '\n')
assert(maxint_str:find('In stores:', 1, true) and maxint_str:find('days)', 1, true), 'math.maxinteger held_kcal formats without %d error')
assert(maxint_str:find('Last closed month (Oct 768, includes opening seed)', 1, true), 'first completed pop month preserves opening seed warning')
local second_closed_tip = food_lib.year_tooltip({
  sustainability_pm = 1000, burn_kcal = 500, eaten_kcal = 500,
  last_month_in_kcal = 15000, last_month_out_kcal = 1000, month_closed = true, month_includes_seed = false,
  month_date = {year = 768, month = 11},
})
local second_blob = {}
for _, ln in ipairs(second_closed_tip) do second_blob[#second_blob + 1] = tip_text(ln) end
local second_str = table.concat(second_blob, '\n')
assert(second_str:find('Last closed month (Nov 768): Receipts +15.0k · Payouts -1.0k (net +14.0k)', 1, true) and not second_str:find('includes opening seed', 1, true),
  'second completed pop month drops opening seed warning')
-- Location tab: standard width signed delta with plain=true, plus narrow-width non-overlap for graphs=false, graphs=true, and 10.00.
local loc_lib = require('lib.location')
local place_card = VIEWS[1].cards
place_card.sustainability_pm = 1140
place_card.food_summary = {
  meal_recorded = true, burn_kcal = 1100, eaten_kcal = 1100, held_kcal = 280400,
  inbound_kcal = 15200, expected_in_kcal = 198000, expected_out_kcal = 36000,
  need_kcal = 401500, produced_kcal = 61400, used_kcal = 11200, lost_kcal = 2000,
  month_closed = true, month_date = {year = 768, month = 10},
  previous_sustainability_pm = 1020, previous_month = {year = 768, month = 10},
}
local function find_food_rows(rows)
  local found = {}
  for idx, r in ipairs(rows) do
    if type(r) == 'table' and r.cells[1] and r.cells[1].text == 'food for the year' then
      found[#found + 1] = r
      if r.bar == nil and type(rows[idx + 1]) == 'table' then found[#found + 1] = rows[idx + 1] end
      break
    end
  end
  return found
end
local function assert_no_row_overlap(row, width_px)
  local spans = {}
  for _, cell in ipairs(row.cells) do
    local w = font.layout(cell.text, cell.font or 'standard').width
    local l = cell.align == 'right' and cell.x - w or cell.x
    assert(l >= 0 and l + w <= width_px, 'cell out of bounds: ' .. cell.text)
    spans[#spans + 1] = {l, l + w}
  end
  for _, h in ipairs(row.hotspots or {}) do spans[#spans + 1] = {h.x - 1, h.x + 12} end
  if row.bar then spans[#spans + 1] = {row.bar.x, row.bar.x + row.bar.width} end
  table.sort(spans, function(a, b) return a[1] < b[1] end)
  for i = 2, #spans do
    assert(spans[i - 1][2] <= spans[i][1], 'row overlap: ' .. spans[i - 1][2] .. ' > ' .. spans[i][1])
  end
end
local place_rows = loc_lib.rows(loc_lib.lines('location', place_card, 294 * ui.P), 294 * ui.P)
local std = find_food_rows(place_rows)
assert(#std == 1 and #std[1].cells == 3 and std[1].cells[3].text == '+0.12' and std[1].cells[3].plain == true, 'standard width shows plain-tinted signed delta')
assert(std[1].bar.delta_width > 0 and std[1].bar.delta_colour == theme.colour('term'), 'location bar carries cyan gain quad')
assert_no_row_overlap(std[1], 294)
-- Narrow 133px without graphs (single row, zero overlap), with graphs (2 rows, zero overlap), and with 10.00 (2 rows, zero overlap).
loc_lib.set_graph_handler(nil)
local n1 = find_food_rows(loc_lib.rows(loc_lib.lines('location', place_card, 133 * ui.P), 133 * ui.P))
assert(#n1 == 1 and #n1[1].cells == 2 and n1[1].cells[2].text == '1.14', 'narrow without graphs stays 1 row')
assert_no_row_overlap(n1[1], 133)
loc_lib.set_graph_handler(function() end)
local n2 = find_food_rows(loc_lib.rows(loc_lib.lines('location', place_card, 133 * ui.P), 133 * ui.P))
assert(#n2 == 2 and n2[1].bar == nil and n2[2].bar.mode == 'year', 'narrow with graph hotspot splits cleanly to 2 rows')
assert_no_row_overlap(n2[1], 133); assert_no_row_overlap(n2[2], 133)
place_card.sustainability_pm = 10000
local n3 = find_food_rows(loc_lib.rows(loc_lib.lines('location', place_card, 133 * ui.P), 133 * ui.P))
assert(#n3 == 2 and n3[2].bar.mode == 'year', 'narrow 10.00 splits cleanly to 2 rows')
assert_no_row_overlap(n3[1], 133); assert_no_row_overlap(n3[2], 133)
loc_lib.set_graph_handler(nil)
place_card.sustainability_pm = 1140
local place_tip = food_lib.year_tooltip(food_lib.place_data(place_card))
local place_joined = {}
for _, ln in ipairs(place_tip) do place_joined[#place_joined + 1] = tip_text(ln) end
local place_blob = table.concat(place_joined, '\n')
assert(place_blob:find('vs. Oct 768: +0.12 (from 1.02)', 1, true), 'place tooltip MoM')
assert(place_blob:find('In stores: 280.4k kcal', 1, true), 'place tooltip held stores')
assert(place_blob:find('Expected by then: +162.0k kcal', 1, true), 'place tooltip expected flow')
assert(place_blob:find('Cargo home by then: 15.2k kcal', 1, true), 'place tooltip inbound')
assert(place_blob:find('Last meal: 1.1k / 1.1k kcal (100%)', 1, true), 'place tooltip last meal')
assert(place_blob:find('Last closed month (Oct 768): +61.4k prod · -11.2k used · -2.0k lost', 1, true), 'place tooltip monthly balance labels used not eaten')
-- Each state the last supper and the count can be in (CK-641): what is said, line by line, above the month balance.
do
  local function said(changes)
    local data = {
      sustainability_pm = 1140, meal_recorded = true, no_meal_reason = false, burn_kcal = 1000, meal_burn_kcal = 1100,
      eaten_kcal = 1100, supper_at = {year = 768, month = 10, day = 31, hour = 18}, need_kcal = 365000,
      counted_at = {year = 768, month = 11, day = 1, hour = 13}, live_failed = false, coverage_now_pm = 821,
      held_kcal = 100000, inbound_kcal = 0, expected_in_kcal = 236000, expected_out_kcal = 36000,
      net_expected_kcal = 200000, shortfall_kcal = 0,
    }
    for key, value in pairs(changes) do data[key] = value end
    local out = {}
    for _, line in ipairs(food_lib.year_tooltip(data)) do
      local text = tip_text(line)
      if text:find('2.0 |', 1, true) then break end
      out[#out + 1] = text
    end
    return table.concat(out, '\n')
  end
  local function check(name, changes, lines)
    local got, wanted = said(changes), table.concat(lines, '\n')
    assert(got == wanted, name .. ': ' .. got)
  end
  local no_month = 'Month-over-month: — (no prior month yet)'
  local need, counted = 'Need to the leanest day: 365.0k kcal (1.0k/day, 365 days)', 'Counted 1 Nov 768 · 13:00'
  local stores = 'In stores: 100.0k kcal (0.27 of need · 100 days)'
  local net, transit = 'Expected by then: +200.0k kcal (+236.0k in / -36.0k out)', 'Cargo home by then: 0 kcal (0.00 of need)'
  local in_all = 'In all: 300.0k kcal (0.82 of need)'
  local uncounted = 'Current stores could not be counted.'
  check('recorded', {}, {'Last supper, 31 Oct: 1.14 of need · sufficient', no_month, need, counted, stores, net, transit,
    in_all, 'Last meal: 1.1k / 1.1k kcal (100%)'})
  for reason, meal in pairs({opening = 'no meal yet', not_recorded = 'none recorded at the last supper'}) do
    check(reason, {sustainability_pm = 821, meal_recorded = false, no_meal_reason = reason, supper_at = false, eaten_kcal = 0,
      meal_burn_kcal = 0}, {'Estimate now: 0.82 of need · caution', no_month, need, counted, stores, net, transit, in_all,
      'Last meal: ' .. meal})
  end
  check('nobody home', {sustainability_pm = false, meal_recorded = false, no_meal_reason = 'nobody_home'}, {'Nobody is at home to feed.'})
  local failed = {live_failed = true, coverage_now_pm = false, need_kcal = false, held_kcal = false, inbound_kcal = false,
    expected_in_kcal = false, expected_out_kcal = false, net_expected_kcal = false, shortfall_kcal = false}
  check('failed count', failed, {'Last supper, 31 Oct: 1.14 of need · sufficient', no_month, uncounted,
    'Last meal: 1.1k / 1.1k kcal (100%)'})
  failed.sustainability_pm, failed.meal_recorded, failed.no_meal_reason = false, false, 'not_recorded'
  check('failed count, no supper', failed, {uncounted})
  -- Two households, one owing a year's food and one holding it: the shortfall line makes the amounts add up to the half year.
  local two = {kind = 'place', burn_kcal = 2000, need_kcal = 730000, held_kcal = 365000, expected_in_kcal = 0, expected_out_kcal = 365000, net_expected_kcal = -365000,
    shortfall_kcal = 365000, coverage_now_pm = 500}
  assert(said(two):find('In stores: 365.0k kcal (0.50 of need · 183 days)\nExpected by then: -365.0k kcal (+0 in / -365.0k out)\n'
    .. 'Cargo home by then: 0 kcal (0.00 of need)\nShortfall counted as zero: +365.0k kcal (0.50 of need)\nIn all: 365.0k kcal (0.50 of need)\n', 1, true), said(two))
end
local pending = food_lib.year_tooltip({})
assert(pending[1] == 'No food coverage recorded yet.' and #pending == 7 and pending[4][1].text == '1.0 |' and #pending[4] == 13, 'empty food tooltip shows framed 12-column grid')
-- Pop Goods tab: inspect actual drawn quads and glyph tints for loss (-0.14 in over_limit, not green digits!) and Day-1 nil (track + tick + em-dash).
local orig_create_quad = render.create_quad
local orig_set_tint = render.set_tint
local orig_set_position = render.set_position
local captured_quads = {}
local quad_by_id = {}
render.create_quad = function(args)
  local id = orig_create_quad(args)
  local entry = {texture = args.texture, x = args.x, y = args.y, width = args.width, height = args.height, tint = args.tint}
  captured_quads[#captured_quads + 1] = entry
  quad_by_id[id] = entry
  return id
end
render.set_tint = function(id, tint)
  if quad_by_id[id] then quad_by_id[id].tint = tint end
  return orig_set_tint(id, tint)
end
render.set_position = function(id, x, y)
  if quad_by_id[id] then quad_by_id[id].x = x; quad_by_id[id].y = y end
  return orig_set_position(id, x, y)
end
local saved_food = pop.food_energy
pop.food_energy = {sustainability_pm = 780, previous_sustainability_pm = 920, previous_month = {year = 768, month = 10}, burn_kcal = 520, eaten_kcal = 420, meal_recorded = true}
panel_detail.tabs:select('item', true)
captured_quads = {}; quad_by_id = {}
panel_detail.tabs:select('goods', true)
local saw_track, saw_amber, saw_rust, saw_tick, saw_red_digit = false, false, false, false, false
local saw_green_delta_digit = false
local track_r, base_r, delta_r, tick_r
local small_four = ui.texture('ui/font/small/U+0034.png')
local small_emdash = ui.texture('ui/font/small/U+2014.png')
local std_two = ui.texture('ui/font/glyphs/U+0032.png')
local std_plus = ui.texture('ui/font/glyphs/U+002B.png')
for _, q in ipairs(captured_quads) do
  if q.y < 24 * ui.P then
    if q.texture == ui.texture('ui/theme/white.png') and q.height == 3 * ui.P then
      if q.tint == theme.colour('track') then saw_track = true; track_r = q end
      if q.tint == theme.colour('lock') then saw_amber = true; base_r = q end
      if q.tint == theme.colour('ink_red') then saw_rust = true; delta_r = q end
    elseif q.texture == ui.texture('ui/theme/white.png') and q.height == 7 * ui.P and q.tint == theme.colour('text') then
      saw_tick = true; tick_r = q
    elseif q.texture == small_four then
      if q.tint == theme.colour('over_limit') then saw_red_digit = true end
      if q.tint == theme.colour('number') then saw_green_delta_digit = true end
    end
  end
end
assert(saw_track and saw_amber and saw_rust and saw_tick, 'pop goods draws track, amber base, rust loss tail, and center tick')
assert(base_r.x == track_r.x and delta_r.x == base_r.x + base_r.width and delta_r.x + delta_r.width <= track_r.x + track_r.width,
  'pop goods base and rust loss tail sit contiguously inside track')
assert(tick_r.x >= track_r.x and tick_r.x < track_r.x + track_r.width, 'pop goods tick sits on track')
assert(saw_red_digit and not saw_green_delta_digit,
  'pop goods negative delta digits keep red over_limit tint instead of green: red=' .. tostring(saw_red_digit) .. ' green=' .. tostring(saw_green_delta_digit))
local goods_tip = panel_detail.stack.items[1].tooltip(5, 14)
assert(goods_tip and goods_tip.title == 'food for the year' and tip_text(goods_tip[2]):find('-0.14', 1, true), 'pop goods hover shows loss tooltip')
pop.food_energy = {sustainability_pm = 900, meal_recorded = false, burn_kcal = 2200, eaten_kcal = 0}
panel_detail.tabs:select('health', true)
local health_pre_tip = panel_detail.stack.items[1].tooltip(5, 16)
assert(health_pre_tip and tip_text(health_pre_tip[1]) == 'Last meal: no meal yet; daily need 2200 kcal',
  'health eating tooltip distinguishes unrecorded opening meal from realized burn')
-- The other two states without a recorded supper, and no rationing sign from an estimate however low it is.
do
  local draw, drawn = require('lib.draw'), {}
  local orig_text = draw.text
  draw.text = function(result, group, x, y, text, ...)
    if type(text) == 'string' then drawn[text] = true end
    return orig_text(result, group, x, y, text, ...)
  end
  local function health(food)
    pop.food_energy, drawn = food, {}
    panel_detail.tabs:select('item', true)
    panel_detail.tabs:select('health', true)
    tabs_by_title.Cards:select('location', true)
    tabs_by_title.Cards:select('pops', true)
    local status, part = card_object.items[1].tooltip(21 + font.layout(pop.kind).width, 5)
    return tip_text(panel_detail.stack.items[1].tooltip(5, 16)[1]), drawn.rationing == true, part == 'status_bowl_empty' and status[1]
  end
  for _, case in ipairs({
    {'not_recorded', 'Last meal: none recorded at the last supper; daily need 2200 kcal', false},
    {'nobody_home', 'Last meal: nobody at home to feed', false},
    {'opening', 'Last meal: no meal yet; daily need 2200 kcal', false},
    {false, 'Last meal: 0 / 2200 kcal (0%)', 'Rationing: food for the year 0.33'},
  }) do
    local line, rationing, bowl = health({sustainability_pm = 333, meal_recorded = case[1] == false, no_meal_reason = case[1],
      burn_kcal = 2200, eaten_kcal = 0})
    assert(line == case[2], 'health eating line: ' .. line)
    assert(rationing == (case[3] ~= false) and bowl == case[3], tostring(case[1]) .. ' rationing signs: ' .. tostring(bowl))
  end
  draw.text = orig_text
end
pop.food_energy = {sustainability_pm = false, meal_recorded = false, burn_kcal = 0}
panel_detail.tabs:select('item', true)
captured_quads = {}; quad_by_id = {}
panel_detail.tabs:select('goods', true)
local nil_track, nil_tick, nil_emdash = false, false, false
for _, q in ipairs(captured_quads) do
  if q.y < 24 * ui.P then
    if q.texture == ui.texture('ui/theme/white.png') and q.height == 3 * ui.P and q.tint == theme.colour('track') then nil_track = true end
    if q.texture == ui.texture('ui/theme/white.png') and q.height == 7 * ui.P and q.tint == theme.colour('text') then nil_tick = true end
    if q.texture == small_emdash then nil_emdash = true end
  end
end
assert(nil_track and nil_tick and nil_emdash, 'pop goods draws track, tick, and real U+2014 em-dash when nil')
-- Location panel rendered glyphs: plain=true delta (+0.12) draws sign and digits in cyan term, not green number.
captured_quads = {}; quad_by_id = {}
tabs_by_title.Cards:select('location', true)
local loc_cyan_two, loc_cyan_plus, loc_green_plus = false, false, false
for _, q in ipairs(captured_quads) do
  if q.texture == std_two and q.tint == theme.colour('term') then loc_cyan_two = true end
  if q.texture == std_plus and q.tint == theme.colour('term') then loc_cyan_plus = true end
  if q.texture == std_plus and q.tint == theme.colour('number') then loc_green_plus = true end
end
assert(loc_cyan_two and loc_cyan_plus and not loc_green_plus, 'location panel delta keeps cyan tint across sign and digits')
render.create_quad = orig_create_quad
render.set_tint = orig_set_tint
render.set_position = orig_set_position
pop.food_energy = saved_food
note('food_year_bar_checks_ok')
";

#[test]
fn demographic_card_and_tabs_show_cells_health_and_monthly_history() {
    let combined = format!(
        "{DEMO_MAIN_CHECKS}\ndo\n{FOOD_KCAL_VIEW_CHECKS}end\ndo\n{FOOD_YEAR_BAR_UI_CHECKS}end\ndo\n{}end\n",
        past_64_bits_checks()
    );
    let mut rig = rig(&[&combined]);
    rig.opened();
    let captured = notes(&rig);
    for expected in [
        "demo_card 61 ages men  |  age  |  women;| 2 infant 3 |;|| 5 child 6 |||;|||||| 12 adult 15 ||||||||; 1 disabled 2 |;| 3 elder 4 ||",
        "demo_status status_bowl_empty Rationing: food for the year 0.50",
        "demo_needs necessities Overall: 100% (last noon at home 90%)",
        "demo_eating Last meal: 800 / 1000 kcal (80%)",
        "food_kcal_view_checks_ok",
        "demo_first item 4",
        "demo_people people adult men 12",
        "demo_month 0768-09|births: 2 men, 1 women|stillbirths: 0 men, 1 women|mothers lost: 1|measles: 2",
        "demo_health health cases 2|deaths this month 1|immune 8|work penalty 60%|introduction 50%",
        "demo_goods goods",
        "food_year_bar_checks_ok",
        "past_64_bits_ok",
    ] {
        assert!(
            captured.iter().any(|line| line == expected),
            "{expected}: {captured:?}"
        );
    }
}
