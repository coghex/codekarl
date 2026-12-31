//! The location panel (milestone 9, slice 3) in a real UI VM: the shipped `scripts/ui/main.lua` run over a stub `game` whose
//! `game.place` serves fixture views, with the panel's list rows recorded as the lists are created and updated.
//!
//! A script step runs in the VM when the test posts `Opened`; the tests read what the steps `note`d. Nothing sleeps.

use ck_lua::ConfigValue;
use ck_window::PointerEvent;
use std::fmt::Write;

use super::group_tests::Rig;
use super::widget_witness_tests::points;

use self::prefix::PREFIX;

fn script(steps: &[&str]) -> String {
    script_with_prelude("", steps)
}

fn script_with_prelude(prelude: &str, steps: &[&str]) -> String {
    let main_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ui/main.lua");
    let main = std::fs::read_to_string(main_path).expect("the production UI script");
    let mut queued = String::new();
    for step in steps {
        writeln!(queued, "steps[#steps + 1] = function()\n{step}\nend")
            .expect("a string takes text");
    }
    // `main.lua` registers its own `on_opened`; the step runner replaces it, after it.
    format!(
        "{PREFIX}\n{prelude}\n{main}\n{queued}\nwindow.on_opened(function() table.remove(steps, 1)() end)\n"
    )
}

/// A rig at 2 points per pixel, its window set to 1800 by 900 points: the left third is 600 points, wide enough for every fixture
/// line without wrapping.
fn rig(steps: &[&str]) -> Rig {
    let mut rig = Rig::new_fixture_body(&script(steps));
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig
}

/// The building lines of a place as the production bridge delivers them to the production Lua (CK-541 §5): the world view is posted
/// to the game's view cache, `game.place` serves it through the production `place_function` and serialization, and the Lua builds
/// the text from the table it gets. Nothing is copied into a fixture table.
pub(crate) fn bridge_building_lines(
    world: std::sync::Arc<crate::game::view::EconomyView>,
    scenario: &ck_map::Scenario,
    place_id: &str,
) -> Vec<String> {
    let cache = std::sync::Arc::new(crate::game_api::ViewCache::default());
    cache.post(1, world);
    let actual_place = crate::game_api::place_function(
        cache,
        crate::game_api::places_of(scenario),
        crate::place_names::PlaceNameSetting::default(),
    );
    let step = format!(
        "local place = game.place('{place_id}', 1)\nfor _, line in ipairs(require('lib.location').lines('buildings', place)) do note('line ' .. line) end"
    );
    let mut rig = Rig::new_fixture_body_with_functions(
        &script(&[&step]),
        vec![("actual_place", actual_place)],
    );
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    notes(&rig)
        .into_iter()
        .filter_map(|line| line.strip_prefix("line ").map(str::to_owned))
        .collect()
}

fn rig_with_settings(steps: &[&str], settings: ck_lua::Extension) -> Rig {
    let mut rig = Rig::new_fixture_body_with_settings(&script(steps), settings);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig
}

fn rig_with_prelude_at(prelude: &str, steps: &[&str], width: u32, height: u32, scale: u32) -> Rig {
    let mut rig = Rig::new_fixture_body(&script_with_prelude(prelude, steps));
    rig.deliver_fixture_frame_at(width, height, scale);
    rig
}

fn rig_at(steps: &[&str], width: u32, height: u32, scale: u32) -> Rig {
    let mut rig = Rig::new_fixture_body(&script(steps));
    rig.deliver_fixture_frame_at(width, height, scale);
    rig
}

/// Observers for the list bars of the location panel (CK-296): the bar the shipped script made (`panel_bar`, the newest) and how many
/// were made, the rows it last was given and returned, the content class the last tooltip asked for, and where the picker's rows are.
/// The ledger has bars of its own, which these leave alone.
pub(super) const PANEL_BARS: &str = r#"
do
local listbar_library = require("lib.listbar")
local real_listbar_new = listbar_library.new
panel_bars = 0
listbar_library.new = function(spec)
  local created = real_listbar_new(spec)
  if spec.window.title == "ledger" then return created end
  panel_bars = panel_bars + 1
  panel_bar = created
  local real_view = created.view
  function created:view(rows)
    local shown = real_view(self, rows)
    panel_shown, panel_given = shown, rows
    return shown
  end
  return created
end
local tooltip_library = require("lib.tooltip")
local real_tooltip_content = tooltip_library.content
tooltip_library.content = function(class, args)
  last_content = {class = class, args = args}
  return real_tooltip_content(class, args)
end
spy_hits, spy_offsets = {}, {}
local real_spy_hit = render.set_hit
render.set_hit = function(key, rects, group)
  spy_hits[key] = rects ~= nil and {rects = rects, group = group} or nil
  return real_spy_hit(key, rects, group)
end
local real_spy_offset = render.set_group_offset
render.set_group_offset = function(group, x, y)
  spy_offsets[group] = {x, y}
  return real_spy_offset(group, x, y)
end
end
function hit_centre(key)
  local kept = spy_hits[key]
  local offset = spy_offsets[kept.group] or {0, 0}
  local rect = kept.rects[1]
  return rect.x + offset[1] + rect.width / 2, rect.y + offset[2] + rect.height / 2
end
-- Notes the bar's buttons (centre, and rectangle in content points), its choices, count and the scroll of `scroller` ("list" or "cards").
function announce_panel_bar(scroller)
  local ox, oy = panel_bar.window:content_origin()
  for name, control in pairs({filter = panel_bar.filter_button, sort = panel_bar.sort_button}) do
    local width, height = control:size()
    note(string.format("pbar_%s %g %g", name, ox + control.x + width / 2, oy + control.y + height / 2))
    note(string.format("pbar_%s_rect %g %g %g %g", name, control.x, control.y, width, height))
  end
  note(string.format("pbar_content %g %g", panel_bar.window.content_width, panel_bar.window.content_height))
  local scroll = scroller == "cards" and card_object:scroll_position() or (scroller == "list" and list_object:scroll_position() or -1)
  note("pstate ticks=" .. panel_bar.ticks .. " sort=" .. tostring(panel_bar.sort_index) .. " bars=" .. panel_bars
    .. " shown=" .. #panel_shown .. " given=" .. #panel_given .. " scroll=" .. scroll)
  note("pcount " .. tostring(panel_bar.count.ck_test_text or ""))
end
function announce_ppicker()
  local picker = panel_bar.picker
  local labels = {}
  for index, row in ipairs(picker.rows) do
    labels[index] = row.entry.label
    if row.key ~= nil then
      local x, y = hit_centre(row.key)
      note(string.format("pick|%s|%g|%g", row.entry.label, x, y))
    end
  end
  note("ppicker " .. picker.kind .. " " .. table.concat(labels, ","))
end
-- The market's rows as the list shows them: the goods' names in order (the figures and the header are not goods).
function note_order(name)
  local names = {}
  for _, row in ipairs(panel_shown) do names[#names + 1] = row.sort.name end
  note(name .. " " .. table.concat(names, ","))
end
function note_kinds(name)
  local kinds = {}
  for _, row in ipairs(panel_shown) do kinds[#kinds + 1] = row.item.kind .. "@" .. row.index end
  note(name .. " " .. table.concat(kinds, ","))
end
function expect_that(ok, message) if not ok then error(message, 2) end end
function eq_that(actual, wanted, message)
  if actual ~= wanted then error(message .. ": got " .. tostring(actual) .. ", wanted " .. tostring(wanted), 2) end
end
-- Pops with every field a card and a row read.
function make_pop(kind, workers, dependents, food, mood)
  return {kind = kind, culture = "ulaid", religion = "christianity", workers = workers, dependents = dependents,
    employed = workers, unemployed = 0, food_days = food, necessities = 1000, niceties = 0, luxuries = 0, satisfaction = mood,
    births = 0, deaths = 0, basic_housing = 0, makeshift_housing = 0, crowding_pm = 0}
end
"#;

/// The place `cards` with five pops (peasant 40 people, monk 5, peasant 120, noble 10, monk 5) and its fourth building the one with the
/// most positions filled and a wage of 3, as revision 1; revisions 2 and 3 have it with no monks.
pub(super) const PANEL_FIXTURE: &str = r#"
VIEWS[1].cards.pops = {
  make_pop("peasant", 30, 10, 50, 5), make_pop("clergy", 3, 2, 300, -2), make_pop("peasant", 100, 20, 20, 9),
  make_pop("noble", 5, 5, 90, 1), make_pop("clergy", 4, 1, 200, 3),
}
VIEWS[1].cards.buildings[4].filled = 99
VIEWS[1].cards.buildings[4].wage = 3000
do
  local no_monks = {}
  for key, value in pairs(VIEWS[1].cards) do no_monks[key] = value end
  no_monks.pops = {make_pop("peasant", 30, 10, 50, 5), make_pop("peasant", 100, 20, 20, 9)}
  VIEWS[2].cards = no_monks
  VIEWS[3] = VIEWS[2]
end
"#;

/// A rig on the shared panel fixture at 1800 by 900 points.
pub(super) fn panel_rig(steps: &[&str]) -> Rig {
    rig_with_prelude_at(
        &format!("{PANEL_BARS}\n{PANEL_FIXTURE}"),
        steps,
        1800,
        900,
        2,
    )
}

/// The last note that starts with `prefix`.
pub(super) fn pnote(rig: &Rig, prefix: &str) -> String {
    notes(rig)
        .into_iter()
        .rev()
        .find(|line| line.starts_with(prefix))
        .unwrap_or_else(|| panic!("no note {prefix}: {:?}", notes(rig)))
}

/// The note `{name} x y` as a point.
pub(super) fn ppoint(rig: &Rig, name: &str) -> (f64, f64) {
    let line = pnote(rig, &format!("{name} "));
    let mut parts = line[name.len() + 1..].split_whitespace();
    (
        parts.next().unwrap().parse().unwrap(),
        parts.next().unwrap().parse().unwrap(),
    )
}

/// The centre of the picker row labelled `label`, as the last `announce_ppicker` marked it.
pub(super) fn ppick(rig: &Rig, label: &str) -> (f64, f64) {
    let prefix = format!("pick|{label}|");
    let line = pnote(rig, &prefix);
    let mut parts = line[prefix.len()..].split('|');
    (
        parts.next().unwrap().parse().unwrap(),
        parts.next().unwrap().parse().unwrap(),
    )
}

/// A click at a point and a frame at the rig's 1800 by 900.
pub(super) fn pclick_at(rig: &mut Rig, (x, y): (f64, f64)) {
    rig.feed(&[
        PointerEvent::Down(points(x, y)),
        PointerEvent::Up(points(x, y)),
    ]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
}

pub(super) fn pclick(rig: &mut Rig, name: &str) {
    let at = ppoint(rig, name);
    pclick_at(rig, at);
}

pub(super) fn ppick_click(rig: &mut Rig, label: &str) {
    let at = ppick(rig, label);
    pclick_at(rig, at);
}

fn notes(rig: &Rig) -> Vec<String> {
    rig.tables
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter_map(|value| match value {
            ConfigValue::String(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn tint_line(recorded: &[String], content: &str, colour: &str, fragment: &str) -> bool {
    let wanted = format!("tintline {content}|{colour}={fragment}");
    recorded.iter().any(|line| line == &wanted)
}

/// The lists' rows, in the order they were created or replaced, as text.
fn rows(rig: &Rig) -> Vec<String> {
    notes(rig)
        .into_iter()
        .filter_map(|line| line.strip_prefix("rows ").map(str::to_owned))
        .collect()
}

fn card_stacks(rig: &Rig) -> Vec<String> {
    notes(rig)
        .into_iter()
        .filter_map(|line| line.strip_prefix("cardstack ").map(str::to_owned))
        .collect()
}

fn look_point(rig: &Rig, key: &str) -> (f64, f64) {
    let prefix = format!("look {key} ");
    let line = notes(rig)
        .into_iter()
        .rev()
        .find(|line| line.starts_with(&prefix))
        .unwrap_or_else(|| panic!("no look button {key}: {:?}", notes(rig)));
    let mut parts = line[prefix.len()..].split_whitespace();
    let x = parts.next().unwrap().parse::<f64>().unwrap();
    let y = parts.next().unwrap().parse::<f64>().unwrap();
    (x + 13.0, y + 15.0)
}

fn click_look(rig: &mut Rig, key: &str) {
    let (x, y) = look_point(rig, key);
    rig.feed(&[
        PointerEvent::Down(points(x, y)),
        PointerEvent::Up(points(x, y)),
    ]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
}

fn tab_point(rig: &Rig, key: &str) -> (f64, f64) {
    let prefix = format!("tab {key} ");
    let line = notes(rig)
        .into_iter()
        .rev()
        .find(|line| line.starts_with(&prefix))
        .unwrap_or_else(|| panic!("no tab {key}: {:?}", notes(rig)));
    let mut parts = line[prefix.len()..].split_whitespace();
    let x = parts.next().unwrap().parse().unwrap();
    let y = parts.next().unwrap().parse().unwrap();
    (x, y)
}

fn click_tab(rig: &mut Rig, key: &str) {
    click_tab_at(rig, key, (1800, 900));
}

/// Clicks the tab `key` and delivers a frame at the window size `(width, height)`.
fn click_tab_at(rig: &mut Rig, key: &str, (width, height): (u32, u32)) {
    let (x, y) = tab_point(rig, key);
    rig.feed(&[
        PointerEvent::Down(points(x, y)),
        PointerEvent::Up(points(x, y)),
    ]);
    // A frame at the rig's own size, so that the pointer is dispatched without the window being resized.
    rig.deliver_fixture_frame_at(width, height, 2);
}

const LOCATION_ROWS: &str = "people@1:left:#c9932e;stripe=-;icon=-;bar=38,255,nil|120 @1:left:-,people@23:left:#92ddea,80 @223:left:-,workers@239:left:#92ddea;stripe=-;icon=-|40 @1:left:-,dependents@17:left:#92ddea,2 @238:left:-,births@248:left:#92ddea;stripe=-;icon=-|1 @1:left:-,deaths@11:left:#92ddea;stripe=-;icon=-|food for the year@1:left:#92ddea,—@293:right:-;stripe=-;icon=-;bar=110,173,0|housing@1:left:#c9932e;stripe=-;icon=-;bar=44,249,nil|basic@1:left:#92ddea,80@269:right:-,/100@293:right:-;stripe=-;icon=-;bar=72,40,0.8|makeshift@1:left:#92ddea,10@275:right:-,/20@293:right:-;stripe=-;icon=-;bar=72,40,0.5|crowding@1:left:#92ddea,50%@293:right:-;stripe=-;icon=-|land and storage@1:left:#c9932e;stripe=-;icon=-;bar=93,200,nil|building land@1:left:#92ddea,4200@243:right:-,/24200 m²@293:right:-;stripe=-;icon=-;bar=73,40,0.17355371900826|storage@1:left:#92ddea,5400@247:right:-,/86400 L@293:right:-;stripe=-;icon=-;bar=72,40,0.0625|lost to overflow@1:left:#92ddea,0@293:right:-;stripe=-;icon=-|weather@1:left:#c9932e;stripe=-;icon=-;bar=45,248,nil|market@1:left:#c9932e;stripe=-;icon=-;bar=39,254,nil|good@16:left:#92ddea,price@212:right:#92ddea,base@238:right:#92ddea,buy/sell@246:left:#9a927e;stripe=-;icon=-|oats@16:left:#92ddea,100@212:right:-,100@238:right:-;stripe=-;icon=goods/oats;bar=246,46,nil|ale@16:left:#92ddea,2.5@212:right:-,2@238:right:-;stripe=-;icon=goods/ale;bar=246,46,nil";
const NOBODY_ROWS: &str = "people@1:left:#c9932e;stripe=-;icon=-;bar=38,255,nil|0 @1:left:-,people@11:left:#92ddea,0 @229:left:-,workers@239:left:#92ddea;stripe=-;icon=-|0 @1:left:-,dependents@11:left:#92ddea,0 @238:left:-,births@248:left:#92ddea;stripe=-;icon=-|0 @1:left:-,deaths@11:left:#92ddea;stripe=-;icon=-|food for the year@1:left:#92ddea,—@293:right:-;stripe=-;icon=-;bar=110,173,0|housing@1:left:#c9932e;stripe=-;icon=-;bar=44,249,nil|basic@1:left:#92ddea,0@281:right:-,/0@293:right:-;stripe=-;icon=-;bar=72,40,0|makeshift@1:left:#92ddea,0@281:right:-,/0@293:right:-;stripe=-;icon=-;bar=72,40,0|crowding@1:left:#92ddea,0%@293:right:-;stripe=-;icon=-|land and storage@1:left:#c9932e;stripe=-;icon=-;bar=93,200,nil|building land@1:left:#92ddea,0@267:right:-,/0 m²@293:right:-;stripe=-;icon=-;bar=73,40,0|storage@1:left:#92ddea,0@271:right:-,/0 L@293:right:-;stripe=-;icon=-;bar=72,40,0|lost to overflow@1:left:#92ddea,0@293:right:-;stripe=-;icon=-|weather@1:left:#c9932e;stripe=-;icon=-;bar=45,248,nil|market@1:left:#c9932e;stripe=-;icon=-;bar=39,254,nil|good@16:left:#92ddea,price@212:right:#92ddea,base@238:right:#92ddea,buy/sell@246:left:#9a927e;stripe=-;icon=-";

fn card_run(recorded: &[String], colour: &str, value: &str) -> bool {
    let wanted = format!("{colour}={value}");
    recorded.iter().any(|line| {
        line.strip_prefix("cardrun ")
            .is_some_and(|run| run.splitn(3, ' ').nth(2) == Some(wanted.as_str()))
    })
}

fn card_run_at(recorded: &[String], x: u32, y: u32, colour: &str, value: &str) -> bool {
    recorded
        .iter()
        .any(|line| line == &format!("cardrun {x} {y} {colour}={value}"))
}

// ---------------------------------------------------------------------------------------------
// The map-mode buttons (milestone 9, slice 8)
// ---------------------------------------------------------------------------------------------

/// The last announced rectangle `[x, y, width, height]`, in whole window points, of the button `key`.
fn bar_button(rig: &Rig, key: &str) -> [i64; 4] {
    let prefix = format!("bar {key} ");
    let line = notes(rig)
        .into_iter()
        .rev()
        .find(|line| line.starts_with(&prefix))
        .unwrap_or_else(|| panic!("no bar button {key}: {:?}", notes(rig)));
    let numbers: Vec<i64> = line[prefix.len()..]
        .split_whitespace()
        .map(|part| part.parse().unwrap())
        .collect();
    [numbers[0], numbers[1], numbers[2], numbers[3]]
}

fn point_value(value: i64) -> f64 {
    f64::from(i32::try_from(value).expect("fixture window coordinates fit in i32"))
}

/// The map-mode bar (milestone 9, slice 12a) at 2 points a pixel, where `bar` is its top-left corner: the bar is 55 UI pixels wide (5
/// padding, three buttons of 13 with 3 between, 5 padding) and 19 tall, so 110 by 38 points. Its buttons are 13 by 15 pixels, the first
/// at the bar's `x + 5 P`, the three a button and 3 pixels apart, all at the bar's `y + 2 P`.
fn assert_mode_bar_at(rig: &Rig, bar: [i64; 2]) {
    const P: i64 = 2;
    for (index, key) in ["layers", "stockpile", "yield", "elevation", "fertility"]
        .iter()
        .enumerate()
    {
        let index = i64::try_from(index).unwrap();
        assert_eq!(
            bar_button(rig, key),
            [
                bar[0] + (5 + index * 16) * P,
                bar[1] + 2 * P,
                13 * P,
                15 * P
            ],
            "{key}"
        );
    }
}

fn press_bar(rig: &mut Rig, key: &str) {
    let rect = bar_button(rig, key);
    let point = (
        point_value(rect[0]) + point_value(rect[2]) / 2.0,
        point_value(rect[1]) + point_value(rect[3]) / 2.0,
    );
    rig.feed(&[
        PointerEvent::Down(points(point.0, point.1)),
        PointerEvent::Up(points(point.0, point.1)),
    ]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
}

fn ledger_origin(rig: &Rig) -> (f64, f64) {
    let line = notes(rig)
        .into_iter()
        .rev()
        .find(|line| line.starts_with("ledger_origin "))
        .expect("the ledger content origin");
    let mut values = line["ledger_origin ".len()..].split_whitespace();
    (
        values.next().unwrap().parse().unwrap(),
        values.next().unwrap().parse().unwrap(),
    )
}

fn click_ledger_row(rig: &mut Rig, row: usize, width: u32, height: u32) {
    const P: f64 = 2.0;
    let (x, y) = ledger_origin(rig);
    let row = f64::from(u32::try_from(row).expect("fixture rows fit in u32"));
    let point = (x + 20.0, y + (row - 0.5) * 13.0 * P);
    let key = rig
        .key_at(point.0, point.1)
        .expect("a published ledger row hit");
    assert!(key.contains("_row_"), "{key}");
    rig.feed(&[
        PointerEvent::Down(points(point.0, point.1)),
        PointerEvent::Up(points(point.0, point.1)),
    ]);
    rig.deliver_fixture_frame_at(width, height, 2);
}

/// As `click_ledger_row`, at `offset` points from the ledger's left edge.
fn click_ledger_row_at(rig: &mut Rig, row: usize, offset: f64, width: u32, height: u32) {
    const P: f64 = 2.0;
    let (x, y) = ledger_origin(rig);
    let row = f64::from(u32::try_from(row).expect("fixture rows fit in u32"));
    let point = (x + offset, y + (row - 0.5) * 13.0 * P);
    rig.feed(&[
        PointerEvent::Down(points(point.0, point.1)),
        PointerEvent::Up(points(point.0, point.1)),
    ]);
    rig.deliver_fixture_frame_at(width, height, 2);
}

mod cards;
pub(crate) mod character_pop;
pub(crate) mod character_relations;
pub(crate) mod characters;
mod contracts;
mod culture_window;
mod demography_and_food;
mod detail_and_layout;
mod food_kcal_checks;
mod go_to;
mod ledger;
mod market_table;
mod mode_bar;
mod panel_layout_refresh;
mod place_names;
mod prefix;
mod rows;
mod scale_limits;
mod selectors_tabs;
mod tooltips;
