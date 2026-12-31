//! Column layout, legend thresholds, live revisions, picker persistence, load resets, and placement.

use super::*;

#[test]
fn the_longest_range_at_the_least_window_draws_both_series_in_every_column() {
    // Review 1: 93 century columns of births and deaths in the 166-pixel plot of the least window are mixed one- and two-pixel cells; a
    // cell narrower than its series draws them over each other, the tallest first, so no positive value is lost.
    ok(r"
run(function()
  local spec = {width = 201, height = 150, dim = '#dim', track = '#track', scale = 1,
    colour_of = function(index) return '#c' .. index end, name_of = function(key) return key end}
  local plot_w = chart.plot_width(201)
  assert(plot_w == 166, 'the least window plot: ' .. plot_w)
  local columns = {}
  for index = 1, 93 do
    columns[index] = {from = {year = 700 + index, month = 1}, to = {year = 700 + index, month = 12}, months = 12, record = true,
      values = {10.0 + index % 7, 20.0 + index % 5}, counts = {3, 4}, people = 400.0}
  end
  local layout = chart.layout({step = 'century', stacked = false, rate = true, series = {'births', 'deaths'}, columns = columns}, spec)
  local widths = {}
  for index, column in ipairs(layout.columns) do widths[column.w] = true end
  assert(widths[1] and widths[2], 'mixed one and two pixel cells')
  for index, column in ipairs(layout.columns) do
    local seen = {}
    for _, rect in ipairs(layout.rects) do
      if (rect.colour == '#c1' or rect.colour == '#c2') and rect.x >= column.x and rect.x < column.x + column.w then seen[rect.colour] = true end
    end
    assert(seen['#c1'] and seen['#c2'], 'both series drawn in column ' .. index)
  end
end)
");
}

#[test]
fn a_live_revision_refreshes_a_pop_windows_title_and_place() {
    ok(r"
run(function()
  graph.refresh{history_revision = 5, world = 0}
  local one = graph.open{subject = {kind = 'pop', id = '0000000000000001'}, graph = 'people'}
  assert(one.window.title == 'peasant (pagan) at Cong · people', one.window.title)
  -- The same pop id now sits at Armagh with nothing to tell it from others at its type.
  game.history_subjects = function()
    return {revision = 2, tags = {'global'}, places = {global = {'cong', 'armagh'}}, goods = {}, pops = {
      armagh = {{id = '0000000000000001', kind = 'peasant', culture = 'irish', religion = 'pagan', adds = 'none', ordinal = 0}}}}
  end
  local before = #requests
  graph.refresh{history_revision = 6, world = 0}
  assert(one.window.title == 'peasant at Armagh · people', one.window.title)
  assert(one.pick.kind == 'place' and one.pick.id == 'armagh', 'the picker follows the pop to its place')
  assert(#requests == before + 1 and requests[#requests].subject.id == '0000000000000001', 'still the same id')
end)
");
}

#[test]
fn a_closed_graph_window_lets_go_of_its_instance_and_answer() {
    ok(r"
run(function()
  graph.refresh{history_revision = 5, world = 0}
  local weak = setmetatable({}, {__mode = 'v'})
  for round = 1, 3 do
    local one = graph.open{subject = {kind = 'place', id = 'cong'}, graph = 'people'}
    assert(one:receive(answer(requests[#requests], 5, one:budget(), 36)), 'an answer is held')
    weak[round] = one
    weak[round + 10] = one.answer
    one.window:close()
    one = nil
  end
  assert(#graph.windows() == 0, 'the windows are forgotten')
  collectgarbage()
  collectgarbage()
  for key, value in pairs(weak) do error('still reachable after close: ' .. key) end
end)
");
}

#[test]
fn each_column_collapses_and_shows_on_its_own_with_its_own_strip_and_width() {
    // Review 1: any column's `<` hides that column only, leaves a 13 UI pixel strip with a `>` that shows only it, and the window narrows or
    // widens by that column's width less its strip.
    ok(r"
run(function()
  graph.refresh{history_revision = 5, world = 0}
  local one = graph.open{columns = true}
  assert(#one.lists == 3 and one:chart_x() == 70 + 86 + 112 + 3 + 1, 'all shown: ' .. one:chart_x())
  local w = one.window:size()
  one:set_column(1, false)
  assert(#one.lists == 2 and one.shown[1] == false and one.shown[2] and one.shown[3], 'tags only is hidden')
  assert(w - one.window:size() == (70 - 13) * P, 'narrowed by the column less its strip')
  assert(one:chart_x() == 14 + 87 + 113 + 1, 'a strip in place of the column: ' .. one:chart_x())
  one:set_column(3, false)
  assert(#one.lists == 1 and one.shown[2], 'places stays')
  assert(w - one.window:size() == (70 - 13 + 112 - 13) * P)
  -- A strip's button shows only its own column again.
  one:set_column(1, true)
  assert(#one.lists == 2 and one.shown[1] and one.shown[2] and not one.shown[3])
  assert(w - one.window:size() == (112 - 13) * P, 'widened by the tags column less its strip')
  one:set_columns(false)
  assert(#one.lists == 0 and one:chart_x() == 3 * 14 + 1)
  assert(one.window:size() == w - graph.ALL_EXTRA * P)
  local keep = 0
  for _, entry in ipairs(one.buttons) do keep = keep + 1 end
  assert(keep == 3 + 4 + 4, 'three strips, four form/export buttons and four range buttons: ' .. keep)
end)
");
}

#[test]
fn equal_rates_stay_side_by_side_and_visible_as_the_window_crosses_the_legend_threshold() {
    // Review 2: births and deaths are two series in a column, so the budget and the legend rule leave a pixel for each: where the legend would
    // leave a plot too narrow for the longest history's columns at two pixels each, the legend goes and the plot widens.
    ok(r"
run(function()
  local spec = {height = 150, dim = '#dim', track = '#track', scale = 1,
    colour_of = function(index) return '#c' .. index end, name_of = function(key) return key end}
  assert(chart.least_plot(1) == 160 and chart.least_plot(2) == 186, 'room for both series of every century')
  for _, width in ipairs({201, 273, 300, 330, 400, 500}) do
    local per = 2
    local budget = chart.budget(width, per)
    local columns = {}
    local count = math.min(93, budget)
    for index = 1, count do
      columns[index] = {from = {year = 700 + index, month = 1}, to = {year = 700 + index, month = 12}, months = 12, record = true,
        values = {12.0, 12.0}, counts = {3, 3}, people = 400.0}
    end
    spec.width = width
    local layout = chart.layout({step = 'century', stacked = false, rate = true, series = {'births', 'deaths'}, columns = columns}, spec)
    if width >= 273 then assert(count == 93, 'the longest history fits at ' .. width .. ': ' .. budget) end
    if width >= 201 and width < 273 then assert(count < 93 or width == 201, 'a narrower window keeps within its pixels') end
    for index, column in ipairs(layout.columns) do
      local births, deaths
      for _, rect in ipairs(layout.rects) do
        if rect.x >= column.x and rect.x < column.x + column.w then
          if rect.colour == '#c1' then births = rect elseif rect.colour == '#c2' then deaths = rect end
        end
      end
      assert(births ~= nil and deaths ~= nil, 'both rates drawn at ' .. width .. ' column ' .. index)
      assert(births.x + births.w <= deaths.x or deaths.x + deaths.w <= births.x, 'side by side, never over each other: ' .. width .. ' column ' .. index)
    end
  end
  -- The legend goes only when the plot would otherwise be too narrow (rule 39).
  local _, wide = chart.plot_width(500, 2)
  local _, edge = chart.plot_width(273, 2)
  assert(wide and not edge, 'a wide window keeps its legend, the 273 pixel chart area of a 322 pixel window gives it up')
  -- The least window (three strips) still has room for both series of 93 centuries.
  assert(chart.budget(300 - 6 - 3 * 14 - 1, 2) >= 93, 'least window: ' .. chart.budget(300 - 6 - 3 * 14 - 1, 2))
end)
");
}

#[test]
fn a_monthly_refresh_keeps_a_picker_choice_the_player_made_and_follows_only_before_it() {
    ok(r"
run(function()
  graph.refresh{history_revision = 5, world = 0}
  local one = graph.open{subject = {kind = 'pop', id = '0000000000000001'}, graph = 'people'}
  one:set_columns(true)
  assert(one.pick.id == 'cong', 'the picker starts at the displayed pop')
  one:choose_place({id = 'armagh', name = 'Armagh'})
  graph.refresh{history_revision = 6, world = 0}
  assert(one.pick.kind == 'place' and one.pick.id == 'armagh', 'a choice made by the player survives a monthly refresh')
  assert(one.subject.id == '0000000000000001', 'the displayed graph is still the same id')
  -- A tag choice survives too.
  one:choose_tag('global')
  graph.refresh{history_revision = 7, world = 0}
  assert(one.pick.kind == 'global' and one.tag == 'global')
end)
");
}

#[test]
fn a_pop_absent_from_the_latest_month_keeps_the_label_and_place_of_its_own_latest_record() {
    ok(r"
run(function()
  graph.refresh{history_revision = 5, world = 0}
  -- Pop 9 is in no place of the latest month's subjects.
  local one = graph.open{subject = {kind = 'pop', id = '0000000000000009'}, graph = 'people'}
  assert(one.window.title == 'pop · people', 'unknown until its record arrives: ' .. one.window.title)
  local reply = answer(requests[1], 5, one:budget())
  reply.pop = {kind = 'peasant', culture = 'irish', religion = 'christian', place = 'armagh'}
  assert(one:receive(reply))
  assert(one.window.title == 'peasant at Armagh · people', one.window.title)
  graph.refresh{history_revision = 6, world = 0}
  assert(one.window.title == 'peasant at Armagh · people', 'a refresh does not lose it: ' .. one.window.title)
  assert(one.pick.id == 'armagh', 'the picker follows the pop to the place of its own record')
end)
");
}

#[test]
fn a_pops_title_from_its_own_latest_record_keeps_what_its_label_adds_and_its_number() {
    ok(r"
run(function()
  graph.refresh{history_revision = 5, world = 0}
  -- Pop 9 is in no place of the latest month's subjects; its own latest record says what told it from the others at its place.
  local one = graph.open{subject = {kind = 'pop', id = '0000000000000009'}, graph = 'people'}
  local reply = answer(requests[1], 5, one:budget())
  reply.pop = {kind = 'peasant', culture = 'irish', religion = 'pagan', place = 'cong', adds = 'religion', ordinal = 0}
  assert(one:receive(reply))
  assert(one.window.title == 'peasant (pagan) at Cong · people', one.window.title)
  -- Two pops alike in everything but their number: the number stays in the title, as in the picker.
  local two = graph.open{subject = {kind = 'pop', id = '0000000000000008'}, graph = 'people'}
  local second = answer(requests[#requests], 5, two:budget())
  second.pop = {kind = 'peasant', culture = 'irish', religion = 'pagan', place = 'cong', adds = 'both', ordinal = 2}
  assert(two:receive(second))
  local expected = graph.pop_label{kind = 'peasant', culture = 'irish', religion = 'pagan', adds = 'both', ordinal = 2} .. ' at Cong · people'
  assert(two.window.title == expected, two.window.title)
  assert(expected:find('#2', 1, true), 'the ordinal is in the title: ' .. expected)
  graph.refresh{history_revision = 6, world = 0}
  assert(two.window.title == expected, 'a refresh does not lose it: ' .. two.window.title)
end)
");
}

#[test]
fn a_load_forgets_the_pop_the_old_history_named_and_resolves_the_id_in_the_new_one() {
    ok(r"
run(function()
  graph.refresh{history_revision = 5, world = 0}
  local one = graph.open{subject = {kind = 'pop', id = '0000000000000009'}, graph = 'people'}
  local reply = answer(requests[1], 5, one:budget())
  reply.pop = {kind = 'peasant', culture = 'irish', religion = 'pagan', place = 'armagh', adds = 'none', ordinal = 0}
  assert(one:receive(reply))
  assert(one.window.title == 'peasant at Armagh · people', one.window.title)
  graph.refresh{history_revision = 6, world = 0}
  assert(one.pick.kind == 'place' and one.pick.id == 'armagh', 'the picker follows the pop to the place of its own record')
  -- Another save is loaded: its history has no record of that id. The new revision answers with a message and no pop.
  graph.refresh{history_revision = 1, world = 1}
  assert(one.known_pop == nil, 'the old world pop is not kept')
  assert(one.window.title == 'pop · people', 'nothing of the old world in the title: ' .. one.window.title)
  assert(one.pick.kind == 'global' and one.pick.id == 'global', 'the picker is no longer at the old world place')
  local empty = answer(requests[#requests], 1, one:budget())
  empty.columns = {}
  empty.message = 'no records until the first month ends'
  assert(one:receive(empty))
  assert(one.window.title == 'pop · people', one.window.title)
  -- A new world that does record the pop names it from its own record.
  graph.refresh{history_revision = 2, world = 2}
  local named = answer(requests[#requests], 2, one:budget())
  named.pop = {kind = 'clergy', culture = 'irish', religion = 'christian', place = 'cong', adds = 'none', ordinal = 0}
  assert(one:receive(named))
  assert(one.window.title == 'clergy at Cong · people', one.window.title)
end)
");
}

/// CK-651: what the time bar's graph button opens for a selected place.
#[test]
fn a_place_opened_with_the_columns_marks_it_and_its_people_and_asks_once() {
    ok(r"
run(function()
  graph.refresh{history_revision = 5, world = 0}
  local spec = {columns = true, subject = {kind = 'place', id = 'cong'}, graph = 'people'}
  local one = graph.open(spec)
  assert(one.window.title == 'Cong · people', one.window.title)
  assert(#requests == 1 and requests[1].graph == 'people' and requests[1].subject.id == 'cong', 'requests: ' .. #requests)
  assert(#one.lists == 3, 'three columns')
  -- Armagh sorts before Cong, under `global`.
  assert(one.lists[1].selected_row == 1 and one.lists[2].selected_row == 3 and one.lists[3].selected_row == 1, 'the place and people are marked')
  -- A letter with a fada sorts as the plain one.
  game.places = function() return {{id = 'cong', name = 'Cong'}, {id = 'ath', name = 'Áth Eine'}, {id = 'armagh', name = 'Armagh'},
    {id = 'birr', name = 'birr'}} end
  local subjects = game.history_subjects()
  subjects.places.global = {'cong', 'ath', 'armagh', 'birr'}
  game.history_subjects = function() return subjects end
  graph.refresh{history_revision = 6, world = 0}
  local names = {}
  for _, row in ipairs(one:place_rows()) do names[#names + 1] = row.name end
  assert(table.concat(names, ',') == 'Armagh,Áth Eine,birr,Cong', table.concat(names, ','))
end)
");
}

/// CK-651: each click opens the same graph again, in front and where no graph window is. With the columns the window nearly fills this view's
/// width, so the steps to the right stop at the edge after one while those down go on to the bottom.
#[test]
fn the_same_place_opened_again_and_again_never_covers_an_open_window_exactly_while_a_place_is_free()
{
    ok(r"
run(function()
  graph.refresh{history_revision = 5, world = 0}
  local places, taken
  local function open_many(count)
    graph.close_all()
    places, taken = {}, 0
    local seen = {}
    for index = 1, count do
      local one = graph.open{columns = true, subject = {kind = 'place', id = 'cong'}, graph = 'people'}
      local x, y = one.window:position()
      local w, h = one.window:size()
      assert(#graph.windows() == index and windows.top() == one.window, 'a new window in front')
      assert(x >= 0 and y >= 0 and x + w <= view.width and y + h <= view.height, 'inside the view')
      places[index] = string.format('%g,%g', x, y)
      if seen[places[index]] then taken = taken + 1 end
      seen[places[index]] = true
    end
  end
  open_many(40)
  assert(table.concat(places, ' ', 1, 3) == '12,200 22,232 22,264', 'each a step down: ' .. table.concat(places, ' '))
  -- The eighth is in the corner; the next goes beside the first.
  assert(places[8] == '22,400' and places[9] == '0,200' and places[10] == '0,232', table.concat(places, ' '))
  assert(taken == 0, 'every window has a place of its own: ' .. table.concat(places, ' '))
  -- A view as low as the least window has the twelve places from 0 to 22 across, and the next window can only cover one.
  view.height = 120 * P
  open_many(12)
  assert(taken == 0, table.concat(places, ' '))
  open_many(13)
  assert(taken == 1 and places[13] == '22,0', table.concat(places, ' '))
end)
");
}

/// CK-651: before the first month both windows say why they are empty, and both follow when it arrives.
#[test]
fn before_the_first_month_a_place_and_the_picker_say_so_and_fill_in_when_it_is_recorded() {
    ok(r"
run(function()
  local sentence = 'no records until the first month ends'
  local draw = require('lib.draw')
  local real_text, drawn = draw.text, {}
  draw.text = function(view, group, x, y, content, ...)
    drawn[#drawn + 1] = content
    return real_text(view, group, x, y, content, ...)
  end
  local function says(one, content)
    drawn = {}
    one:build()
    for _, line in ipairs(drawn) do if line == content then return true end end
    return false
  end
  local recorded = game.history_subjects
  game.history_subjects = function()
    return {revision = 5, tags = {'global'}, places = {global = {}}, goods = {}, pops = {}, message = sentence}
  end
  graph.refresh{history_revision = 5, world = 0}
  local place = graph.open{columns = true, subject = {kind = 'place', id = 'cong'}, graph = 'people'}
  local picker = graph.open{columns = true}
  local empty = answer(requests[1], 5, place:budget())
  empty.step, empty.columns, empty.message = nil, nil, sentence
  assert(place:receive(empty))
  assert(place.window.title == 'Cong · people' and says(place, sentence), 'the place says why it is empty')
  assert(place.lists[2].selected_row == nil and place.lists[3].selected_row == 1, 'only global is listed')
  assert(says(picker, sentence) and not says(picker, 'choose a place and a graph'), 'so does the picker')
  -- The first month is recorded.
  game.history_subjects = recorded
  graph.refresh{history_revision = 6, world = 0}
  assert(place:receive(answer(requests[#requests], 6, place:budget())))
  assert(not says(place, sentence) and #place.layout.rects > 0, 'the graph is drawn')
  assert(place.lists[2].selected_row == 3 and place.lists[3].selected_row == 1, 'its place is marked')
  assert(says(picker, 'choose a place and a graph') and not says(picker, sentence), 'the picker asks for a choice')
end)
");
}
