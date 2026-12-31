//! Lua fixture checks for food kcal readouts, aligned needs tables, and narrow card layouts.

pub(super) const FOOD_KCAL_VIEW_CHECKS: &str = r"
-- C4 + T2 + H2 comprehensive checks:
local theme = require('lib.theme')
local ui = require('lib.ui')
local food_lib = require('lib.food')
-- Shared half-up rounding consistency (1125/1124 and 1126/1125).
local m5, d5, c5 = food_lib.readout(1125, 1124)
assert(m5 == '1.13' and food_lib.label(1124) == '1.12' and d5 == '+0.01' and c5 == 'term', '1125 vs 1124 readout')
local m6, d6, c6 = food_lib.readout(1126, 1125)
assert(m6 == '1.13' and food_lib.label(1125) == '1.13' and d6 == '0.00' and c6 == 'dim', '1126 vs 1125 readout')
-- T2 post-noon aligned table (necessities & niceties): Overall + last noon + measured rows.
assert(needs.title == 'necessities' and tip_text(needs[1]):find('Overall: 100%', 1, true) and tip_text(needs[1]):find('(last noon at home 90%)', 1, true), 'T2 post-noon summary: ' .. tip_text(needs[1]))
assert(#needs == 6 and needs[2][1].text == 'part' and needs[2][2].align == 'right' and needs[2][3].align == 'right', 'T2 header columns')
assert(needs[3][1].width == needs[2][1].width and needs[3][2].width == needs[2][2].width and needs[3][3].width == needs[2][3].width, 'T2 equal column widths')
assert(needs[3][1].text == 'food' and needs[3][2].text == '90%' and needs[3][2].colour == theme.colour('number') and needs[3][3].text == '50%', 'T2 food row')
local cw_card = card_object.width // ui.P
local third_w = math.max(3, (cw_card - 45) // 3)
local post_nic, post_npart = card.tooltip(36 + third_w, 38)
assert(post_npart == 'niceties' and tip_text(post_nic[1]) == 'Overall: 62% (last noon at home 50%)', 'T2 post-noon niceties: ' .. tip_text(post_nic[1]))
assert(post_nic[3][2].text == '40%' and post_nic[3][2].colour == theme.colour('over_limit'), 'T2 post-noon niceties food red')
assert(post_nic[4][2].text == '60%' and post_nic[4][2].colour == theme.colour('lock'), 'T2 post-noon niceties other goods amber')
-- T2 Day 1 opening (needs_recorded = false, meal_recorded = false): shows starting level, em-dash, and Updates after first noon.
local saved_fe = pop.food_energy
pop.food_energy = {
  sustainability_pm = 780, previous_sustainability_pm = 920,
  needs_recorded = false, no_needs_reason = 'opening', meal_recorded = false, no_meal_reason = 'opening',
  burn_kcal = 2200, eaten_kcal = 0, protein_pm = 0,
  nutrients_pm = {220, 350, 410, 450, 320},
  nutrient_thresholds_pm = {300, 400, 500, 500, 400},
  necessity_parts_pm = {0, 0, 0, 0}, necessity_weights_pm = {500, 100, 150, 250},
  nicety_parts_pm = {0, 0},
}
local d1_nec, d1_part = card.tooltip(40, 36)
assert(d1_part == 'necessities' and tip_text(d1_nec[1]):find('(starting level)', 1, true), 'T2 Day-1 necessities starting level')
assert(d1_nec[3][2].text == '—' and d1_nec[3][2].colour == theme.colour('dim') and d1_nec[3][3].text == '50%', 'T2 Day-1 em-dash')
assert(tip_text(d1_nec[7]) == 'Updates after first noon.', 'T2 Day-1 footer')
local d1_nic, d1_npart = card.tooltip(36 + third_w, 38)
assert(d1_npart == 'niceties' and tip_text(d1_nic[1]):find('(starting level)', 1, true) and d1_nic[3][2].text == '—' and tip_text(d1_nic[5]) == 'Updates after first noon.', 'T2 Day-1 niceties')
local lux_tip, lux_part = card.tooltip(36 + 2 * third_w, 38)
assert(lux_part == 'luxuries' and lux_tip.title == 'luxuries' and tip_text(lux_tip[1]):find('Overall: 8%', 1, true), 'T2 luxuries tooltip')
-- Between first noon and first supper (needs_recorded = true, meal_recorded = false):
-- T2 shows realized noon breakdown while H2 still reports no meal yet.
pop.food_energy.needs_recorded = true
pop.food_energy.necessity_parts_pm = {1000, 1000, 700, 800}
local noon_nec = card.tooltip(40, 36)
assert(tip_text(noon_nec[1]):find('(last noon at home 90%)', 1, true) and noon_nec[3][2].text == '100%' and #noon_nec == 6,
  'T2 shows realized breakdown right after first noon before supper')
-- H2 Day 1 / pre-supper (meal_recorded = false) with all 5 nutrient shortage mortality/effect labels.
panel_detail.tabs:select('health', true)
local h_d1 = panel_detail.stack.items[1].tooltip(5, 14)
assert(tip_text(h_d1[1]) == 'Last meal: no meal yet; daily need 2200 kcal', 'H2 Day-1 last meal: ' .. tip_text(h_d1[1]))
assert(tip_text(h_d1[2]) == 'protein: — (no meal yet)', 'H2 Day-1 protein: ' .. tip_text(h_d1[2]))
assert(tip_text(h_d1[3]) == 'vitamin C: 22% — scurvy & infection deaths' and h_d1[3][2].colour == theme.colour('over_limit'), 'H2 scurvy effect')
assert(tip_text(h_d1[4]) == 'vitamin A: 35% — death from infection' and h_d1[4][2].colour == theme.colour('over_limit'), 'H2 vit A mortality effect')
assert(tip_text(h_d1[5]) == 'iron: 41% — anaemia (work & birth)' and h_d1[5][2].colour == theme.colour('over_limit'), 'H2 anaemia effect')
assert(tip_text(h_d1[6]) == 'iodine: 45% — stillbirth & disability' and h_d1[6][2].colour == theme.colour('over_limit'), 'H2 iodine effect')
assert(tip_text(h_d1[7]) == 'vitamin D & calcium: 32% — rickets & infection deaths' and h_d1[7][2].colour == theme.colour('over_limit'), 'H2 rickets effect')
-- Later in a campaign the reasons differ, and nothing may speak of an opening (CK-642 §2.1).
pop.food_energy.needs_recorded, pop.food_energy.no_needs_reason = false, 'not_recorded'
for _, at in ipairs({{40, 36, 'necessities', 7}, {36 + third_w, 38, 'niceties', 5}}) do
  local tip, part = card.tooltip(at[1], at[2])
  assert(part == at[3] and tip_text(tip[1]):match('^Overall: %d+%%$') and tip[3][2].text == '—', at[3] .. ' not recorded')
  assert(tip_text(tip[at[4]]) == 'Nothing above zero recorded at noon yet.', at[3] .. ' not-recorded footer')
end
for reason, line in pairs({not_recorded = 'none recorded at the last supper; daily need 2200 kcal', nobody_home = 'nobody at home to feed'}) do
  pop.food_energy.no_meal_reason = reason
  panel_detail.tabs:select('goods', true)
  panel_detail.tabs:select('health', true)
  local tip = panel_detail.stack.items[1].tooltip(5, 14)
  assert(tip_text(tip[1]) == 'Last meal: ' .. line and tip_text(tip[2]) == 'protein: —', 'H2 ' .. reason .. ': ' .. tip_text(tip[1]))
end
pop.food_energy.no_meal_reason = nil
pop.food_energy.meal_recorded = true
pop.food_energy.eaten_kcal = 1820
pop.food_energy.protein_pm = 110
pop.food_energy.nutrients_pm = {220, 780, 410, 880, 640}
panel_detail.tabs:select('goods', true)
panel_detail.tabs:select('health', true)
local h_post = panel_detail.stack.items[1].tooltip(5, 14)
assert(tip_text(h_post[1]) == 'Last meal: 1820 / 2200 kcal (83%)' and h_post[1][2].colour == theme.colour('lock'), 'H2 post-noon amber meal')
assert(tip_text(h_post[2]) == 'protein: 11% of energy', 'H2 post-noon protein')
assert(tip_text(h_post[4]) == 'vitamin A: 78%' and h_post[4][2].colour == theme.colour('number'), 'H2 sufficient vitamin A green')
-- H2 exact half-up rounding, large-integer overflow safety, pre-supper/recorded gorging suppression, and eating bar fill.
-- Keep sustainability >= 900 during gorging checks so at most 3 higher-severity icons appear and slot 4 is free for bowl_full.
pop.food_energy.sustainability_pm = 1000
local draw_lib = require('lib.draw')
local function inspect_health_and_gorging(meal_rec, eaten_v, burn_v)
  pop.food_energy.meal_recorded = meal_rec
  pop.food_energy.eaten_kcal = eaten_v
  pop.food_energy.burn_kcal = burn_v
  panel_detail.tabs:select('goods', true)
  panel_detail.tabs:select('health', true)
  local ht = panel_detail.stack.items[1].tooltip(5, 14)
  -- Measure rendered eating bar fill width in UI pixels.
  local bar_fill_px = 0
  local save_cq = render.create_quad
  render.create_quad = function(args)
    local id = save_cq(args)
    if args.x == 65 * ui.P and args.y == 17 * ui.P and args.height == 3 * ui.P and args.tint == theme.colour('number') then
      bar_fill_px = args.width // ui.P
    end
    return id
  end
  local h1_view = panel_detail.stack.items[1].draw(render.create_group(), 0, 0, width * ui.P)
  render.create_quad = save_cq
  h1_view:destroy()
  -- Check Health conditions list for 'gorging'.
  local health_gorging = false
  local save_dt = draw_lib.text
  draw_lib.text = function(res, grp, x, y, content, col, fn, align)
    if content == 'gorging' then health_gorging = true end
    return save_dt(res, grp, x, y, content, col, fn, align)
  end
  local h4_view = panel_detail.stack.items[4].draw(render.create_group(), 0, 0, width * ui.P)
  draw_lib.text = save_dt
  h4_view:destroy()
  -- Rebuild Pop card and check status icons for 'status_bowl_full'.
  tabs_by_title.Cards:select('location', true)
  tabs_by_title.Cards:select('pops', true)
  card = card_object.items[1]
  local card_gorging = false
  local base_sx = 21 + font.layout(pop.kind).width
  for i = 0, 3 do
    local _, spart = card.tooltip(base_sx + i * 10, 5)
    if spart == 'status_bowl_full' then card_gorging = true end
  end
  return ht, bar_fill_px, health_gorging, card_gorging
end
local eating_w = width - 65
local function check_h2_meal(eaten_v, burn_v, want_line, want_col, want_fill, want_gorging, msg)
  local ht, fill_px, h_gorg, c_gorg = inspect_health_and_gorging(true, eaten_v, burn_v)
  assert(tip_text(ht[1]) == want_line and ht[1][2].colour == theme.colour(want_col),
    msg .. ': got ' .. tip_text(ht[1]))
  -- The food-for-the-year tooltip shows the same meal with the same percentage and colour.
  if burn_v > 0 then
    local meal
    for _, line in ipairs(food_lib.year_tooltip(pop.food_energy)) do
      if tip_text(line):find('Last meal: ', 1, true) then meal = line end
    end
    assert(tip_text(meal):match('%b()$') == tip_text(ht[1]):match('%b()$') and meal[2].colour == ht[1][2].colour,
      msg .. ': the year tooltip says ' .. tip_text(meal))
  end
  assert(fill_px == want_fill, msg .. ': bar fill got ' .. fill_px .. ' want ' .. want_fill)
  assert(h_gorg == want_gorging and c_gorg == want_gorging,
    msg .. ': gorging mismatch health=' .. tostring(h_gorg) .. ' card=' .. tostring(c_gorg))
end
-- Pre-supper fallback when burn == 0, and large-burn pre-supper suppresses gorging & bar fill.
local ht_z, fill_z, hg_z, cg_z = inspect_health_and_gorging(false, 0, 0)
assert(tip_text(ht_z[1]) == 'Last meal: no meal yet' and fill_z == 0 and not hg_z and not cg_z,
  'H2 pre-supper zero burn omits daily need and suppresses gorging/bar')
local ht_big0, fill_big0, hg_big0, cg_big0 = inspect_health_and_gorging(false, 0, 100000000000000000)
assert(tip_text(ht_big0[1]) == 'Last meal: no meal yet; daily need 100000000000000000 kcal' and fill_big0 == 0 and not hg_big0 and not cg_big0,
  'H2 pre-supper huge burn suppresses gorging indicator and bar fill')
local ht_sup, fill_sup, hg_sup, cg_sup = inspect_health_and_gorging(false, 5000, 2000)
assert(tip_text(ht_sup[1]) == 'Last meal: no meal yet; daily need 2000 kcal' and fill_sup == 0 and not hg_sup and not cg_sup,
  'H2 meal_recorded=false suppresses gorging and bar even with nonzero eaten')
-- Recorded meals: half-percent rounding, zero-eaten, large-integer overflow, gorging boundary, float fallback.
check_h2_meal(1490000000000596, 2000000000000800, 'Last meal: 1490000000000596 / 2000000000000800 kcal (75%)', 'lock',
  food_lib.eating_bar_fill(1490000000000596, 2000000000000800, eating_w, true), false, 'exact 74.5% rounds half-up to 75% amber')
check_h2_meal(1490000000000595, 2000000000000800, 'Last meal: 1490000000000595 / 2000000000000800 kcal (74%)', 'over_limit',
  food_lib.eating_bar_fill(1490000000000595, 2000000000000800, eating_w, true), false, 'just below 74.5% stays 74% red')
check_h2_meal(1890000000000756, 2000000000000800, 'Last meal: 1890000000000756 / 2000000000000800 kcal (95%)', 'number',
  food_lib.eating_bar_fill(1890000000000756, 2000000000000800, eating_w, true), false, 'exact 94.5% rounds half-up to 95% green')
check_h2_meal(1890000000000755, 2000000000000800, 'Last meal: 1890000000000755 / 2000000000000800 kcal (94%)', 'lock',
  food_lib.eating_bar_fill(1890000000000755, 2000000000000800, eating_w, true), false, 'just below 94.5% stays 94% amber')
check_h2_meal(74499999999999999, 100000000000000000, 'Last meal: 74499999999999999 / 100000000000000000 kcal (74%)', 'over_limit',
  food_lib.eating_bar_fill(74499999999999999, 100000000000000000, eating_w, true), false, 'below 74.5% by less than a float can tell')
check_h2_meal(94499999999999999, 100000000000000000, 'Last meal: 94499999999999999 / 100000000000000000 kcal (94%)', 'lock',
  food_lib.eating_bar_fill(94499999999999999, 100000000000000000, eating_w, true), false, 'below 94.5% by less than a float can tell')
check_h2_meal(1e19, 1e19, 'Last meal: 10000000000000000000 / 10000000000000000000 kcal (100%)', 'number', eating_w // 2, false, 'past the integers')
check_h2_meal(0, 2000, 'Last meal: 0 / 2000 kcal (0%)', 'over_limit', 0, false, 'zero eaten shows 0% red and 0px bar')
check_h2_meal(100000000000000000, 200000000000000000, 'Last meal: 100000000000000000 / 200000000000000000 kcal (50%)', 'over_limit',
  eating_w // 4, false, 'huge 50% meal avoids overflow in pct, bar fill, and gorging')
check_h2_meal(100000000000000000, 100000000000000000, 'Last meal: 100000000000000000 / 100000000000000000 kcal (100%)', 'number',
  eating_w // 2, false, 'huge 100% meal avoids overflow in pct, bar fill, and gorging')
check_h2_meal(math.maxinteger, math.maxinteger, 'Last meal: 9223372036854775807 / 9223372036854775807 kcal (100%)', 'number',
  eating_w // 2, false, 'math.maxinteger ratio stays exact 100%, half bar, not gorging')
check_h2_meal(110000000000000000, 100000000000000000, 'Last meal: 110000000000000000 / 100000000000000000 kcal (110%)', 'number',
  (eating_w * 11) // 20, false, 'exact 110% threshold is not gorging')
check_h2_meal(110000000000000001, 100000000000000000, 'Last meal: 110000000000000001 / 100000000000000000 kcal (110%)', 'number',
  (eating_w * 11) // 20, true, '1 kcal over 110% threshold triggers gorging on both card and health')
check_h2_meal(0, 1000, 'Last meal: 0 / 1000 kcal (0%)', 'over_limit', 0, false, 'nothing eaten')
check_h2_meal(2000, 1000, 'Last meal: 2000 / 1000 kcal (200%)', 'number', eating_w, true, 'the most a supper asks for')
check_h2_meal(math.maxinteger, 1, 'Last meal: 9223372036854775807 / 1 kcal (>999%)', 'number', eating_w, true, 'beyond any supper')
-- An older table with food eaten and no burn: no percentage, no fill, no sign, no division.
check_h2_meal(500, 0, 'Last meal: 500 / 0 kcal', 'dim', 0, false, 'zero burn')
assert(food_lib.meal_pct(500, 0) == nil and food_lib.meal_pct(9994, 1000) == 999 and food_lib.meal_pct(9995, 1000) == 1000,
  'the percentage is exact to 999')
pop.food_energy.sustainability_pm = 780
-- C4 Pop card Row 5 rendered glyph tints & widths: 294px cyan gain, 202px amber+red & red score, 135px narrow, 105px omitted.
local orig_cq, orig_sp, orig_st = render.create_quad, render.set_position, render.set_tint
local c4_quads, c4_by_id = {}, {}
render.create_quad = function(args)
  local id = orig_cq(args)
  local e = {texture = args.texture, x = args.x, y = args.y, width = args.width, tint = args.tint}
  c4_quads[#c4_quads + 1] = e
  c4_by_id[id] = e
  return id
end
render.set_position = function(id, x, y)
  if c4_by_id[id] then c4_by_id[id].x = x; c4_by_id[id].y = y end
  return orig_sp(id, x, y)
end
render.set_tint = function(id, tint)
  if c4_by_id[id] then c4_by_id[id].tint = tint end
  return orig_st(id, tint)
end
local std_seven = ui.texture('ui/font/glyphs/U+0037.png')
local std_four = ui.texture('ui/font/glyphs/U+0034.png')
local std_plus = ui.texture('ui/font/glyphs/U+002B.png')
local std_minus = ui.texture('ui/font/glyphs/U+002D.png')
-- 1) 202px standard: amber 0.78 + red -0.14 (no green auto-recolor).
local c4_view = card.draw(render.create_group(), 0, 0, 202 * ui.P)
local saw_amber_7, saw_red_minus, saw_green_7 = false, false, false
for _, q in ipairs(c4_quads) do
  if q.y >= 44 * ui.P then
    if q.texture == std_seven and q.tint == theme.colour('lock') then saw_amber_7 = true end
    if q.texture == std_seven and q.tint == theme.colour('number') then saw_green_7 = true end
    if q.texture == std_minus and q.tint == theme.colour('over_limit') then saw_red_minus = true end
  end
end
assert(saw_amber_7 and saw_red_minus and not saw_green_7, 'C4 pop card preserves amber score and red delta tints without green auto-recolor')
c4_view:destroy()
local f_tip, f_part = card.tooltip(190, 49)
assert(f_part == 'food_for_year' and f_tip.title == 'food for the year', 'C4 pop card Row 5 food hover dispatches food_for_year')
-- 2) 294px wide: green 1.14 + cyan +0.12.
pop.food_energy.sustainability_pm = 1140
pop.food_energy.previous_sustainability_pm = 1020
c4_quads, c4_by_id = {}, {}
local w_view = card.draw(render.create_group(), 0, 0, 294 * ui.P)
local saw_green_4, saw_cyan_plus = false, false
for _, q in ipairs(c4_quads) do
  if q.y >= 44 * ui.P then
    if q.texture == std_four and q.tint == theme.colour('number') then saw_green_4 = true end
    if q.texture == std_plus and q.tint == theme.colour('term') then saw_cyan_plus = true end
  end
end
assert(saw_green_4 and saw_cyan_plus, 'C4 wide 294px card draws green score and cyan positive delta')
w_view:destroy()
local wf_tip, wf_part = card.tooltip(280, 49)
assert(wf_part == 'food_for_year' and wf_tip.title == 'food for the year', 'C4 wide card hover dispatches food_for_year')
-- 3) 202px red score (420 < 600).
pop.food_energy.sustainability_pm = 420
pop.food_energy.previous_sustainability_pm = nil
c4_quads, c4_by_id = {}, {}
local r_view = card.draw(render.create_group(), 0, 0, 202 * ui.P)
local saw_red_4 = false
for _, q in ipairs(c4_quads) do
  if q.y >= 44 * ui.P and q.texture == std_four and q.tint == theme.colour('over_limit') then saw_red_4 = true end
end
assert(saw_red_4, 'C4 red shortage score uses over_limit tint')
r_view:destroy()
-- 4) 135px narrow card: non-vacuous amber check strictly right of mood.
pop.food_energy.sustainability_pm = 780
pop.food_energy.previous_sustainability_pm = 920
c4_quads, c4_by_id = {}, {}
local n_view = card.draw(render.create_group(), 0, 0, 135 * ui.P)
local saw_narrow_amber, narrow_food_x = false, 999999
for _, q in ipairs(c4_quads) do
  if q.y >= 44 * ui.P and q.tint == theme.colour('lock') then
    saw_narrow_amber = true
    narrow_food_x = math.min(narrow_food_x, q.x)
  end
end
local mood_end_px = (82 + font.layout('+12').width) * ui.P
assert(saw_narrow_amber and narrow_food_x >= mood_end_px + 4 * ui.P, 'C4 narrow card draws amber food glyphs strictly right of mood')
n_view:destroy()
local nf_tip, nf_part = card.tooltip(126, 49)
assert(nf_part == 'food_for_year' and nf_tip.title == 'food for the year', 'C4 narrow card still opens food tooltip cleanly')
-- 5) 105px ultra-narrow card: omits food readout cleanly (zero overlap, no food_for_year hover).
c4_quads, c4_by_id = {}, {}
local u_view = card.draw(render.create_group(), 0, 0, 105 * ui.P)
render.create_quad, render.set_position, render.set_tint = orig_cq, orig_sp, orig_st
local saw_omitted_amber = false
for _, q in ipairs(c4_quads) do
  if q.y >= 44 * ui.P and q.tint == theme.colour('lock') then saw_omitted_amber = true end
end
assert(not saw_omitted_amber, 'C4 ultra-narrow card omits food readout instead of overlapping mood')
u_view:destroy()
local _, uf_part = card.tooltip(98, 49)
assert(uf_part ~= 'food_for_year', 'C4 ultra-narrow card does not expose omitted food hit region')
pop.food_energy = saved_fe
note('food_kcal_view_checks_ok')
";
