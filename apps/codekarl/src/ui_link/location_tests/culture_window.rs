//! The culture window (CK-463): `scripts/ui/lib/culture_window.lua` in the location panel's rig (the shipped `main.lua` over a stub
//! `game` whose `game.culture` serves a fixture culture), with the window's list and list bar read from the open window.

use super::*;

/// The fixture culture: grain with three adopted goods (one learned by use in 790, one raised and one lowered by the last January),
/// spices with two goods being learned and one never met, and fuel with one adopted good.
const CULTURE: &str = r#"
local function good(id, path, ranks, spec)
  local entry = {good = id, path = path, path_ranks = ranks, tags = {}, base = 10, known = true, factor_pm = 1000,
    arrival = {prehistoric = true, year = 0, source = "start"}, used_milli = 0, target_units = 100, comparison = false,
    skipped_year = false, trial_places = {}}
  for key, value in pairs(spec or {}) do entry[key] = value end
  return entry
end
local function learning(year, used, spec)
  local entry = {known = false, arrival = {prehistoric = false, year = year, source = "introduced"}, used_milli = used}
  for key, value in pairs(spec or {}) do entry[key] = value end
  return entry
end
CULTURES = {
  ulaid = {id = "ulaid", superculture = "isles", language = "old_irish", people = 184200, places = 58,
    sample = {people = 2000, year = 768, month = 9}, floor_pm = 250, ceiling_pm = 2000,
    goods = {
      good("oats", {"grain"}, {0}, {factor_pm = 1200, base = 4, tags = {"food"},
        comparison = {use_ppm = 300000, want_ppm = 250000, year = 768, outcome = "rose"}}),
      good("barley", {"grain"}, {0}, {base = 3, tags = {"food"}}),
      good("wheat", {"grain"}, {0}, {factor_pm = 600, base = 6, tags = {"food"},
        arrival = {prehistoric = false, year = 790, source = "adopted_by_use"},
        comparison = {use_ppm = 100000, want_ppm = 250000, year = 768, outcome = "fell"}}),
      good("pepper", {"spices"}, {1}, learning(801, 30000, {base = 90, trial_places = {"rowan"}})),
      good("cloves", {"spices"}, {1}, learning(806, 0, {base = 80})),
      good("saffron", {"spices"}, {1}, {known = false, arrival = false, base = 70}),
      good("hardwood", {"fuel"}, {2}, {base = 2, tags = {"fuel"}}),
    }},
}
game.culture = function(id, revision)
  if CULTURES[id] == nil then error("game.culture: no culture " .. id .. " at " .. revision) end
  return CULTURES[id]
end
function the_window() return require("lib.culture_window").window_of("ulaid") end
function row_named(list, name)
  for index, item in ipairs(list.items) do
    if item.cells ~= nil and item.cells[1].text == name then return index, item end
  end
end
function names_of(list)
  local names = {}
  for _, item in ipairs(list.items) do
    if item.cells ~= nil then names[#names + 1] = item.cells[1].text end
  end
  return table.concat(names, "|")
end
"#;

/// Runs `steps` after the fixture with `time(1, 1)` and the window open, and returns what they noted.
fn run(steps: &str) -> Vec<String> {
    let first = format!(
        r#"time(1, 1)
require("lib.location").open_culture("ulaid")
local window = the_window()
local list = window.list
local bar = window.bar
{steps}"#
    );
    let mut rig = rig_with_prelude_at(CULTURE, &[&first], 1800, 900, 2);
    rig.opened();
    notes(&rig)
}

fn passed(noted: &[String], word: &str) {
    assert!(noted.iter().any(|line| line == word), "{word}: {noted:?}");
}

/// The close-button centre and the clip of the window's content group, and a retained instance for checking cleanup.
const CLOSE_FIXTURE: &str = r#"
function announce_culture_close()
  closing = the_window()
  assert(closing ~= nil)
  local w = closing.window
  closing_window = w
  closing_header_list = closing.header_list
  local x, y = w:position()
  local close = w.close_button
  note(string.format("culture_close %g %g", x + close.x + close.width / 2, y + close.y + close.height / 2))
  local cx, cy = w:content_origin()
  note(string.format("culture_clip %g %g %g %g", cx, cy, w.content_width, w.content_height))
end
"#;

const CLOSED: &str = r#"
assert(the_window() == nil, "closed culture is no longer registered")
assert(closing_window.closed and closing_window.content == nil and closing_window.chrome == nil)
assert(closing_header_list == nil or closing_header_list.closed)
assert(closing.window == nil and closing.list == nil and closing.bar == nil and closing.tabs == nil)
assert(#closing.header == 0 and #closing.header_quads == 0 and closing.header_list == nil)
note("culture closed")
"#;

const NO_DATA: &str = r#"
saved_culture = game.culture
game.culture = function() error("fixture culture unavailable", 0) end
require("lib.culture_window").render(the_window(), true)
local showing = the_window()
assert(#showing.header_quads == 0 and showing.header_list == nil)
assert(#showing.header == 1 and showing.header[1].ck_test_text == "fixture culture unavailable")
assert(#showing.header[1].glyphs > 0, "the error line has live glyphs")
"#;

fn close_rig(setup: &str, further_steps: &[&str]) -> Rig {
    let first = format!(
        r#"
time(1, 1)
require("lib.location").open_culture("ulaid")
{setup}
announce_culture_close()
"#
    );
    let mut steps = vec![first.as_str(), CLOSED];
    steps.extend_from_slice(further_steps);
    let prelude = format!("{CULTURE}\n{CLOSE_FIXTURE}");
    let mut rig = rig_with_prelude_at(&prelude, &steps, 1800, 900, 2);
    rig.opened();
    rig
}

/// Close via the real pointer path and check that the content group's published quads have disappeared.
fn close_and_check(rig: &mut Rig) {
    let clip_note = pnote(rig, "culture_clip ");
    let bounds: Vec<f64> = clip_note["culture_clip ".len()..]
        .split_whitespace()
        .map(|part| part.parse().unwrap())
        .collect();
    let [x, y, width, height]: [f64; 4] = bounds.try_into().unwrap();
    let clip = ck_render_2d::PointRect::new(x, y, width, height);
    assert!(
        rig.sink.quads().iter().any(|quad| quad.clip == Some(clip)),
        "the content group has visible quads before closing"
    );
    pclick(rig, "culture_close");
    rig.opened();
    passed(&notes(rig), "culture closed");
    assert!(
        rig.sink.quads().iter().all(|quad| quad.clip != Some(clip)),
        "the closed window's content group has no visible quads"
    );
}

#[test]
fn close_culture_window_on_status_tab() {
    let mut rig = close_rig(
        r#"
CULTURES.ulaid.status = {
  source = "gaelic", sources = {"Crith Gablach"},
  components = {{kind="cattle",share_pm=400}, {kind="horses",share_pm=300},
    {kind="land",share_pm=200}, {kind="luxuries",share_pm=100}},
  types = {{kind="noble",wanted_pm=900,tracked=true,amounts={{kind="cattle",value="8"},
    {kind="horses",value="1"},{kind="land",value="1/8"}}}},
}
local showing = the_window()
showing.tabs:select("status", true)
assert(row_named(showing.list, "noble"))
assert(#showing.header_quads == 5 and showing.header_list ~= nil)
"#,
        &[],
    );
    close_and_check(&mut rig);
}

#[test]
fn close_culture_window_on_goods_tab() {
    let mut rig = close_rig(
        r#"
local showing = the_window()
assert(showing.tab == "goods" and row_named(showing.list, "v grain (3)"))
assert(#showing.header_quads == 1 and showing.header_list ~= nil)
"#,
        &[],
    );
    close_and_check(&mut rig);
}

#[test]
fn close_culture_window_without_data() {
    let mut rig = close_rig(NO_DATA, &[]);
    close_and_check(&mut rig);
}

#[test]
fn close_culture_window_and_reopen() {
    let mut rig = close_rig(
        NO_DATA,
        &[
            r#"
game.culture = saved_culture
require("lib.location").open_culture("ulaid")
local reopened = the_window()
assert(reopened ~= nil and reopened ~= closing, "reopening creates a new instance")
assert(reopened.tab == "goods" and row_named(reopened.list, "v grain (3)"))
assert(#reopened.header_quads == 1 and reopened.header_list ~= nil)
announce_culture_close()
note("culture reopened")
"#,
            CLOSED,
        ],
    );
    close_and_check(&mut rig);
    rig.opened();
    passed(&notes(&rig), "culture reopened");
    close_and_check(&mut rig);
}

#[test]
fn status_tab_shows_profile_and_population_wants() {
    let noted = run(r#"
CULTURES.ulaid.status = {
  source = "gaelic", sources = {"Crith Gablach"},
  components = {{kind="cattle",share_pm=400}, {kind="horses",share_pm=300},
    {kind="land",share_pm=200}, {kind="luxuries",share_pm=100}},
  types = {{kind="noble",wanted_pm=900,tracked=true,amounts={{kind="cattle",value="8"},
    {kind="horses",value="1"},{kind="land",value="1/8"}}},
    {kind="labourer",wanted_pm=0,tracked=false,amounts={}}},
}
window.tabs:select("status", true)
local _, cattle = row_named(window.list, "cattle")
local _, horses = row_named(window.list, "horses")
local _, land = row_named(window.list, "land")
local _, luxuries = row_named(window.list, "luxuries")
local _, noble = row_named(window.list, "noble")
local _, labourer = row_named(window.list, "labourer")
assert(cattle and cattle.cells[2].text == "40%")
assert(horses.cells[2].text == "30%" and land.cells[2].text == "20%" and luxuries.cells[2].text == "10%")
assert(#window.header_quads == 5)
assert(noble.cells[2].text == "8" and noble.cells[3].text == "1" and noble.cells[4].text == "1/8")
assert(labourer.cells[2].text == "-" and labourer.cells[3].text == "-" and labourer.cells[4].text == "-")
assert(noble and noble.bar.value == 0.9 and labourer.bar.value == 0)
local tip = noble.tooltip()
assert(table.concat(tip, " "):find("cattle 8", 1, true))
assert(tip[1] == "noble wants 90/100 status" and cattle.tooltip()[1] == "cattle: 40% of full status", tip[1] .. "; " .. cattle.tooltip()[1])
assert(table.concat(labourer.tooltip(), " "):find("not tracked", 1, true))
CULTURES.ulaid.status.source = "english"
CULTURES.ulaid.status.components = {{kind="cattle",share_pm=100}, {kind="horses",share_pm=200},
  {kind="land",share_pm=450}, {kind="luxuries",share_pm=250}}
require("lib.culture_window").render(window, true)
local _, english_land = row_named(window.list, "land")
assert(english_land.cells[2].text == "45%" and table.concat(english_land.tooltip(), " "):find("english", 1, true))
window.tabs:select("goods", true)
assert(window.bar ~= nil and row_named(window.list, "v grain (3)"))
note("status tab")
"#);
    passed(&noted, "status tab");
}

#[test]
fn shipped_gaelic_and_northumbrian_status_views_reach_the_table() {
    use std::sync::Arc;
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let rules = ck_economy::Rules::load(path).unwrap();
    let mut state = ck_economy::EconomyState::default();
    for culture in ["ulaid", "northumbrian"] {
        state.culture_goods.insert(culture.into(), Vec::new());
    }
    let date = ck_sim::Date {
        year: 768,
        month: 10,
        day: 1,
        hour: 0,
    };
    let view = crate::game::view::build(Some(&rules), &state, &[], date);
    let cache = Arc::new(crate::game_api::ViewCache::default());
    cache.post(1, Arc::new(view));
    let actual = crate::game_api::culture_function(cache);
    let prelude = format!("{CULTURE}\ngame.culture = window.actual_culture");
    let step = r#"
time(1, 1)
local culture = require("lib.location")
local window_of = require("lib.culture_window").window_of
culture.open_culture("ulaid")
local gaelic = window_of("ulaid")
gaelic.tabs:select("status", true)
local _, cattle = row_named(gaelic.list, "cattle")
local _, noble = row_named(gaelic.list, "noble")
local _, labourer = row_named(gaelic.list, "labourer")
assert(cattle.cells[2].text == "40%")
assert(noble.cells[2].text == "8" and noble.cells[3].text == "1" and noble.cells[4].text == "1/8")
assert(labourer.cells[2].text == "-" and labourer.cells[3].text == "-" and labourer.cells[4].text == "-")
culture.open_culture("northumbrian")
local english = window_of("northumbrian")
english.tabs:select("status", true)
local _, land = row_named(english.list, "land")
assert(land.cells[2].text == "45%")
assert(#gaelic.header_quads == 5 and #english.header_quads == 5)
note("real cultures")
"#;
    let script = script_with_prelude(&prelude, &[step]);
    let mut rig = Rig::new_fixture_body_with_functions(&script, vec![("actual_culture", actual)]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    passed(&notes(&rig), "real cultures");
}

#[test]
fn the_window_opens_once_for_a_culture_and_the_second_open_fronts_it() {
    let noted = run(r#"
local location = require("lib.location")
location.open_culture("ulaid")
assert(the_window() == window, "one window for each culture")
assert(list ~= nil and #list.items > 1)
note("once")
"#);
    passed(&noted, "once");
}

/// Every adopted and learning good is listed under its category with the count, all branches open; the status filter starts with
/// adopted and introduced ticked, so the good never met is hidden.
#[test]
fn the_list_opens_with_adopted_and_introduced_ticked_and_every_branch_open() {
    let noted = run(r#"
local names = names_of(list)
assert(names:find("good|", 1, true) == 1, names)
local _, grain = row_named(list, "v grain (3)")
local _, spices = row_named(list, "v spices (2)")
local _, fuel = row_named(list, "v fuel (1)")
assert(grain ~= nil and spices ~= nil and fuel ~= nil, names)
assert(names:find("saffron", 1, true) == nil, "not present is hidden at the start: " .. names)
assert(bar.ticked.status.adopted and bar.ticked.status.introduced and not bar.ticked.status.not_present)
assert(bar.shown == 6 and bar.total == 7, bar.shown .. " of " .. bar.total)
note("opened")
"#);
    passed(&noted, "opened");
}

/// An adopted row carries its taste bar from the floor to the ceiling with the tick at 1.0, green above and red below, and the habit
/// arrow of the last January; a learning row is dimmed with "new" and a progress bar, capped at full.
#[test]
fn rows_show_the_taste_bar_the_habit_arrow_and_the_progress_of_a_learned_good() {
    let noted = run(r#"
local theme = require("lib.theme")
local _, oats = row_named(list, "oats")
assert(oats.bar.mode == "taste" and math.abs(oats.bar.tick - 750 / 1750) < 1e-9, "the tick is 1.0 between 0.25 and 2.0")
assert(math.abs(oats.bar.value - 950 / 1750) < 1e-9 and oats.bar.colour == theme.colour("number"), "green above 1.0")
assert(oats.cells[2].text == "^" and oats.cells[2].colour == theme.colour("number"), "a rise has its arrow")
local _, wheat = row_named(list, "wheat")
assert(wheat.bar.colour == theme.colour("over_limit") and wheat.cells[2].text == "v", "red below 1.0, with a falling arrow")
local _, barley = row_named(list, "barley")
assert(#barley.cells == 1 and barley.bar.mode == "taste", "a good that did not move has no arrow")
local _, pepper = row_named(list, "pepper")
assert(pepper.bar.mode == "progress" and math.abs(pepper.bar.value - 0.3) < 1e-9, "30 used of 100")
assert(pepper.cells[1].colour == theme.colour("dim"), "a learned good's name is dimmed")
assert(pepper.cells[2].text == "new" and pepper.cells[2].colour == theme.colour("term"), "new in blue")
CULTURES.ulaid.goods[4].used_milli = 500000
require("lib.culture_window").render(window, true)
local _, capped = row_named(window.list, "pepper")
assert(capped.bar.value == 1, "the progress bar is capped at full")
note("rows")
"#);
    passed(&noted, "rows");
}

/// A branch with no good left is hidden; with only "introduced" ticked only goods being learned remain, and the bar's count says so.
#[test]
fn introduced_alone_leaves_the_goods_being_learned_and_hides_empty_branches() {
    let noted = run(r#"
bar:toggle(1, "adopted")
local names = names_of(window.list)
assert(names == "good|v spices (2)|pepper|cloves", names)
assert(window.bar.shown == 2 and window.bar.total == 7)
note("introduced")
"#);
    passed(&noted, "introduced");
}

/// "Not present" lists the goods that never reached the culture, dimmed, with no bar, arrow or arrival; the picker always has all
/// three status choices, even when no row has one of them, and unticking an empty status keeps it.
#[test]
fn not_present_goods_are_dimmed_without_a_bar_and_the_three_statuses_are_always_in_the_picker() {
    let noted = run(r#"
local theme = require("lib.theme")
bar:toggle(1, "not_present")
local _, saffron = row_named(window.list, "saffron")
assert(saffron ~= nil and saffron.bar == nil and #saffron.cells == 1 and saffron.cells[1].colour == theme.colour("dim"))
local values = {}
for _, box in ipairs(window.bar.boxes[1]) do values[#values + 1] = box.value end
assert(table.concat(values, ",") == "adopted,introduced,not_present", table.concat(values, ","))
assert(window.bar.boxes[1][3].label == "not present")
-- Every good adopted, as the shipped opening has it: the picker still shows all three and unticking one keeps it.
for _, good in ipairs(CULTURES.ulaid.goods) do good.known = true; good.arrival = {prehistoric = true, year = 0, source = "start"} end
bar:toggle(1, "not_present")
require("lib.culture_window").render(window, true)
assert(not window.bar.ticked.status.not_present, "unticked")
values = {}
for _, box in ipairs(window.bar.boxes[1]) do values[#values + 1] = box.value end
assert(table.concat(values, ",") == "adopted,introduced,not_present", table.concat(values, ","))
note("statuses")
"#);
    passed(&noted, "statuses");
}

fn sorted(bar_steps: &str) -> Vec<String> {
    run(&format!(
        r#"
local function order(branch)
  local out, inside = {{}}, false
  for _, item in ipairs(window.list.items) do
    local text = item.cells ~= nil and item.cells[1].text or ""
    if text:find(" (", 1, true) and (text:sub(1, 2) == "v " or text:sub(1, 2) == "> ") then inside = text:find(branch, 1, true) ~= nil
    elseif inside and item.cells ~= nil then out[#out + 1] = text end
  end
  return table.concat(out, ",")
end
{bar_steps}"#
    ))
}

/// Sorting orders goods within each category branch; the branches keep the tree's order. Name, taste (goods being learned below the
/// adopted ones), base price.
#[test]
fn sorts_order_goods_within_each_branch_and_the_branches_keep_the_trees_order() {
    let noted = sorted(
        r#"
bar:choose(1)
assert(order("grain") == "barley,oats,wheat", order("grain"))
bar:choose(2)
assert(order("grain") == "oats,barley,wheat", order("grain") .. " by taste, highest first")
assert(order("spices") == "pepper,cloves", "no taste: the tree's order")
bar:choose(3)
assert(order("grain") == "barley,oats,wheat", order("grain") .. " by base price")
assert(order("spices") == "cloves,pepper", order("spices") .. " cheapest first")
local names = names_of(window.list)
assert(names:find("grain", 1, true) < names:find("spices", 1, true) and names:find("spices", 1, true) < names:find("fuel", 1, true), names)
note("sorted")
"#,
    );
    passed(&noted, "sorted");
}

/// The arrival sort: ">0 BC" goods first and left in tree order, then goods with a year, oldest first (goods being learned by their
/// introduction year); descending puts the newest first, then the ">0 BC" goods; goods with no arrival last both ways. The arrival
/// column appears and the habit arrows go.
#[test]
fn the_arrival_sort_keeps_prehistoric_goods_in_tree_order_and_undated_goods_last() {
    let noted = sorted(
        r#"
bar:toggle(1, "not_present")
bar:choose(4)
assert(order("grain") == "oats,barley,wheat", order("grain"))
assert(order("spices") == "pepper,cloves,saffron", order("spices") .. " (undated last)")
local _, header = row_named(window.list, "good")
assert(header.cells[2].text == "arrival", "the arrival column appears")
local _, oats = row_named(window.list, "oats")
assert(#oats.cells == 2 and oats.cells[2].text == ">0 BC", "no habit arrow beside the arrival")
local _, wheat = row_named(window.list, "wheat")
assert(wheat.cells[2].text == "790 AD")
local _, pepper = row_named(window.list, "pepper")
assert(pepper.cells[2].text == "new" and pepper.cells[3].text == "801 AD")
bar:choose(4)
assert(window.bar.direction == "descending")
assert(order("grain") == "wheat,oats,barley", order("grain"))
assert(order("spices") == "cloves,pepper,saffron", order("spices"))
note("arrival")
"#,
    );
    passed(&noted, "arrival");
}

/// The tooltips carry the numbers (owner r135): taste with its comparison or why there is none, progress, arrival with its source, and
/// a branch's counts.
#[test]
fn the_tooltips_carry_the_numbers_of_section_3_4() {
    let noted = run(r#"
local function lines(item, cell) return table.concat((item.tooltip(0, 0, cell)), " / ") end
local _, oats = row_named(list, "oats")
local taste = lines(oats, "bar")
assert(taste:find("taste 1.20", 1, true) and taste:find("0.25", 1, true) and taste:find("2.00", 1, true), taste)
assert(taste:find("on 1 January 768, 30%% of the culture's use") and taste:find("25%% of its want, so the taste rose"), taste)
local _, barley = row_named(list, "barley")
assert(lines(barley, "bar"):find("not yet compared", 1, true))
CULTURES.ulaid.goods[2].skipped_year = 769
CULTURES.ulaid.goods[3].skipped_year = 769
require("lib.culture_window").render(window, true)
local _, again = row_named(window.list, "barley")
assert(lines(again, "bar"):find("not yet compared (1 January 769 was skipped)", 1, true), lines(again, "bar"))
local _, wheat = row_named(window.list, "wheat")
local kept = lines(wheat, "bar")
assert(kept:find("so the taste fell", 1, true) and kept:find("1 January 769 could not be compared", 1, true), kept)
local _, pepper = row_named(window.list, "pepper")
local progress = lines(pepper, "bar")
assert(progress:find("30.0 of 100", 1, true) and progress:find("2,000", 1, true) and progress:find("1 January", 1, true), progress)
assert(progress:find("being tried now at", 1, true), progress)
local arrival = lines(oats, 1)
assert(arrival:find(">0 BC", 1, true) and arrival:find("at the start", 1, true), arrival)
assert(lines(wheat, 1):find("790 AD / adopted by use", 1, true), lines(wheat, 1))
CULTURES.ulaid.sample.people = 0
require("lib.culture_window").render(window, true)
local _, empty = row_named(window.list, "pepper")
assert(lines(empty, "bar"):find("no people and cannot adopt", 1, true), lines(empty, "bar"))
local _, grain = row_named(window.list, "v grain (3)")
assert(lines(grain):find("adopted 3, introduced 0, not present 0", 1, true), lines(grain))
-- The column headings and "new" explain themselves from the glossary.
local _, head = row_named(window.list, "good")
local content, part = head.tooltip(0, 0, 2)
assert(content ~= nil and part == "taste", "the taste heading has its explanation")
local _, learned = row_named(window.list, "pepper")
local words, which = learned.tooltip(0, 0, 2)
assert(words ~= nil and which == "new", "new has its explanation")
note("tips")
"#);
    passed(&noted, "tips");
}

/// A category row folds and unfolds its branch, and the open branches are kept while the window lives.
#[test]
fn a_category_row_folds_its_branch() {
    let noted = run(r#"
local index = row_named(list, "v grain (3)")
list.on_select(index)
assert(names_of(window.list):find("oats", 1, true) == nil and row_named(window.list, "> grain (3)") ~= nil)
require("lib.culture_window").render(window, true)
assert(row_named(window.list, "> grain (3)") ~= nil, "folded stays folded across a refresh")
window.list.on_select(row_named(window.list, "> grain (3)"))
assert(names_of(window.list):find("oats", 1, true) ~= nil)
note("folded")
"#);
    passed(&noted, "folded");
}

/// A click on the culture's name on a pop card opens that culture's window; a click elsewhere on the card does not.
#[test]
fn a_click_on_the_culture_name_of_a_pop_card_opens_the_window() {
    let mut rig = rig_with_prelude_at(
        CULTURE,
        &[
            "time(1, 1) select_place('cards', 'Cards'); tabs_by_title.Cards:select('pops', true)",
            r#"
local culture = VIEWS[1].cards.pops[1].culture
local copy = {}
for key, value in pairs(CULTURES.ulaid) do copy[key] = value end
copy.id = culture
CULTURES[culture] = copy
local card = card_object.items[1]
local found
for y = 12, 26 do
  for x = 16, 90 do
    local _, part = card.tooltip(x, y)
    if part == "culture" then found = {x, y}; break end
  end
  if found then break end
end
assert(found, "the card's culture name has a region")
card.on_click(found[1] - 8, 40)
assert(require("lib.culture_window").window_of(culture) == nil, "a click off the name opens nothing")
card.on_click(found[1], found[2])
assert(require("lib.culture_window").window_of(culture) ~= nil, "a click on the name opens the culture's window")
note("card_click")
"#,
        ],
        1800,
        900,
        2,
    );
    rig.opened();
    rig.opened();
    passed(&notes(&rig), "card_click");
}

/// The ledger's pop rows (section 2.1): a click on the culture's name opens its window and a click elsewhere on the row does not; the
/// hover over the name is the culture's own explanation and over the kind the kind's. The zone follows the layout, so a resize keeps it.
#[test]
fn a_ledger_click_and_hover_on_a_pops_culture_name_open_its_window_and_name_the_culture() {
    let mut rig = rig_with_prelude_at(
        CULTURE,
        &[
            "time(1, 1) select_place('rowan', 'Rowan') announce_bars()",
            "announce_ledger()",
            r#"
local function ledger_items()
  for _, candidate in ipairs({list_object}) do return candidate.items end
end
local items = ledger_items()
local found
for index, item in ipairs(items) do
  if item.cells ~= nil and item.cells[1].text == "peasant ulaid" then found = index end
end
assert(found ~= nil, "the pops ledger lists the peasant pop")
local before = font.layout("peasant ").width
local item = items[found]
local _, kind_part = item.tooltip(20, 5, 1)
assert(kind_part == "1", "over the kind: the kind's explanation, got " .. tostring(kind_part))
local _, culture_part = item.tooltip((16 + before + 2) * P, 5, 1)
assert(culture_part == "culture", "over the culture's name: the culture's explanation, got " .. tostring(culture_part))
note("name_at " .. (16 + before + 2) * P .. " row " .. found)
"#,
            r#"note("after_kind " .. tostring(require("lib.culture_window").window_of("ulaid") ~= nil))"#,
            r#"note("ledger_culture_window " .. tostring(require("lib.culture_window").window_of("ulaid") ~= nil))"#,
        ],
        1800,
        900,
        2,
    );
    rig.opened();
    press_bar(&mut rig, "pops");
    rig.opened();
    rig.opened();
    let at = notes(&rig)
        .iter()
        .find_map(|line| line.strip_prefix("name_at ").map(str::to_owned))
        .unwrap_or_else(|| panic!("{:?}", notes(&rig)));
    let (offset, row) = at.split_once(" row ").unwrap();
    let (offset, row) = (
        offset.parse::<f64>().unwrap(),
        row.parse::<usize>().unwrap(),
    );
    // A click on the kind (the place opens, the culture's window does not), then on the name.
    click_ledger_row_at(&mut rig, row, 30.0, 1800, 900);
    rig.opened();
    assert!(
        notes(&rig).iter().any(|line| line == "after_kind false"),
        "a click on the kind opens no culture window: {:?}",
        notes(&rig)
    );
    click_ledger_row_at(&mut rig, row, offset + 10.0, 1800, 900);
    rig.opened();
    assert!(
        notes(&rig)
            .iter()
            .any(|line| line == "ledger_culture_window true"),
        "{:?}",
        notes(&rig)
    );
}

/// A January that could not compare a good shows no habit arrow, while its tooltip keeps the earlier comparison and names the skip.
#[test]
fn a_skipped_january_shows_no_arrow_and_the_tooltip_keeps_the_earlier_comparison() {
    let noted = run(r#"
local _, oats = row_named(list, "oats")
assert(oats.cells[2] ~= nil and oats.cells[2].text == "^", "a rise has its arrow before the skip")
CULTURES.ulaid.goods[1].skipped_year = 769
require("lib.culture_window").render(window, true)
local _, skipped = row_named(window.list, "oats")
assert(#skipped.cells == 1, "no arrow after a skip")
local tip = table.concat((skipped.tooltip(0, 0, "bar")), " / ")
assert(tip:find("so the taste rose", 1, true) and tip:find("1 January 769 could not be compared", 1, true), tip)
note("skipped")
"#);
    passed(&noted, "skipped");
}

/// The rules allow either taste bound at 1.0, and both: the tick stays on the track and the list takes the row, whichever way the bounds
/// fall (the list's own validator is the witness).
#[test]
fn taste_bounds_at_one_keep_the_list_drawable_with_the_tick_at_an_end() {
    let noted = run(r#"
local function bar_of(name)
  local _, item = row_named(window.list, name)
  return item.bar
end
for _, case in ipairs({{250, 1000, 1}, {1000, 2000, 0}, {1000, 1000, 0}}) do
  CULTURES.ulaid.floor_pm, CULTURES.ulaid.ceiling_pm = case[1], case[2]
  require("lib.culture_window").render(window, true)
  local oats, wheat = bar_of("oats"), bar_of("wheat")
  assert(oats.tick == case[3] and oats.tick >= 0 and oats.tick <= 1, "tick " .. tostring(oats.tick) .. " for " .. case[1] .. "-" .. case[2])
  assert(oats.value >= 0 and oats.value <= 1 and wheat.value >= 0 and wheat.value <= 1)
  assert(oats.value == oats.value, "no NaN")
end
note("bounds")
"#);
    passed(&noted, "bounds");
}

/// Every term of the header gives its tooltip: the culture and its superculture, the language, the people and the places.
#[test]
fn the_header_terms_give_their_tooltips() {
    let noted = run(r#"
local items = window.header_list.items
assert(#items == 3)
local function part(item, cell) local content, which = item.tooltip(0, 0, cell); return content, which end
-- Every cell gives content from the shipped glossary, not only its part name (the superculture and the language are glossary terms).
for _, cell in ipairs({{1, 1}, {1, 2}, {1, 3}, {2, 1}, {2, 3}, {2, 5}}) do
  local content = part(items[cell[1]], cell[2])
  assert(content ~= nil and #content > 0, "no tooltip content at row " .. cell[1] .. " cell " .. cell[2])
end
local _, name = part(items[1], 1)
assert(name == "culture_name", tostring(name))
assert(select(2, part(items[1], 2)) == "culture")
assert(select(2, part(items[1], 3)) == "superculture")
assert(select(2, part(items[2], 1)) == "language")
local people, which = part(items[2], 3)
assert(which == "people" and people[1]:find("184,200", 1, true), "the people's figure")
local places, which2 = part(items[2], 5)
assert(which2 == "places" and places[1]:find("58 places", 1, true))
assert(items[2].cells[3].text == "184,200 people" and items[2].cells[5].text == "58 places")
note("header")
"#);
    passed(&noted, "header");
}

/// The progress tooltip says when the sample was counted, and the opening's sample is named as such.
#[test]
fn the_progress_tooltip_names_the_month_of_the_saved_sample() {
    let noted = run(r#"
local function progress()
  local _, pepper = row_named(window.list, "pepper")
  return table.concat((pepper.tooltip(0, 0, "bar")), " / ")
end
local september = progress()
assert(september:find("counted in September 768", 1, true), september)
CULTURES.ulaid.sample.month = 8
require("lib.culture_window").render(window, true)
local august = progress()
assert(august:find("counted in August 768", 1, true) and august ~= september, august)
CULTURES.ulaid.sample.month = 0
require("lib.culture_window").render(window, true)
assert(progress():find("counted at the opening", 1, true), progress())
note("sample_date")
"#);
    passed(&noted, "sample_date");
}

/// A neutral taste (1.0) draws no fill at the shipped bounds, where 1.0 falls between two pixels of the track: the tick and the value are
/// the same fraction, and a factor that is not neutral draws.
#[test]
fn a_neutral_taste_has_the_same_tick_and_value_at_the_shipped_bounds() {
    let noted = run(r#"
local _, barley = row_named(list, "barley")
assert(barley.bar.tick == barley.bar.value, "barley is neutral: " .. barley.bar.tick .. " " .. barley.bar.value)
assert(math.abs(barley.bar.tick - 750 / 1750) < 1e-9, "the shipped 0.25 to 2.0 range puts 1.0 at 3/7")
local _, oats = row_named(list, "oats")
assert(oats.bar.value > oats.bar.tick, "a liked good is past the tick")
note("neutral")
"#);
    passed(&noted, "neutral");
}
