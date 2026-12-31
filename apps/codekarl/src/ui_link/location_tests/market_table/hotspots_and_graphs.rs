//! Market graph hotspots, reorder cancellation, and time-bar graph shortcut tests.

use super::*;

#[test]
fn market_hotspots_cancel_on_reorder_and_stay_clear_of_narrow_prices() {
    assert_reordered_market_cancels_held_click();
    assert_queued_down_before_reorder_is_rejected();
    assert_narrow_expanded_market_omits_overlapping_hotspots();
    assert_narrow_food_score_stays_clear_of_its_hotspot();
    assert_wide_expanded_market_hotspot_opens_graph();
}

fn assert_reordered_market_cancels_held_click() {
    let mut rig = rig_with_prelude_at(
        PANEL_BARS,
        &[r"
local loc = require('lib.location')
local pointer = require('lib.pointer')
local opened = {}
loc.set_graph_handler(function(subject, graph)
  opened[#opened + 1] = subject.id .. ':' .. graph
end)
local oats1 = price('oats', 100000, 100, 10, 5); oats1.category_path = {'grain'}
local barley1 = price('barley', 50000, 50, 5, 10); barley1.category_path = {'grain'}
VIEWS[1].rowan.prices = {oats1, barley1}
local oats2 = price('oats', 40000, 100, 10, 5); oats2.category_path = {'grain'}
local barley2 = price('barley', 200000, 50, 5, 10); barley2.category_path = {'grain'}
VIEWS[2].rowan.prices = {oats2, barley2}
time(1, 1); select_place('rowan', 'Rowan')
-- Sort by price descending and expand grain so oats is row 1 of the category and barley is row 2.
panel_bar:choose(2)
local cat_index
for index, item in ipairs(list_object.items) do
  if type(item.tag) == 'table' and item.tag.market_category == 'grain' then cat_index = index end
end
assert(cat_index ~= nil)
list_object.on_select(cat_index)
local first_index = cat_index + 1
assert(list_object.items[first_index].cells[1].text == 'oats')
local spot = list_object.lines[first_index].hot[1]
assert(spot ~= nil and spot.id == 'rowan:price:oats')
local widget = pointer.widget(spot.key)
widget:on_event({kind = 'down'}, true)
assert(spot.pressed)
-- Live refresh swaps barley into that row while the mouse button is still held.
time(2, 2)
assert(list_object.items[first_index].cells[1].text == 'barley')
assert(list_object.lines[first_index].hot[1] == spot and spot.id == 'rowan:price:barley')
assert(not spot.pressed, 'reordering into another good cancels the held press')
widget:on_event({kind = 'up', inside = true}, true)
assert(#opened == 0, 'releasing after reorder must not open the wrong good: ' .. table.concat(opened, ','))
-- A fresh click now opens barley as expected.
widget:on_event({kind = 'down'}, true)
widget:on_event({kind = 'up', inside = true}, true)
assert(#opened == 1 and opened[1] == 'rowan:price:barley', table.concat(opened, ','))
loc.set_graph_handler(nil)
note('reordered_market_ok')
"],
        1800,
        900,
        2,
    );
    rig.opened();
    assert!(
        notes(&rig).iter().any(|line| line == "reordered_market_ok"),
        "{:?}",
        notes(&rig)
    );
}

fn assert_narrow_expanded_market_omits_overlapping_hotspots() {
    let mut narrow = rig_with_prelude_at(
        PANEL_BARS,
        &[r"
local loc = require('lib.location')
local ui = require('lib.ui')
loc.set_graph_handler(function() end)
local goods = {}
local target = price('oats', 97250, 100, 10, 5); target.category_path = {'grain'}
goods[1] = target
for i = 2, 60 do
  goods[i] = price('good' .. i, 1000 + i * 10, 5, 10, 20)
end
VIEWS[1].rowan.prices = goods
time(1, 1); select_place('rowan', 'Rowan')
assert(#list_object.items * 26 > list_object.view_height, 'list overflows to 133px row width')
local cat_index
for index, item in ipairs(list_object.items) do
  if type(item.tag) == 'table' and item.tag.market_category == 'grain' then cat_index = index end
end
assert(cat_index ~= nil, 'grain category found')
list_object.on_select(cat_index)
local good_index = cat_index + 1
local row = list_object.items[good_index]
assert(row ~= nil and row.cells ~= nil and row.cells[1].x == 24 and row.cells[2].text == '97.25',
  'expected indented oats row at 97.25')
local price_left = row.cells[2].x - font.layout(row.cells[2].text).width
-- At the floor width (133 px) with price 97.25 (price_left = 25) and one level of indent (name_x = 24), no hotspot fits clear of the price.
assert(row.hotspots == nil, 'overlapping market hotspot must be omitted on narrow expanded rows')
for _, item in ipairs(list_object.items) do
  if type(item) == 'table' and item.cells ~= nil and #item.cells == 3 and item.hotspots ~= nil then
    local col_price_left = item.cells[2].x - font.layout(item.cells[2].text).width
    for _, spot in ipairs(item.hotspots) do
      assert(spot.x + 11 <= col_price_left, 'hotspot hit box must stay clear of price column')
    end
  end
end
-- Scroll the indented row into view and record the screen point over its price text.
list_object:scroll_to(good_index)
local row_key = list_object.row_keys[good_index]
assert(row_key ~= nil, 'row_key exists after scroll_to')
local px = list_object.origin_x + list_object.x + (price_left + 4) * ui.P
local py = list_object.origin_y + list_object.y - list_object.s + (good_index - 1) * require('lib.list').ROW + 6 * ui.P
note('narrow_row_key ' .. row_key)
note(string.format('narrow_price_pt %g %g', px, py))
loc.set_graph_handler(nil)
"],
        200,
        800,
        2,
    );
    narrow.opened();
    let row_key = pnote(&narrow, "narrow_row_key ")
        .strip_prefix("narrow_row_key ")
        .unwrap()
        .to_owned();
    let (px, py) = ppoint(&narrow, "narrow_price_pt");
    assert_eq!(
        narrow.key_at(px, py).as_deref(),
        Some(row_key.as_str()),
        "price area must hit the row (for price tooltip) rather than an overlapping hotspot"
    );
}

fn assert_wide_expanded_market_hotspot_opens_graph() {
    // At a wider width, the same expanded market row keeps its graph hotspot clear of the price column and opens the graph on click.
    let mut wide = rig_with_prelude_at(
        PANEL_BARS,
        &[r"
local loc = require('lib.location')
local ui = require('lib.ui')
local opened = {}
loc.set_graph_handler(function(subject, graph) opened[#opened + 1] = subject.id .. ':' .. graph end)
local target = price('oats', 97250, 100, 10, 5); target.category_path = {'grain'}
VIEWS[1].rowan.prices = {target}
time(1, 1); select_place('rowan', 'Rowan')
local cat_index
for index, item in ipairs(list_object.items) do
  if type(item.tag) == 'table' and item.tag.market_category == 'grain' then cat_index = index end
end
assert(cat_index ~= nil)
list_object.on_select(cat_index)
local good_index = cat_index + 1
local row = list_object.items[good_index]
assert(row.hotspots ~= nil and #row.hotspots == 1)
local wide_price_left = row.cells[2].x - font.layout(row.cells[2].text).width
assert(row.hotspots[1].x + 11 <= wide_price_left, 'wide expanded hotspot stays clear of price')
local spot = list_object.lines[good_index].hot[1]
local hx = list_object.origin_x + list_object.x + (row.hotspots[1].x + 4) * ui.P
local hy = list_object.origin_y + list_object.y - list_object.s + (good_index - 1) * require('lib.list').ROW + 6 * ui.P
note('wide_spot_key ' .. spot.key)
note(string.format('wide_spot_pt %g %g', hx, hy))
frame.on_update(function(f)
  require('lib.pointer').dispatch(f.pointer)
  if #opened > 0 then note('wide_opened ' .. table.concat(opened, ',')) end
end)
"],
        1800,
        900,
        2,
    );
    wide.opened();
    let spot_key = pnote(&wide, "wide_spot_key ")
        .strip_prefix("wide_spot_key ")
        .unwrap()
        .to_owned();
    let (hx, hy) = ppoint(&wide, "wide_spot_pt");
    assert_eq!(
        wide.key_at(hx, hy).as_deref(),
        Some(spot_key.as_str()),
        "expanded market hotspot must win hit test at wide width"
    );
    wide.feed(&[
        PointerEvent::Down(points(hx, hy)),
        PointerEvent::Up(points(hx, hy)),
    ]);
    wide.deliver_fixture_frame_at(1800, 900, 2);
    assert_eq!(pnote(&wide, "wide_opened "), "wide_opened rowan:price:oats");
}

fn assert_queued_down_before_reorder_is_rejected() {
    let mut rig = rig_with_prelude_at(
        PANEL_BARS,
        &[r"
local loc = require('lib.location')
local ui = require('lib.ui')
local pointer = require('lib.pointer')
local opened, frame_n = {}, 0
loc.set_graph_handler(function(subject, graph) opened[#opened + 1] = subject.id .. ':' .. graph end)
local oats1 = price('oats', 100000, 100, 10, 5); oats1.category_path = {'grain'}
local barley1 = price('barley', 50000, 50, 5, 10); barley1.category_path = {'grain'}
VIEWS[1].rowan.prices = {oats1, barley1}
local oats2 = price('oats', 40000, 100, 10, 5); oats2.category_path = {'grain'}
local barley2 = price('barley', 200000, 50, 5, 10); barley2.category_path = {'grain'}
VIEWS[2].rowan.prices = {oats2, barley2}
time(1, 1); select_place('rowan', 'Rowan')
panel_bar:choose(2)
local cat_index
for index, item in ipairs(list_object.items) do
  if type(item.tag) == 'table' and item.tag.market_category == 'grain' then cat_index = index end
end
list_object.on_select(cat_index)
local first_index = cat_index + 1
local spot = list_object.lines[first_index].hot[1]
local old_tag = spot.tag
local hx = list_object.origin_x + list_object.x + (list_object.items[first_index].hotspots[1].x + 4) * ui.P
local hy = list_object.origin_y + list_object.y - list_object.s + (first_index - 1) * require('lib.list').ROW + 6 * ui.P
note(string.format('queued_pt %g %g', hx, hy))
frame.on_update(function(f)
  frame_n = frame_n + 1
  if frame_n == 1 then
    -- Reorder before dispatching the buffered down/up routed against the pre-reorder scene.
    time(2, 2)
    assert(list_object.items[first_index].cells[1].text == 'barley')
    assert(spot.tag ~= old_tag, 'reorder must advance published hit tag')
    pointer.dispatch(f.pointer)
    local saw_stale = false
    for _, ev in ipairs(f.pointer.events) do
      if ev.kind == 'down' then
        assert(ev.tag == old_tag, 'routed down carried pre-reorder tag')
        assert(ev.functional == false, 'stale queued down must be non-functional')
        saw_stale = true
      end
    end
    assert(saw_stale, 'queued down event delivered')
    local bx = list_object.origin_x + list_object.x + (list_object.items[first_index].hotspots[1].x + 4) * ui.P
    note(string.format('fresh_pt %g %g', bx, hy))
    note('after_stale ' .. tostring(#opened))
  else
    pointer.dispatch(f.pointer)
    note('after_fresh ' .. table.concat(opened, ','))
  end
end)
"],
        1800,
        900,
        2,
    );
    rig.opened();
    let (hx, hy) = ppoint(&rig, "queued_pt");
    // Routed against pre-reorder scene (oats); frame 1 reorders to barley before dispatching this click.
    rig.feed(&[
        PointerEvent::Down(points(hx, hy)),
        PointerEvent::Up(points(hx, hy)),
    ]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    assert_eq!(pnote(&rig, "after_stale "), "after_stale 0");
    // Fresh click routed after reorder at barley's updated hotspot coordinates opens barley.
    let (bx, by) = ppoint(&rig, "fresh_pt");
    rig.feed(&[
        PointerEvent::Down(points(bx, by)),
        PointerEvent::Up(points(bx, by)),
    ]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    assert_eq!(
        pnote(&rig, "after_fresh "),
        "after_fresh rowan:price:barley"
    );
}

/// A narrow panel puts the food row's bar and value on a second row (CK-641), so the graph icon stays and never covers the value,
/// however long it is (CK-639).
fn assert_narrow_food_score_stays_clear_of_its_hotspot() {
    let mut rig = rig_with_prelude_at(
        PANEL_BARS,
        &[r"
local loc = require('lib.location')
local ui = require('lib.ui')
loc.set_graph_handler(function() end)
local goods = {}
for i = 1, 60 do goods[i] = price('good' .. i, 1000 + i * 10, 5, 10, 20) end
VIEWS[1].rowan.prices = goods
-- The label's row must keep its icon; the value's row and cell are returned.
local function food_value(text)
  for index, item in ipairs(list_object.items) do
    if type(item) == 'table' and item.cells ~= nil and item.cells[1].text == 'food for the year' then
      assert(item.hotspots ~= nil and #item.hotspots == 1 and item.hotspots[1].id == 'rowan:food_year', text .. ' keeps its hotspot')
      local row, cell = index, item.cells[2]
      if cell == nil then row, cell = index + 1, list_object.items[index + 1].cells[1] end
      assert(cell.text == text, text .. ' got ' .. cell.text)
      local left = cell.x - font.layout(cell.text).width
      local shown = list_object.items[row]
      assert(row ~= index or item.hotspots[1].x + 11 <= left, text .. ' must stay clear of the food hotspot')
      assert(row == index or shown.hotspots == nil, text .. ' has a row without a hotspot')
      assert(left >= 0 and (shown.bar == nil or shown.bar.x + shown.bar.width <= left), text .. ' must stay clear of its bar')
      return row, left
    end
  end
end
VIEWS[1].rowan.sustainability_pm = 740
time(1, 1); select_place('rowan', 'Rowan')
food_value('0.74')
VIEWS[2].rowan.prices = goods
VIEWS[2].rowan.sustainability_pm = 20000
time(2, 2)
food_value('20.00')
VIEWS[3] = {rowan = VIEWS[2].rowan}
VIEWS[3].rowan.sustainability_pm = 100000
time(3, 3)
local food_index, food_left = food_value('100.00')
local fx = list_object.origin_x + list_object.x + (food_left + 4) * ui.P
local fy = list_object.origin_y + list_object.y - list_object.s + (food_index - 1) * require('lib.list').ROW + 6 * ui.P
note('food_row_key ' .. list_object.row_keys[food_index])
note(string.format('food_val_pt %g %g', fx, fy))
loc.set_graph_handler(nil)
"],
        200,
        800,
        2,
    );
    rig.opened();
    let row_key = pnote(&rig, "food_row_key ")
        .strip_prefix("food_row_key ")
        .unwrap()
        .to_owned();
    let (fx, fy) = ppoint(&rig, "food_val_pt");
    assert_eq!(
        rig.key_at(fx, fy).as_deref(),
        Some(row_key.as_str()),
        "large food score text must hit the row rather than an overlapping hotspot"
    );
}

/// The icon after a Location-tab figure, whose row's full-width region once covered it (CK-639).
#[test]
fn a_real_press_on_a_location_graph_icon_opens_its_graph() {
    let mut rig = graph_shortcut_rig(&[
        r"
time(1, 1); select_place('rowan', 'Rowan')
for index, item in ipairs(list_object.items) do
  if type(item) == 'table' and item.hotspots ~= nil then
    note_shortcut('icon', list_object.lines[index].hot[1].key)
    break
  end
end
",
        "note_graphs('graphs')",
    ]);
    rig.opened();
    assert_graph_shortcut_opens(&mut rig, "icon", "rowan:people");
}

/// The time bar's graph button (CK-639) opens the place the location panel shows, or the picker when there is none to draw (CK-651).
#[test]
fn a_real_press_on_the_time_bar_graph_button_opens_the_selected_place_or_the_picker() {
    let mut rig = graph_shortcut_rig(&[
        r"
place_data[#place_data + 1] = {id = 'ruin', name = 'Ruin', kind = 'fort', size = 1, state = 'abandoned'}
VIEWS[1].ruin = setmetatable({state = 'abandoned', kind = 'fort'}, {__index = VIEWS[1].nobody})
time(1, 1)
note_shortcut('bar', time_bar_graph_button.key)
",
        "note_graphs('graphs'); clear_graphs(); select_place('rowan', 'Rowan')",
        "note_graphs('graphs')",
        // The open windows keep their place when another is selected, on whichever tab the panel is.
        "note_graphs('graphs'); select_place('fada', 'Cluain'); tabs_object:select('buildings')",
        // The character screen covers the panel, which still shows its place.
        r"
note_graphs('graphs'); clear_graphs(); require('lib.go_to').to('character', 1, 1)
expect_that(screen_object:is_open() and not window_objects['Rowan'].closed, 'the screen is over the open panel')
",
        "note_graphs('graphs'); clear_graphs(); window_objects['Rowan']:close()",
        "note_graphs('graphs'); clear_graphs(); select_place('ruin', 'Ruin')",
        "note_graphs('graphs')",
    ]);
    rig.opened();
    for expected in [
        "picker",
        "rowan:people",
        "rowan:people,rowan:people",
        "rowan:people,rowan:people,fada:people",
        "fada:people",
        "picker",
        "picker",
    ] {
        assert_graph_shortcut_opens(&mut rig, "bar", expected);
    }
}

/// A press on a time-bar button just before the date's width changes, released just after with the mouse still, is a click (CK-650).
#[test]
fn a_press_held_across_a_date_change_still_clicks_the_time_bar_buttons() {
    let prelude = format!(
        "{PANEL_BARS}{}",
        r"
game.events = function() return {} end
game.history_subjects = function() return {revision = 1, tags = {'global'}, places = {global = {}}, goods = {}, pops = {}} end
game.history_graph = function() end
game.history_take = function() return {} end
do
  local button = require('lib.button')
  local real_button = button.new
  bar_buttons = {}
  button.new = function(spec)
    local made = real_button(spec)
    if spec.kind == 'time_bar' and spec.tooltip ~= nil then bar_buttons[spec.tooltip] = made end
    return made
  end
  local events = require('lib.event_log')
  local real_log = events.new
  events.new = function(spec)
    the_event_log = real_log(spec)
    return the_event_log
  end
end
function date(month, day, hour)
  callbacks.time({year = 768, month = month, day = day, hour = hour, paused = false, speed = 1, economy_revision = 1, events_revision = 1, world = 0})
end
function note_state(name)
  note(string.format('%s pressed=%s log=%s graphs=%d', name, tostring(bar_buttons[SHORTCUT].pressed),
    tostring(the_event_log:is_open()), #require('lib.graph_window').windows()))
end
"
    );
    let released = ["graphs", "event log"].map(|shortcut| {
        let mut rig = rig_with_prelude_at(
            &format!("{prelude}\nSHORTCUT = '{shortcut}'\n"),
            &[
                r"
date(6, 30, 23)
note('bar_key ' .. bar_buttons[SHORTCUT].key)
note(string.format('bar_pt %g %g', hit_centre(bar_buttons[SHORTCUT].key)))
",
                "note_state('held'); date(7, 1, 0)",
                "note_state('after')",
            ],
            1800,
            900,
            2,
        );
        rig.opened();
        let (x, y) = ppoint(&rig, "bar_pt");
        assert_eq!(
            rig.key_at(x, y).as_deref(),
            pnote(&rig, "bar_key ").strip_prefix("bar_key "),
            "the {shortcut} button is on top where it is drawn"
        );
        rig.feed(&[PointerEvent::Down(points(x, y))]);
        rig.deliver_fixture_frame_at(1800, 900, 2);
        rig.opened();
        assert_eq!(
            pnote(&rig, "held "),
            "held pressed=true log=false graphs=0",
            "the press on {shortcut} is held when the date changes"
        );
        rig.feed(&[PointerEvent::Up(points(x, y))]);
        rig.deliver_fixture_frame_at(1800, 900, 2);
        rig.opened();
        pnote(&rig, "after ")
    });
    assert_eq!(
        released,
        [
            "after pressed=false log=false graphs=1",
            "after pressed=false log=true graphs=0",
        ],
        "the graph picker and then the event log open"
    );
}

/// A rig whose graph windows open without a history. `note_shortcut` tells a step's shortcut, `note_graphs` the windows open.
fn graph_shortcut_rig(steps: &[&str]) -> Rig {
    let prelude = format!(
        "{CHARACTERS}\n{PANEL_BARS}{}",
        r"
game.history_subjects = function() return {revision = 1, tags = {'global'}, places = {global = {}}, goods = {}, pops = {}} end
game.history_graph = function() end
game.history_take = function() return {} end
do
  local button = require('lib.button')
  local real_new = button.new
  button.new = function(spec)
    local made = real_new(spec)
    if spec.tooltip == 'graphs' then time_bar_graph_button = made end
    return made
  end
end
function note_graphs(name)
  local shown = {}
  for _, one in ipairs(require('lib.graph_window').windows()) do
    shown[#shown + 1] = one.subject ~= nil and one.subject.id .. ':' .. one.graph or 'picker'
  end
  note(name .. ' ' .. table.concat(shown, ','))
end
function clear_graphs() require('lib.graph_window').close_all() end
function note_shortcut(name, key)
  note(name .. '_key ' .. key)
  note(string.format('%s_pt %g %g', name, hit_centre(key)))
end
"
    );
    rig_with_prelude_at(&prelude, steps, 1800, 900, 2)
}

/// Presses the shortcut `name` through the published hit regions, as a mouse does, runs the next step and checks the graph windows it noted.
fn assert_graph_shortcut_opens(rig: &mut Rig, name: &str, expected: &str) {
    let at = ppoint(rig, &format!("{name}_pt"));
    let key = pnote(rig, &format!("{name}_key "));
    assert_eq!(
        rig.key_at(at.0, at.1).as_deref(),
        key.strip_prefix(&format!("{name}_key ")),
        "the {name} graph shortcut is on top where it is drawn"
    );
    pclick_at(rig, at);
    rig.opened();
    assert_eq!(pnote(rig, "graphs "), format!("graphs {expected}"));
}
