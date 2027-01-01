//! Location panel layout, graph icons, building/pop detail, and vehicle return tests.

use super::*;

#[test]
fn an_effective_list_look_choice_marks_unsaved_but_reselecting_it_does_not() {
    let mut rig = rig(&[
        "time(1, 1) select_place('rowan', 'Rowan') announce_tabs()",
        "announce_look()",
    ]);
    rig.opened();
    click_tab(&mut rig, "pops");
    rig.opened();
    assert!(
        rig.control_receiver
            .try_iter()
            .all(|message| !matches!(message, crate::game::core::Message::MarkUnsaved)),
        "changing the location tab is navigation"
    );
    click_look(&mut rig, "rows");
    assert!(notes(&rig).iter().any(|line| line == "unsaved_count 1"));
    click_look(&mut rig, "rows");
    assert!(notes(&rig).iter().any(|line| line == "unsaved_count 1"));
    click_look(&mut rig, "cards");
    assert!(notes(&rig).iter().any(|line| line == "unsaved_count 2"));
    let marks: Vec<_> = notes(&rig)
        .into_iter()
        .filter(|line| line.starts_with("unsaved_count "))
        .collect();
    assert_eq!(marks, ["unsaved_count 1", "unsaved_count 2"]);
    assert_eq!(
        rig.control_receiver.try_iter().collect::<Vec<_>>(),
        [
            crate::game::core::Message::MarkUnsaved,
            crate::game::core::Message::MarkUnsaved,
        ],
        "the effective look choices reach the real core channel once each"
    );
}

#[test]
fn the_location_tab_offers_a_graph_icon_after_each_figure_that_has_a_graph() {
    let mut rig = rig(&[r"
local loc = require('lib.location')
local ui = require('lib.ui')
local place = VIEWS[1].cards
local calls = {}
loc.set_graph_handler(function(subject, graph) calls[#calls + 1] = subject.kind .. ':' .. subject.id .. ' ' .. graph end)
local function clicks(width)
  calls = {}
  local rows = loc.rows(loc.lines('location', place, width * ui.P), width * ui.P)
  local spots = 0
  for _, row in ipairs(rows) do
    if type(row) == 'table' then
      for _, spot in ipairs(row.hotspots or {}) do
        spots = spots + 1
        assert(spot.icon == 'graph' and type(spot.x) == 'number', 'an icon with a place')
        spot.on_click()
      end
    end
  end
  return spots, rows
end
local expected = {}
for _, entry in ipairs({'people', 'people', 'people', 'births_deaths', 'births_deaths', 'food_year'}) do
  expected[#expected + 1] = 'place:' .. place.id .. ' ' .. entry
end
for _, price in ipairs(place.prices) do expected[#expected + 1] = 'place:' .. place.id .. ' price:' .. price.good end
-- Wide, the figures pair up; narrow, they stack: the same icons open the same graphs either way.
for _, width in ipairs({300, 133}) do
  local spots = clicks(width)
  assert(spots == #expected, 'icons at ' .. width .. ': ' .. spots .. ' of ' .. #expected)
  assert(table.concat(calls, '|') == table.concat(expected, '|'), table.concat(calls, '|'))
end
-- No handler, no icons.
loc.set_graph_handler(nil)
local _, plain = clicks(300)
for _, row in ipairs(plain) do assert(type(row) ~= 'table' or row.hotspots == nil, 'no icons without a handler') end
"]);
    rig.opened();
}

#[test]
fn location_sections_reflow_capacity_figures_and_people() {
    let mut rig = rig(&[r#"
local loc = require('lib.location')
local ui = require('lib.ui')
local place = VIEWS[1].cards
place.workers, place.dependents, place.sustainability_pm = 247, 165, 740
place.footprint_m2, place.prepared_m2, place.max_buildable_m2 = 41200000, 96000000, 96000000
place.storage_used_l, place.storage_capacity_l = 1644000000, 3840000000
local rows = loc.rows(loc.lines('location', place, 133 * ui.P), 133 * ui.P)
local found = {}
for _, row in ipairs(rows) do
  if type(row) == 'table' then
    local joined = ""
    for _, cell in ipairs(row.cells) do found[cell.text] = true; joined = joined .. cell.text end
    found[joined] = true
  end
end
for _, expected in ipairs({'people', 'housing', 'land and storage', 'weather', 'market',
  '41200000/96000000 m²', '1644000000/', '3840000000 L'}) do
  assert(found[expected], 'missing row ' .. expected)
end
local function check_rows(items, width)
  for _, row in ipairs(items) do
    if type(row) == 'table' then
      for _, cell in ipairs(row.cells) do
        local w = font.layout(cell.text, cell.font or "standard").width
        local left = cell.align == 'right' and cell.x - w or cell.x
        assert(left >= 0 and left + w <= width, 'cell outside row: ' .. cell.text)
      end
    end
  end
end
check_rows(rows, 133)
local function joined(row)
  local parts = {}
  for _, cell in ipairs(row.cells) do parts[#parts + 1] = cell.text end
  return table.concat(parts)
end
local function row_of(items, label)
  for index, row in ipairs(items) do
    if type(row) == 'table' and row.cells[1] and row.cells[1].text == label then return index end
  end
  error('missing row ' .. label)
end
local births, deaths = 0, 0
for _, pop in ipairs(place.pops) do births, deaths = births + pop.births, deaths + pop.deaths end
for index, expected in ipairs({'412 people', '247 workers', '165 dependents', births .. ' births', deaths .. ' deaths'}) do
  assert(joined(rows[index + 1]) == expected and #rows[index + 1].cells == 2, 'people row order ' .. expected)
end
assert(joined(rows[7]) == 'food for the year' and rows[7].bar == nil, 'narrow food label avoids overlapping its readout')
assert(joined(rows[8]) == '0.74' and rows[8].bar.mode == 'year', 'narrow food bar and readout sit cleanly on the next row')
assert(joined(rows[9]) == 'housing', 'housing follows the food bar')
local land = row_of(rows, 'building land')
assert(#rows[land].cells == 1 and rows[land].bar == nil, 'land label is alone')
assert(joined(rows[land + 1]) == '41200000/96000000 m²' and rows[land + 1].bar == nil, 'land figure is alone')
assert(#rows[land + 2].cells == 0 and rows[land + 2].bar.mode == 'capacity', 'land bar is third')
local storage = row_of(rows, 'storage')
assert(storage == land + 3, 'storage follows the land figure')
assert(joined(rows[storage + 1]) == '1644000000/' and joined(rows[storage + 2]) == '3840000000 L', 'storage splits after slash')
assert(#rows[storage + 3].cells == 0 and rows[storage + 3].bar.mode == 'capacity', 'storage bar follows both parts')
assert(row_of(rows, 'market') > storage + 3, 'market follows the complete figure')
local function ordinary_land(value)
  place.footprint_m2 = value
  return loc.rows(loc.lines('location', place, 202 * ui.P), 202 * ui.P)
end
place.prepared_m2, place.max_buildable_m2 = 96000, 96000
local ordinary = ordinary_land(41200)
assert(joined(ordinary[2]) == '412 people247 workers' and #ordinary[2].cells == 4, 'first people pair has two columns')
assert(joined(ordinary[3]) == '165 dependents' .. births .. ' births' and #ordinary[3].cells == 4, 'second people pair has two columns')
assert(joined(ordinary[4]) == deaths .. ' deaths' and #ordinary[4].cells == 2, 'last people figure')
assert(joined(ordinary[5]) == 'food for the year0.74' and ordinary[5].bar.mode == 'year', 'food follows people')
local ordinary_index = row_of(ordinary, 'building land')
assert(joined(ordinary[ordinary_index]) == 'building land41200/96000 m²' and ordinary[ordinary_index].bar ~= nil,
  'ordinary land figure fits in one row')
place.prepared_m2, place.max_buildable_m2 = 96000000, 96000000
local large = ordinary_land(41200000)
local large_index = row_of(large, 'building land')
assert(joined(large[large_index]) == 'building land41200000/96000000 m²' and large[large_index].bar == nil,
  'large ordinary figure shares the label row')
assert(#large[large_index + 1].cells == 0 and large[large_index + 1].bar.mode == 'capacity', 'large ordinary figure bar is second row')
assert(row_of(large, 'storage') == large_index + 2, 'storage follows the two-row figure')
place.basic_housing_occupants, place.basic_housing_capacity = 0, 0
place.makeshift_housing_occupants, place.makeshift_housing_capacity = 1, 0
local wider = loc.rows(loc.lines('location', place, 202 * ui.P), 202 * ui.P)
local empty, full = false, false
for _, row in ipairs(wider) do
  if type(row) == 'table' and row.bar and row.bar.mode == 'capacity' then
    empty = empty or row.bar.value == 0
    full = full or row.bar.value == 1
  end
end
assert(empty and full, 'zero capacity bars')
check_rows(wider, 202)
"#]);
    rig.opened();
}

#[test]
fn building_detail_uses_the_delivered_event_revision_for_stock_colours() {
    let mut rig = rig(&[
        r"local farm = VIEWS[1].cards.buildings[1]
farm.stock = {{good = 'honey', amount = 10, charged_ml = 3500, outside = false},
  {good = 'peat', amount = 1, charged_ml = 0, outside = true}}
farm.store_capacity_ml = 10000; farm.made = {{good = 'honey', amount = 12}}
colour_watch = true
panel_detail = require('lib.location_detail').new{view = {width = 1800, height = 900}, top = function() return 0 end,
  open_character = function() end, on_go = function() end}
panel_detail:open('building', 'cards', 'Cards', 1, 1, 1, 0)
local header = panel_detail.stack.items[1]
local cattle = header.tooltip(1, 35)
assert(cattle ~= nil and cattle.title == 'cattle', 'herd icon opens its glossary')
local method = panel_detail.stack.items[2].tooltip(1, 12)
assert(method ~= nil and method.title == 'mixed farming', 'method icon opens its glossary')
local stock = panel_detail.stack.items[4]
assert(stock.tooltip(1, 15) ~= nil, 'storage total keeps its tooltip')
local good_hit = stock.hits[2]
local good_tip = stock.tooltip(good_hit.x + 1, good_hit.y + 1)
assert(good_tip and good_tip.title == 'honey', 'good icon opens its glossary, not the store tooltip')
local name_tip = stock.tooltip(good_hit.x + 13, good_hit.y + 1)
assert(name_tip and name_tip.title == 'honey', 'good name opens its glossary')
note('before_revision')",
        "panel_detail:refresh(1, 2, 0); note('blighted_revision')",
        "panel_detail:refresh(1, 1, 0); note('unblighted_revision')",
    ]);
    rig.opened();
    rig.opened();
    rig.opened();
    let captured = notes(&rig);
    assert!(
        captured.iter().any(|line| line.contains("honey blight")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line.contains("#b7a23c=10")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line.contains("3.5 / 10 L")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line.contains("35%")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line.contains("outside")),
        "{captured:?}"
    );
}

#[test]
fn detail_binds_the_original_pop_slot_refreshes_and_closes_on_world_change() {
    let mut rig = rig(&[
        r"VIEWS[1].cards.pops[1].stock = {{good = 'oats', amount = 11, charged_ml = 1000, outside = false}}
VIEWS[1].cards.pops[2].stock = {{good = 'honey', amount = 27, charged_ml = 3500, outside = false}}
VIEWS[1].cards.pops[2].room_ml = 10000
local members_calls = {}
game.pop_members = function(place, slot, revision)
  note('members ' .. place .. ' ' .. slot .. ' ' .. revision)
  return {}
end
colour_watch = true
panel_detail = require('lib.location_detail').new{view = {width = 1800, height = 900}, top = function() return 0 end,
  open_character = function() end, on_go = function() end}
panel_detail:open('pop', 'cards', 'Cards', 2, 1, 1, 0)
note('pop_open ' .. tostring(panel_detail:is_open()))",
        "panel_detail:refresh(2, 2, 0); note('pop_refreshed ' .. tostring(panel_detail:is_open()))",
        "panel_detail:refresh(2, 2, 1); note('pop_new_world ' .. tostring(panel_detail:is_open()))",
    ]);
    for _ in 0..3 {
        rig.opened();
    }
    let captured = notes(&rig);
    assert!(
        captured.iter().any(|line| line == "members cards 1 1"),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line == "members cards 1 2"),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line.contains("#5fb35a=27")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line == "pop_new_world false"),
        "{captured:?}"
    );
}

#[test]
fn roof_status_counts_people_without_shelter() {
    let mut rig = rig(&[r"
local pop = VIEWS[1].cards.pops[1]
pop.basic_housing, pop.makeshift_housing = 0, 0
time(1, 1); select_place('cards', 'Cards'); tabs_by_title.Cards:select('pops', true)
local card = card_object.items[1]
local status, part = card.tooltip(21 + font.layout(pop.kind).width, 5)
assert(part == 'status_roof', 'homeless people show the shelter warning')
assert(status[1]:match('Makeshift shelter or none'), 'the tooltip names the missing shelter')
"]);
    rig.opened();
}

#[test]
fn narrow_building_detail_wraps_herds_and_keeps_method_targets_inside() {
    let mut rig = rig(&[r"local farm = VIEWS[1].cards.buildings[1]
farm.kind = 'demesne'
farm.methods = {{id = 'coastal_subsistence', levels = 15}}
farm.herds = {{species='cattle', head=16, maximum=24}, {species='pigs', head=10, maximum=16},
  {species='sheep', head=9, maximum=14}, {species='horses', head=4, maximum=6}}
panel_detail = require('lib.location_detail').new{view = {width = 360, height = 700}, top = function() return 0 end,
  open_character = function() end, on_go = function() end}
panel_detail:open('building', 'cards', 'Cards', 1, 1, 1, 0)
local stack = panel_detail.stack
local width = stack.row_w // require('lib.ui').P
local header, methods = stack.items[1], stack.items[2]
local horse, max_y = nil, 0
for _, hit in ipairs(header.hits) do
  assert(hit.x >= 0 and hit.x + hit.width <= width, 'herd hit inside the panel')
  if hit.content and hit.content.title == 'horses' then horse = hit end
  max_y = math.max(max_y, hit.y)
end
assert(horse ~= nil and horse.y > 34, 'horses wrapped to another row')
assert(methods.height >= 33, 'method level wrapped below its name')
assert(methods.tooltip(1, 12) ~= nil, 'method icon target remains reachable')
note('narrow_detail_ok')"]);
    rig.opened();
    assert!(notes(&rig).iter().any(|line| line == "narrow_detail_ok"));
}

#[test]
fn zero_capacity_omits_empty_stock_and_shows_outside_and_overflow_stock() {
    let mut rig = rig(&[
        r"local farm = VIEWS[1].cards.buildings[1]
farm.store_capacity_ml = 0; farm.stock = {}; farm.made = {}
colour_watch = true
panel_detail = require('lib.location_detail').new{view = {width = 1800, height = 900}, top = function() return 0 end,
  open_character = function() end, on_go = function() end}
panel_detail:open('building', 'cards', 'Cards', 1, 1, 1, 0)
assert(#panel_detail.stack.items == 3, 'empty zero-capacity stock omitted')
farm.stock = {{good = 'peat', amount = 1, charged_ml = 0, outside = true}}
panel_detail:refresh(1, 1, 0)
assert(#panel_detail.stack.items == 4, 'outside stock shown')
note('outside_done')",
        r"VIEWS[1].cards.buildings[1].stock = {{good = 'honey', amount = 10, charged_ml = 3500, outside = false}}
panel_detail:refresh(1, 1, 0); note('overflow_done')",
    ]);
    rig.opened();
    rig.opened();
    let captured = notes(&rig);
    assert!(
        captured.iter().any(|line| line.contains("0 / 0 L")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line.contains("outside")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line.contains("#f66155=3.5")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line.contains('—')),
        "{captured:?}"
    );
}

#[test]
fn standalone_pop_portraits_open_a_character_and_keep_an_overflow_chip() {
    let mut rig = rig(&[r"game.pop_members = function()
  local people = {}
  for i = 1, 20 do people[i] = {id=i, name='Person ' .. i, epithet='', house='', role='worker'} end
  return people
end
panel_detail = require('lib.location_detail').new{view = {width = 1800, height = 900}, top = function() return 0 end,
  open_character = function(id, world) note('portrait_open ' .. id .. ' ' .. world) end, on_go = function() end}
panel_detail:open('pop', 'cards', 'Cards', 1, 1, 1, 0)
local portraits = panel_detail.stack.items[4]
local first, chip
for _, hit in ipairs(portraits.hits) do
  if hit.part == 'portrait' and first == nil then first = hit end
  if hit.part == 'chip' then chip = hit end
end
assert(first and first.open, 'the first portrait is not selected and remains clickable')
assert(chip and chip.content.title:find('more'), 'overflow chip lists remaining members')
first.open(); require('lib.pointer').dispatch({})"]);
    rig.opened();
    assert!(notes(&rig).iter().any(|line| line == "portrait_open 1 0"));
}

#[test]
fn blighted_long_stock_name_keeps_the_mark_and_hit_inside_a_narrow_panel() {
    let mut rig = rig(&[r"local good = 'an_extraordinarily_long_good_name'
game.blights = function() return {good} end
local farm = VIEWS[1].cards.buildings[1]
farm.stock = {{good=good, amount=3, charged_ml=3000, outside=false}}; farm.store_capacity_ml = 10000
ellipsis_watch = true; colour_watch = true
panel_detail = require('lib.location_detail').new{view = {width = 360, height = 700}, top = function() return 0 end,
  open_character = function() end, on_go = function() end}
panel_detail:open('building', 'cards', 'Cards', 1, 1, 1, 0)
local stock = panel_detail.stack.items[4]
local width = panel_detail.stack.row_w // require('lib.ui').P
for _, hit in ipairs(stock.hits) do assert(hit.x + hit.width <= width, 'stock target remains inside the panel') end
note('narrow_stock_ok')"]);
    rig.opened();
    let recorded = notes(&rig);
    assert!(
        recorded.iter().any(|line| line.contains("… blight")),
        "{recorded:?}"
    );
    assert!(recorded.iter().any(|line| line == "ellipsis_glyph_ok"));
    assert!(recorded.iter().any(|line| line == "narrow_stock_ok"));
}

#[test]
fn standalone_pop_shows_zero_capacity_stock_in_each_case() {
    let mut rig = rig(&[
        r"local pop = VIEWS[1].cards.pops[1]
pop.room_ml = 0; pop.stock = {}; colour_watch = true
panel_detail = require('lib.location_detail').new{view = {width = 1800, height = 900}, top = function() return 0 end,
  open_character = function() end, on_go = function() end}
panel_detail:open('pop', 'cards', 'Cards', 1, 1, 1, 0)
assert(#panel_detail.stack.items == 4, 'empty zero-room pop has no stock section')
pop.stock = {{good='peat', amount=1, charged_ml=0, outside=true}}
panel_detail:refresh(1, 1, 0)
assert(#panel_detail.stack.items == 5, 'outside stock is shown')",
        r"VIEWS[1].cards.pops[1].stock = {{good='honey', amount=10, charged_ml=3500, outside=false}}
panel_detail:refresh(1, 1, 0); note('charged_pop_done')",
    ]);
    rig.opened();
    rig.opened();
    let recorded = notes(&rig);
    assert!(
        recorded.iter().any(|line| line.contains("0 / 0 L")),
        "{recorded:?}"
    );
    assert!(
        recorded.iter().any(|line| line.contains("outside")),
        "{recorded:?}"
    );
    assert!(
        recorded.iter().any(|line| line.contains("#f66155=3.5")),
        "{recorded:?}"
    );
    assert!(
        recorded.iter().any(|line| line.contains('—')),
        "{recorded:?}"
    );
}

#[test]
fn pop_detail_lists_hourly_vehicles_and_jobs_and_opens_a_vehicle() {
    let mut rig = rig(&[r"
game.pop_trade = function(place, slot, world)
  assert(place == 'cards' and slot == 0 and world == '0')
  return {vehicles={{number='7',kind='hand_cart',free=true,expedition=false,carrier=false,load_g=0,load_ml=0,
    capacity_g=150000,capacity_ml=500000,crew=0,full_crew=1,pace_pm=false}},
    jobs={{label='building ox_cart',state='gathering',hours_left=false,lacks={{id='hardwood',amount=2}}},
      {label='trip to elsewhere',state='outbound',hours_left=false,lacks={}}},
    taken={{number='6',kind='ox_cart',when='768-01-02 12:00',why='fuel',parts={{id='hardwood',amount=3}}}}}
end
colour_watch = true
panel_detail = require('lib.location_detail').new{view = {width = 1800, height = 900}, top = function() return 0 end,
  open_character = function() end, on_go = function() end,
  open_vehicle = function(vehicle, place, index, world) note('vehicle_open ' .. vehicle.number .. ' ' .. place .. ' ' .. index .. ' ' .. world) end}
panel_detail:open('pop', 'cards', 'Cards', 1, 1, 1, 0)
local items = panel_detail.stack.items
local card = items[#items - 3]
assert(card.on_click, 'vehicle card is clickable')
card.on_click(); require('lib.pointer').dispatch({})
note('pop_trade_ok')
"]);
    rig.opened();
    let captured = notes(&rig);
    assert!(
        captured
            .iter()
            .any(|line| line == "vehicle_open 7 cards 1 0"),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line == "pop_trade_ok"),
        "{captured:?}"
    );
    assert!(
        captured
            .iter()
            .any(|line| line.contains("building ox cart")),
        "{captured:?}"
    );
    for shown in ["ox cart for fuel", "3 hardwood"] {
        assert!(
            captured.iter().any(|line| line.contains(shown)),
            "{captured:?}"
        );
    }
    assert!(
        captured
            .iter()
            .any(|line| line.contains("trip to elsewhere")),
        "{captured:?}"
    );
}

#[test]
fn vehicle_return_does_not_rebind_a_changed_pop() {
    let mut rig = rig(&[r"
game.pop_members = function() return {} end
panel_detail = require('lib.location_detail').new{view = {width = 1800, height = 900}, top = function() return 0 end,
  open_character = function() end, on_go = function() end}
panel_detail:open('pop', 'cards', 'Cards', 1, 1, 1, 0)
local original = panel_detail.item_kind
panel_detail:close()
VIEWS[1].cards.pops[1].kind = 'replacement'
assert(not panel_detail:return_to_pop('cards', 1, original, 1, 1, 0), 'a different pop is not rebound')
assert(not panel_detail:is_open())
VIEWS[1].cards.pops[1].kind = original
assert(panel_detail:return_to_pop('cards', 1, original, 1, 1, 0), 'the same pop returns')
"]);
    rig.opened();
}
