//! Shared tooltip definitions, glossary explanations, look rows and colour tests.

use super::*;

#[test]
fn shared_tooltip_definitions_and_glossary_lua_extensions_return_their_contract_values() {
    let mut readout = Readout::script_with_glossary(
        r#"
local tooltip = require("lib.tooltip")
local definition = function(args) return {"population " .. args.place} end
tooltip.define("population", definition)
assert(tooltip.content("population", {place = "p1"})[1] == "population p1")
local duplicate, duplicate_error = pcall(tooltip.define, "population", definition)
assert(not duplicate and duplicate_error:find("population", 1, true))
local missing, missing_error = pcall(tooltip.content, "missing", {})
assert(not missing and missing_error:find("missing", 1, true))
local entry = glossary.entry("population")
assert(entry.key == "population" and entry.title == "Population" and entry.text == "See {pop|pops}")
assert(table.concat(glossary.keys(), ",") == "pop,population")
frame.on_update(function() end)
"#,
        "[term.pop]\ntitle = \"Pop\"\ntext = \"People\"\n[term.population]\ntitle = \"Population\"\ntext = \"See {pop|pops}\"\n",
    );
    readout.update(800, 600, None);
    assert!(
        readout.entries().is_empty(),
        "the Lua contract assertions ran without drawing UI"
    );
}

const LOCATION_TOOLTIP_CLASSES: &str = r#"
local classes = require("lib.classes")
local function pop(kind, culture, religion, workers, dependents)
  return {kind = kind, culture = culture, religion = religion, workers = workers, dependents = dependents}
end
local goods = {"oats", "barley", "peas_beans", "vegetables", "apples", "cow_milk", "beef", "pork", "mutton", "white_fish", "bird_game", "ale", "mead"}
local produced, used = {}, {}
for index, good in ipairs(goods) do
  produced[index] = {good = good, units = index,
    value_milli = index == 1 and 1500000 or index == 2 and 1500000 or index == 3 and 1209500 or 0}
  used[index] = {good = good, units = index, value_milli = index == 1 and 2000000 or index == 2 and 1980000 or 0}
end
local fixture = {
  id = "clonmacnoise", workers = 272, dependents = 140,
  pops = {pop("peasant", "mumu", "christianity", 200, 100), pop("labourer", "laigin", "christianity", 72, 40)},
  land = {usable = {pasture = 32, forest = 12, scrub = 6},
    land = {pasture = 32, forest = 12, scrub = 6, bog = 16, mountain = 10}, sea = 8},
  last_month = {closed = true, produced = produced, used_by_pops = used, lost = {}},
}
local population = {
  id = "kinds", workers = 188, dependents = 224,
  pops = {pop("clergy", "mumu", "christianity", 20, 20), pop("labourer", "mumu", "christianity", 60, 0),
    pop("peasant", "mumu", "christianity", 200, 112)},
  land = fixture.land, last_month = fixture.last_month,
}
local ties = {
  id = "ties", workers = 206, dependents = 206,
  pops = {pop("peasant", "mumu", "christianity", 103, 103), pop("labourer", "laigin", "christianity", 103, 103)},
  land = fixture.land, last_month = fixture.last_month,
}
local equal_kinds = {
  id = "equal_kinds", workers = 20, dependents = 0,
  pops = {pop("clergy", "mumu", "christianity", 10, 0), pop("labourer", "mumu", "christianity", 10, 0)},
  land = fixture.land, last_month = fixture.last_month,
}
local empty = {id = "empty", workers = 0, dependents = 0, pops = {}, land = {usable = {}, land = {}, sea = 0},
  last_month = {closed = false, produced = {}, used_by_pops = {}, lost = {}}}
local closed_empty = {id = "closed_empty", workers = 0, dependents = 0, pops = {}, land = empty.land,
  last_month = {closed = true, produced = {}, used_by_pops = {}, lost = {}}}
local breakdown = {
  id = "breakdown", workers = 120, dependents = 80, food_days = 6,
  storage_used_l = 200, storage_capacity_l = 500, pop_storage_used_l = 170, pop_storage_capacity_l = 350, overflow_lost = 52,
  land = {usable = {pasture = 4}, land = {pasture = 4, bog = 2}, sea = 1},
  last_month = {closed = true, produced = {}, used_by_pops = {}, lost = {
    {good = "cow_milk", units = 12}, {good = "oats", units = 40},
  }},
  footprint_m2 = 100, prepared_m2 = 400, max_buildable_m2 = 300,
  development_pm = 1000, farmland_quality_pm = 500, field_room = 8,
  basic_housing_capacity = 300, basic_housing_occupants = 260,
  makeshift_housing_capacity = 60, makeshift_housing_occupants = 40, crowding_pm = 750,
  prices = {},
  pops = {
    {kind = "peasant", culture = "mumu", religion = "christianity", workers = 60, dependents = 40,
      employed = 60, unemployed = 0, jobs = {{building = "farm", job = "peasant_labour", workers = 60}}, food_days = 2, food = {
        {good = "oats", units = 300, unit = "bushel", share_pm = 658},
        {good = "barley", units = 100, unit = "bushel", share_pm = 341},
        {good = "white_fish", units = 2, unit = "pound dried", share_pm = 1},
      }, necessities = 0, niceties = 0, luxuries = 0,
      satisfaction = 0, births = 0, deaths = 0, basic_housing = 80, makeshift_housing = 20, crowding_pm = 750},
    {kind = "labourer", culture = "laigin", religion = "christianity", workers = 60, dependents = 40,
      employed = 60, unemployed = 0, food_days = 5, food = {}, necessities = 0, niceties = 0, luxuries = 0,
      satisfaction = 0, births = 3, deaths = 1, basic_housing = 0, makeshift_housing = 0, crowding_pm = 750},
  },
  buildings = {
    {kind = "farm", has_methods = true, store_used_l = 20, store_capacity_l = 100, filled = 7, open = 2, wage = 3200,
      offers = {{id = "steward", offer_milli = 4200}, {id = "field_hands", offer_milli = 3200}},
      jobs = {{id = "steward", filled = 1, places = 1}, {id = "field_hands", filled = 6, places = 8}},
      wages = {{month = 5, year = 769, wage_milli = 3200, paid = 18}, {month = 4, wage_milli = 2900},
        {month = 3, year = 769, wage_milli = 2900, paid = 10}, {month = 2, year = 769, wage_milli = 2900, paid = 10},
        {month = 1, year = 769, wage_milli = 2900, paid = 10}, {month = 12, year = 768, wage_milli = 2900, paid = 10},
        {month = 11, year = 768, wage_milli = 2900, paid = 10}, {month = 10, year = 768, wage_milli = 2900, paid = 10},
        {month = 9, year = 768, wage_milli = 2900, paid = 10}, {month = 8, year = 768, wage_milli = 2900, paid = 10},
        {month = 7, year = 768, wage_milli = 2900, paid = 10}, {month = 6, year = 768, wage_milli = 2900, paid = 10}},
      herds = {{species = "cattle", head = 70, maximum = 96, condition = 900, fed_pm = 800, common_pm = 100, stored_pm = 300}, {species = "pigs", head = 51, maximum = 64},
        {species = "sheep", head = 40, maximum = 56, condition = 500, fed_pm = 650, common_pm = 150, milk_pm = 500,
          births_pm = 250, meat_pm = 750, tallow_pm = 500, starved = 2, healthy_price_milli = 2400000, price_milli = 1800000},
        {species = "horses", head = 0, maximum = 4, condition = 1000, fed_pm = 1000, milk_pm = 1000,
          births_pm = 1000, meat_pm = 1000, tallow_pm = 1000, starved = 3}}},
    {kind = "brewery", store_used_l = 10, store_capacity_l = 50, open_feed = {{good = "straw", grams = 12540}}},
    {kind = "storehouse", has_methods = false, store_used_l = 0, store_capacity_l = 0, wage = 3200, wages = {{month = 5, year = 769, wage_milli = 3200, paid = 18}}},
  },
}
game.places = function() return {
  {id = "clonmacnoise", name = "Cluain Mhic Nóis"}, {id = "kinds", name = "Kinds"},
  {id = "ties", name = "Ties"}, {id = "equal_kinds", name = "Equal Kinds"},
  {id = "empty", name = "Empty"}, {id = "closed_empty", name = "Closed Empty"}, {id = "breakdown", name = "Breakdown"},
} end
game.place = function(id, revision)
  assert(revision == 7)
  return ({clonmacnoise = fixture, kinds = population, ties = ties, equal_kinds = equal_kinds,
    empty = empty, closed_empty = closed_empty, breakdown = breakdown})[id]
end
classes.set_revision(7)
local tooltip = require("lib.tooltip")
local function line_text(line)
  if type(line) == "string" then return line end
  local chunks = {}
  for _, span in ipairs(line) do chunks[#chunks + 1] = type(span) == "string" and span or span.text end
  return table.concat(chunks)
end
local function texts(content)
  local out = {}
  for index, line in ipairs(content) do out[index] = line_text(line) end
  return out
end
local function has_span(line, wanted, field, value)
  for _, span in ipairs(line) do
    if type(span) == "table" and span.text == wanted and span[field] == value then return true end
  end
  return false
end
local place = tooltip.content("location", {place = "clonmacnoise"})
assert(place.title == "Cluain Mhic Nóis")
local place_lines = texts(place)
assert(table.concat(place_lines, "\n") == table.concat({
  "population 412", "culture Mumu 72%", "religion Christianity 100%", "usable land 12.5 km²",
  "produced last month 4210", "consumed last month 3980",
}, "\n"), table.concat(place_lines, "\n"))
assert(has_span(place[1], "412", "class", "population"))
assert(place[1][3].args.place == "clonmacnoise")
assert(has_span(place[2], "Mumu", "term", "mumu"))
assert(has_span(place[2], "72%", "class", "cultures"))
assert(has_span(place[3], "100%", "class", "religions"))
assert(has_span(place[4], "12.5", "class", "land"))
assert(has_span(place[5], "4210", "class", "produced"))
assert(has_span(place[6], "3980", "class", "consumed"))
assert(not table.concat(place_lines, " "):find("county", 1, true))
assert(not table.concat(place_lines, " "):find("region", 1, true))

local populations = texts(tooltip.content("population", {place = "kinds"}))
assert(table.concat(populations, "\n") == "peasants 312\nlabourers 60\nclergy 40\nworkers 188, dependents 224")
assert(table.concat(texts(tooltip.content("population", {place = "equal_kinds"})), "\n") ==
  "clergy 10\nlabourers 10\nworkers 20, dependents 0")
local tied_place = tooltip.content("location", {place = "ties"})
assert(tied_place.title == "Ties" and line_text(tied_place[2]) == "culture Laigin 50%")
assert(has_span(tied_place[2], "Laigin", "term", "laigin"))
assert(table.concat(texts(tooltip.content("cultures", {place = "ties"})), "\n") ==
  "Laigin 206 (50%)\nMumu 206 (50%)")
local culture_lines = texts(tooltip.content("cultures", {place = "clonmacnoise"}))
assert(table.concat(culture_lines, "\n") == "Mumu 300 (72%)\nLaigin 112 (27%)")
local religion_lines = texts(tooltip.content("religions", {place = "clonmacnoise"}))
assert(table.concat(religion_lines, "\n") == "Christianity 412 (100%)")
local land_lines = texts(tooltip.content("land", {place = "clonmacnoise"}))
assert(table.concat(land_lines, "\n") == "pasture 8\nforest 3\nscrub 1.5\nnot usable 6.5\nsea 2")
local made = tooltip.content("produced", {place = "clonmacnoise"})
assert(#made == 14 and line_text(made[1]) == "value at local prices:")
assert(line_text(made[2]) == "oats 1500" and line_text(made[3]) == "barley 1500")
assert(line_text(made[4]) == "peas and beans 1210")
assert(line_text(made[14]) == "mead 0")
local eaten = texts(tooltip.content("consumed", {place = "clonmacnoise"}))
assert(eaten[1] == "value at local prices:" and eaten[2] == "oats 2000" and eaten[3] == "barley 1980" and eaten[14] == "mead 0")
local empty_lines = texts(tooltip.content("location", {place = "empty"}))
assert(table.concat(empty_lines, "\n") == "population 0\nusable land 0 km²\nproduced last month -\nconsumed last month -")
local open_place = tooltip.content("location", {place = "empty"})
assert(not has_span(open_place[3], "-", "class", "produced") and not has_span(open_place[4], "-", "class", "consumed"))
local closed_lines = tooltip.content("location", {place = "closed_empty"})
assert(has_span(closed_lines[3], "0", "class", "produced"))
assert(has_span(closed_lines[4], "0", "class", "consumed"))
assert(tooltip.content("location", {place = "not-yet-in-view"}) == nil)

local function joined(class, args)
  return table.concat(texts(tooltip.content(class, args)), "\n")
end
local function expect(label, actual, wanted)
  if actual ~= wanted then error(label .. ": [" .. tostring(actual) .. "]") end
end
expect("pop_size", joined("pop_size", {place = "breakdown", pop = 2}), "workers 60\ndependents 40\nbirths 3, deaths 1")
assert(tooltip.content("pop_size", {place = "breakdown", pop = 9}) == nil, "invalid pop index")
assert(tooltip.content("pop_size", {place = "not_in_view", pop = 1}) == nil, "missing place")
local pop_food_tip = joined("pop_food", {place = "breakdown", pop = 1})
assert(pop_food_tip:find("^No food coverage recorded yet%.\n2%.0 |")
  and pop_food_tip:find("1.0 |", 1, true)
  and pop_food_tip:find("\noats 300 bushels, 65%% of food held\nbarley 100 bushels, 34%% of food held\nwhite_fish 2 pound dried, 0%% of food held$"),
  "pop_food: [" .. pop_food_tip .. "]")
expect("jobs", joined("jobs", {place = "breakdown", pop = 1}), "employed 60\nunemployed 0\nsubsistence farm peasant labour 60")
expect("pop_housing", joined("pop_housing", {place = "breakdown", pop = 1}), "basic 80\nmakeshift 20")
expect("pop_crowding", joined("pop_crowding", {place = "breakdown", pop = 1}), "crowding 75%\nhousing 100")
assert(tooltip.content("pop_food", {place = "breakdown", pop = 9}) == nil, "missing pop food target")
assert(tooltip.content("jobs", {place = "not_in_view", pop = 1}) == nil, "missing pop jobs target")
assert(tooltip.content("pop_housing", {place = "breakdown", pop = 9}) == nil, "missing pop housing target")
assert(tooltip.content("pop_crowding", {place = "breakdown", pop = 9}) == nil, "missing pop crowding target")
local place_food_tip = joined("place_food", {place = "breakdown"})
assert(place_food_tip:find("^No food coverage recorded yet%.\n2%.0 |")
  and place_food_tip:find("1.0 |", 1, true)
  and place_food_tip:find("Each column is the start of the coming month; %- marks the full need%.$"),
  "place_food: [" .. place_food_tip .. "]")
expect("housing", joined("housing", {place = "breakdown"}), "basic 260 of 300\nmakeshift 40 of 60")
expect("crowding", joined("crowding", {place = "breakdown"}), "people 200\nroom 360\ncrowding 75%")
expect("building_land", joined("building_land", {place = "breakdown"}), "in use 100 m²\nprepared 400 m²\nbuildable 300 m²")
expect("storage", joined("storage", {place = "breakdown"}), "pops 170 / 350 L\nsubsistence farm 20 / 100 L\nbrewery 10 / 50 L")
-- The pops are over their own room while the place as a whole is not.
breakdown.storage_used_l, breakdown.pop_storage_used_l = 390, 360
assert(has_span(tooltip.content("storage", {place = "breakdown"})[1], "360", "over_limit", true), "pops over their own room")
expect("overflow", joined("overflow", {place = "breakdown"}), "oats 40\ncow milk 12")
assert(joined("overflow", {place = "closed_empty"}) == "nothing lost")
expect("staff", joined("staff", {place = "breakdown", building = 1}), "filled 7\nopen 2\nsteward 1 of 1\nfield hands 6 of 8")
expect("store", joined("store", {place = "breakdown", building = 1}), "used 20 L of 100 L")
assert(tooltip.content("staff", {place = "breakdown", building = 9}) == nil, "missing building staff target")
assert(tooltip.content("store", {place = "breakdown", building = 9}) == nil, "missing building store target")
local wage_lines = texts(tooltip.content("wage", {place = "breakdown", building = 1}))
assert(#wage_lines == 2 and wage_lines[1] == "steward: 4.2 per month"
  and wage_lines[2] == "field hands: 3.2 per month", table.concat(wage_lines, "\n"))
local fee_lines = texts(tooltip.content("wage", {place = "breakdown", building = 3}))
assert(#fee_lines == 2 and fee_lines[1] == "May 769: 3.2 per ordinary worker (18 paid)"
  and fee_lines[2] == "average 3.2", table.concat(fee_lines, "\n"))
expect("herd", joined("herd", {place = "breakdown", building = 1, species = "pigs"}), "pigs 51 of 64")
expect("fed herd", joined("herd", {place = "breakdown", building = 1, species = "cattle"}),
  "cattle 70 of 96\ncondition 900 of 1000\ngrazing found 50% of its need\nown ground 40%, common ground 10%\n"
  .. "animal feed from the stores 30%, uncovered 20%")
expect("open feed", joined("store", {place = "breakdown", building = 2}), "used 10 L of 50 L\nopen animal feed: straw 12.5 kg")
expect("weak herd", joined("herd", {place = "breakdown", building = 1, species = "sheep"}),
  "sheep 40 of 56\ncondition 500 of 1000\ngrazing found 65% of its need\nown ground 50%, common ground 15%, uncovered 35%\n"
  .. "gives only milk 50%, births 25%, meat 75%, tallow 50%\neach worth 1800, a healthy one 2400\n2 starved this month")
-- What its own ground alone does not cover is told too.
local sheep = breakdown.buildings[1].herds[3]
sheep.common_pm = nil
local own_ground = joined("herd", {place = "breakdown", building = 1, species = "sheep"})
assert(own_ground:find("\ngrazing found 65% of its need, uncovered 35%\n", 1, true), own_ground)
expect("starved herd", joined("herd", {place = "breakdown", building = 1, species = "horses"}),
  "horses 0 of 4\n3 starved this month")
assert(tooltip.content("herd", {place = "breakdown", building = 1, species = "goats"}) == nil, "missing herd species")
assert(tooltip.content("herd", {place = "breakdown", building = 9, species = "pigs"}) == nil, "missing building")
assert(tooltip.content("herd", {place = "breakdown", building = 1}) == nil, "missing herd species argument")
assert(tooltip.content("wage", {place = "not_in_view", building = 1}) == nil, "missing building wage target")
frame.on_update(function() end)
"#;

#[test]
fn location_tooltip_classes_cover_the_economy_breakdowns_and_ordering_contract() {
    let mut readout = Readout::script(LOCATION_TOOLTIP_CLASSES);
    readout.update(800, 600, None);
    assert!(
        readout.entries().is_empty(),
        "the class assertions execute without drawing UI"
    );
}

#[test]
fn tooltip_explanation_returns_glossary_title_and_wrapped_linked_text_or_nil() {
    let mut readout = Readout::script(
        r#"
local tooltip = require("lib.tooltip")
local date = tooltip.explanation("date")
assert(date.title == "date")
local chunks = {}
local linked = false
for _, line in ipairs(date) do
  for _, span in ipairs(line) do
    chunks[#chunks + 1] = type(span) == "table" and span.text or span
    if type(span) == "table" and span.text == "speed" and span.term == "speed" then linked = true end
  end
end
assert(table.concat(chunks):find("The day and hour in the game.", 1, true))
assert(linked)
assert(tooltip.explanation("nothing") == nil)
frame.on_update(function() end)
"#,
    );
    readout.update(800, 600, None);
    assert!(readout.entries().is_empty());
}

#[test]
fn an_explanation_draws_doubled_braces_outside_markup_as_single_braces() {
    let mut readout = Readout::script_with_glossary(
        r#"
local tooltip = require("lib.tooltip")
local function flat(key)
  local chunks = {}
  for _, line in ipairs(tooltip.explanation(key)) do
    for _, span in ipairs(line) do chunks[#chunks + 1] = type(span) == "table" and span.text or span end
  end
  return table.concat(chunks)
end
assert(flat("braces") == "a {b} c", flat("braces"))
-- Markup keeps working beside both kinds of doubled brace.
assert(flat("mixed") == "{Braces} {x}", flat("mixed"))
frame.on_update(function() end)
"#,
        "[term.braces]\ntitle = \"Braces\"\ntext = \"a {{b}} c\"\n\
         [term.mixed]\ntitle = \"Mixed\"\ntext = \"{{{braces}}} {{x}}\"\n",
    );
    readout.update(800, 600, None);
    assert!(readout.entries().is_empty());
}

#[test]
fn empty_tooltip_content_is_nil_on_open_and_live_refresh() {
    let mut readout = Readout::script(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
local empty = false
pointer.register("empty_target", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("empty_target", {{x = 20, y = 20, width = 80, height = 24}})
tooltip.attach("empty_target", function() return empty and {} or {"visible"} end)
frame.on_update(function(update)
  tooltip.update(update)
  if update.pointer.over == "refresh_empty" then empty = true; tooltip.refresh() end
end)
"#,
    );
    for _ in 0..20 {
        readout.update(
            800,
            600,
            Some(pointer_packet("empty_target", 32.0, Vec::new())),
        );
    }
    assert!(
        readout
            .entries()
            .iter()
            .any(|entry| entry.contains("ui/theme/cut3_tl_fill.png"))
    );
    let before = readout.entries().len();
    readout.update(
        800,
        600,
        Some(pointer_packet("refresh_empty", 32.0, Vec::new())),
    );
    assert!(
        readout.entries()[before..]
            .iter()
            .any(|entry| entry.starts_with("destroy q")),
        "an empty refresh closes the old panel"
    );
    let before_empty = readout.entries().len();
    for _ in 0..20 {
        readout.update(
            800,
            600,
            Some(pointer_packet("empty_target", 32.0, Vec::new())),
        );
    }
    assert!(
        !readout.entries()[before_empty..].iter().any(
            |entry| entry.starts_with("create ") && entry.contains("ui/theme/cut3_tl_fill.png")
        ),
        "empty content behaves like nil"
    );
}

#[test]
fn tooltip_content_without_a_measurable_line_is_nil_on_open_and_refresh() {
    let mut readout = Readout::script(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
local empty_line = false
pointer.register("empty_line_target", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("empty_line_target", {{x = 20, y = 20, width = 80, height = 24}})
tooltip.attach("empty_line_target", function() return empty_line and {{}} or {"visible"} end)
frame.on_update(function(update)
  tooltip.update(update)
  if update.pointer.over == "refresh_empty_line" then empty_line = true; tooltip.refresh() end
end)
"#,
    );
    for _ in 0..20 {
        readout.update(
            800,
            600,
            Some(pointer_packet("empty_line_target", 32.0, Vec::new())),
        );
    }
    assert_eq!(tooltip_panel_count(&readout), 1);
    let before_refresh = readout.entries().len();
    readout.update(
        800,
        600,
        Some(pointer_packet("refresh_empty_line", 32.0, Vec::new())),
    );
    assert!(
        readout.entries()[before_refresh..]
            .iter()
            .any(|entry| entry.starts_with("destroy q")),
        "refreshing to a line with no glyphs closes the former panel"
    );
    let before_open = readout.entries().len();
    for _ in 0..20 {
        readout.update(
            800,
            600,
            Some(pointer_packet("empty_line_target", 32.0, Vec::new())),
        );
    }
    assert!(
        !readout.entries()[before_open..].iter().any(|entry| {
            entry.starts_with("create ") && entry.contains("ui/theme/cut3_tl_fill.png")
        }),
        "{{}} has no measurable line and creates no 9-by-9 frame"
    );
}

#[test]
fn tooltip_look_rows_pin_oats_height_width_and_both_numeric_tints() {
    let mut readout = Readout::script_with_tooltips(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
local content = {"oats", {"price ", {text = "96.5", tooltip = function() return {"price detail"} end}, ", base 100"}}
pointer.register("oats_target", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("oats_target", {{x = 20, y = 20, width = 80, height = 24}})
tooltip.attach("oats_target", function() return content end)
local width = 6 + math.max(font.layout("oats", "small").width,
  font.layout("price ", "small").width + font.layout("96.5", "small").width + font.layout(", base 100", "small").width)
window.record("oats expected " .. width)
frame.on_update(function(update) tooltip.update(update) end)
"#,
        TooltipsConfig {
            delay: 0.0,
            lock: "disabled",
            lock_timer: 1.0,
        },
    );
    readout.update(
        800,
        600,
        Some(pointer_packet("oats_target", 32.0, Vec::new())),
    );
    readout.update(
        800,
        600,
        Some(pointer_packet("oats_target", 32.0, Vec::new())),
    );
    let rect = tooltip_panel_rect(&readout).expect("the oats panel");
    let expected_width = records(&readout)
        .iter()
        .find_map(|record| record.strip_prefix("oats expected "))
        .expect("fixture width")
        .parse::<i64>()
        .expect("integer width");
    assert_eq!(
        rect.2,
        expected_width * 2,
        "panel is six pixels wider than its longest line"
    );
    assert_eq!(rect.3, 44, "two small-font rows are 22 pixels high");
    assert_tooltip_text_tint(&readout, "oats", "#ece3cb");
    assert_tooltip_text_tint(&readout, "price", "#ece3cb");
    assert_tooltip_text_tint(&readout, "96.5", "#5fb35a");
    assert_tooltip_text_tint(&readout, "base", "#ece3cb");
    assert_tooltip_text_tint(&readout, "100", "#5fb35a");
}

#[test]
fn tooltip_colour_cases_pin_plain_numbers_link_colours_and_locked_titles() {
    let mut readout = Readout::script_with_glossary_and_tooltips(
        r#"
local pointer = require("lib.pointer")
local tooltip = require("lib.tooltip")
local function detail() return {"detail"} end
pointer.register("colour_target", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
render.set_hit("colour_target", {{x = 20, y = 20, width = 80, height = 24}})
tooltip.attach("colour_target", function() return {
  title = "Cluain Mhic Nóis",
  {{text = "population", term = "population"}, " ", {text = "412", class = "population", args = {place = "p1"}}},
  "4,210 73% 12.5 km²",
  {{text = "more", tooltip = detail}}
} end)
tooltip.define("population", function(args) return {"population " .. args.place} end)
frame.on_update(function(update) pointer.dispatch(update.pointer); tooltip.update(update) end)
"#,
        "[term.population]\ntitle = \"Population\"\ntext = \"People\"\n",
        TooltipsConfig {
            delay: 0.3,
            lock: "middle_mouse",
            lock_timer: 1.0,
        },
    );
    for _ in 0..20 {
        readout.update(
            800,
            600,
            Some(pointer_packet("colour_target", 32.0, Vec::new())),
        );
    }
    readout.update(
        800,
        600,
        Some(pointer_packet(
            "colour_target",
            32.0,
            vec![ConfigValue::Table(BTreeMap::from([
                (
                    "kind".to_owned(),
                    ConfigValue::String("button_down".to_owned()),
                ),
                (
                    "button".to_owned(),
                    ConfigValue::String("middle".to_owned()),
                ),
                ("key".to_owned(), ConfigValue::Bool(false)),
                ("x".to_owned(), ConfigValue::Float(32.0)),
                ("y".to_owned(), ConfigValue::Float(28.0)),
                ("inside".to_owned(), ConfigValue::Bool(false)),
            ]))],
        )),
    );
    assert_tooltip_text_tint(&readout, "Cluain", "#c9932e");
    assert_tooltip_text_tint(&readout, "population", "#92ddea");
    assert_tooltip_text_tint(&readout, "412", "#5fb35a");
    assert_tooltip_text_tint(&readout, "4,210", "#5fb35a");
    assert_tooltip_text_tint(&readout, "73%", "#5fb35a");
    assert_tooltip_text_tint(&readout, "12.5", "#5fb35a");
    assert_tooltip_text_tint(&readout, "km", "#ece3cb");
    assert_tooltip_text_tint(&readout, "more", "#ece3cb");
    readout.update(
        800,
        600,
        Some(pointer_packet("tooltip_panel_1", 38.0, Vec::new())),
    );
    assert_eq!(
        tooltip_panel_count(&readout),
        1,
        "hovering a locked title opens no child"
    );
}
