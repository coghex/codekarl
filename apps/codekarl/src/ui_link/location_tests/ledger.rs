use super::*;
use ck_lua::HostFunction;
use ck_window::ScrollUnit;
use std::sync::Arc;

fn scroll_lines(x: f64, y: f64, amount: i32) -> PointerEvent {
    PointerEvent::Scroll {
        position: points(x, y),
        amount: amount * 256,
        unit: ScrollUnit::Lines,
    }
}

pub(super) fn ledger_content_width(rig: &Rig) -> f64 {
    let line = notes(rig)
        .into_iter()
        .rev()
        .find(|line| line.starts_with("ledger "))
        .expect("the ledger geometry");
    let content = line.split("content=").nth(1).expect("the content geometry");
    content.split_whitespace().next().unwrap().parse().unwrap()
}

fn ledger_close_point(rig: &Rig) -> (f64, f64) {
    let line = notes(rig)
        .into_iter()
        .rev()
        .find(|line| line.starts_with("ledger_close "))
        .expect("the ledger close button");
    let mut values = line["ledger_close ".len()..].split_whitespace();
    (
        values.next().unwrap().parse().unwrap(),
        values.next().unwrap().parse().unwrap(),
    )
}

pub(super) fn shipped_place_fixture() -> (HostFunction, String) {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let scenario_dir = assets.join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&scenario_dir).expect("the shipped Ireland scenario");
    let (state, _) = crate::testing::shared_shipped_economy(0);
    let rules = crate::game::economy::load_rules(&assets)
        .expect("the economy rules load")
        .expect("the shipped economy rules exist");
    let ids: Vec<String> = scenario
        .locations
        .iter()
        .map(|location| location.id.clone())
        .collect();
    let land =
        crate::game::economy::land_counts(&scenario, &rules).expect("the shipped catchments load");
    let land_by_place = scenario
        .locations
        .iter()
        .zip(land)
        .map(|(location, counts)| (location.id.clone(), counts))
        .collect();
    let view = Arc::new(crate::game::view::build_with_land(
        Some(&rules),
        &state,
        &ids,
        &land_by_place,
        ck_sim::Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 0,
        },
    ));
    let cache = Arc::new(crate::game_api::ViewCache::default());
    cache.post(1, Arc::clone(&view));
    cache.post(2, view);
    let actual_place = crate::game_api::place_function(
        cache,
        crate::game_api::places_of(&scenario),
        crate::place_names::PlaceNameSetting::default(),
    );
    let escape_lua = |value: &str| value.replace('\\', "\\\\").replace('\'', "\\'");
    let place_rows = scenario
        .locations
        .iter()
        .map(|location| {
            let kind = &scenario.location_kinds.kinds[location.kind_index].id;
            format!(
                "{{id='{}', name='{}', kind='{}', size={}{} }}",
                escape_lua(&location.id),
                escape_lua(&location.name),
                escape_lua(kind),
                location.size,
                if location.abandoned {
                    ", state='abandoned'"
                } else {
                    ""
                }
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    (actual_place, place_rows)
}

fn assert_ledger_heading_and_place_tooltips(rig: &Rig) {
    let captured = notes(rig);
    for name in [
        "heading_name",
        "heading_people",
        "heading_food",
        "place_name",
        "place_people",
        "place_food",
    ] {
        assert!(
            captured
                .iter()
                .any(|line| line == &format!("tooltip_kind {name} lockable")),
            "ledger {name} remains lockable: {captured:?}"
        );
    }
    assert!(
        captured
            .iter()
            .any(|line| line.starts_with("tooltip heading_food title=food for the year|")),
        "the ledger food heading opens the food-for-the-year explanation: {captured:?}"
    );
    assert!(
        captured
            .iter()
            .any(|line| line.starts_with("tooltip place_name title=Rowan|")),
        "the place-name cell opens that place's location content: {captured:?}"
    );
    assert!(
        captured.iter().any(|line| line == "ledger_food_1125_ok"),
        "ledger food cell and tooltip must agree on 1.13 at 1125 pm: {captured:?}"
    );
    assert!(
        captured.iter().any(|line| {
            line.starts_with(
                "tooltip place_food title=food for the year|No food coverage recorded yet.|2.0 |",
            ) && line.contains("1.0 |")
                && line.ends_with(" part=3")
        }),
        "the place food cell opens the food breakdown with cell part 3: {captured:?}"
    );
}

fn hover_food_cell_after_delay(rig: &mut Rig, point: (f64, f64)) {
    let before = notes(rig);
    let people_tooltip_panels = before
        .iter()
        .filter(|line| line.starts_with("tooltip_panel_quad "))
        .count();
    assert!(
        people_tooltip_panels > 0,
        "the people tooltip was drawn: {before:?}"
    );
    rig.feed(&[PointerEvent::Move(points(point.0, point.1))]);
    for _ in 0..10 {
        rig.deliver_fixture_frame_at(1800, 900, 2);
    }
    let waiting = notes(rig);
    assert_eq!(
        waiting
            .iter()
            .filter(|line| line.starts_with("tooltip_panel_quad "))
            .count(),
        people_tooltip_panels,
        "moving from people to food does not draw a new tooltip before the restarted delay"
    );
    for _ in 0..25 {
        rig.deliver_fixture_frame_at(1800, 900, 2);
    }
    let opened = notes(rig);
    assert!(
        opened.iter().any(|line| line.starts_with("source ")
            && line.contains("No food coverage recorded yet.|2.0 |")
            && line.ends_with(" part=3")),
        "after the restarted delay, the real food-cell hover opens place_food: {opened:?}"
    );
    assert!(
        opened
            .iter()
            .filter(|line| line.starts_with("tooltip_panel_quad "))
            .count()
            > people_tooltip_panels,
        "the food tooltip is drawn after the restarted delay"
    );
}

// ---------------------------------------------------------------------------------------------
// The ledger's list bars (CK-295, slice L2)
// ---------------------------------------------------------------------------------------------

/// Observers for the list bar under the ledger's list: the bar the shipped script made, the rows it last gave the list (and the rows
/// it was given), the content class the last tooltip asked for, and where the picker's rows are.
const BAR_OBSERVERS: &str = r#"
local listbar_library = require("lib.listbar")
local real_listbar_new = listbar_library.new
bars_created = 0
listbar_library.new = function(spec)
  local created = real_listbar_new(spec)
  -- Only the ledger's bar: the location panel has bars of its own (CK-296).
  if spec.window.title ~= "ledger" then return created end
  bars_created = bars_created + 1
  bar_object = created
  local real_view = created.view
  function created:view(rows)
    local shown = real_view(self, rows)
    last_shown, last_given = shown, rows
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
function hit_centre(key)
  local kept = spy_hits[key]
  local offset = spy_offsets[kept.group] or {0, 0}
  local rect = kept.rects[1]
  return rect.x + offset[1] + rect.width / 2, rect.y + offset[2] + rect.height / 2
end
function announce_bar()
  local ox, oy = window_objects.ledger:content_origin()
  for name, control in pairs({filter = bar_object.filter_button, sort = bar_object.sort_button}) do
    local width, height = control:size()
    note(string.format("bar_%s %g %g", name, ox + control.x + width / 2, oy + control.y + height / 2))
    note(string.format("bar_%s_rect %g %g %g %g", name, control.x, control.y, width, height))
  end
  note(string.format("ledger_list rows=%d view=%d content=%d", list_object.rows, list_object.view_height,
    window_objects.ledger.content_height))
  note("bar_state ticks=" .. bar_object.ticks .. " sort=" .. tostring(bar_object.sort_index) .. " bars=" .. bars_created)
  note("count " .. tostring(bar_object.count.ck_test_text or ""))
  note("shown " .. #last_shown .. " of " .. #last_given .. " scroll=" .. list_object:scroll_position())
  local ids = {}
  for index, item in ipairs(last_shown) do ids[index] = item.place.id end
  note("shown_ids " .. table.concat(ids, ","))
end
function announce_picker()
  local picker = bar_object.picker
  local labels = {}
  for index, row in ipairs(picker.rows) do
    labels[index] = row.entry.label
    if row.key ~= nil then
      local x, y = hit_centre(row.key)
      note(string.format("pick|%s|%g|%g", row.entry.label, x, y))
    end
  end
  note("picker " .. picker.kind .. " " .. table.concat(labels, ","))
end
-- The people column of the list in order: the ones with a number must come first, in the given direction, then the ones without.
function check_people_order(descending)
  local items = list_object.items
  local without, with, previous = 0, 0, nil
  for index = 2, #items do
    local cell = items[index].cells[2]
    if cell == nil or cell.text == "abandoned" then
      without = without + 1
    else
      expect_that(without == 0, "a place without people is before one with")
      local value = tonumber(cell.text)
      if previous ~= nil then
        expect_that(descending and previous >= value or not descending and previous <= value, "people out of order at " .. index)
      end
      previous = value
      with = with + 1
    end
  end
  note("people_order with=" .. with .. " without=" .. without .. " first=" .. tostring(previous))
end
function expect_that(ok, message) if not ok then error(message, 2) end end
function eq_that(actual, wanted, message)
  if actual ~= wanted then error(message .. ": got " .. tostring(actual) .. ", wanted " .. tostring(wanted), 2) end
end
"#;

/// A rig on the shipped Ireland places (94 of them) with the ledger open on `tab` (`location` or `pops`); `steps` run, one per
/// `Opened`, after the ledger opened.
fn shipped_ledger_rig(tab: &str, steps: &[&str]) -> Rig {
    shipped_ledger_rig_with(tab, "", steps)
}

/// [`shipped_ledger_rig`] with `extra` Lua run before the shipped script.
fn shipped_ledger_rig_with(tab: &str, extra: &str, steps: &[&str]) -> Rig {
    let (actual_place, place_rows) = shipped_place_fixture();
    let setup = format!("place_data = {{{place_rows}}}; time(1, 1) announce_bars()");
    let mut all: Vec<&str> = vec![&setup];
    all.extend(steps);
    let prelude = format!("{BAR_OBSERVERS}\n{extra}");
    let script = script_with_prelude(&prelude, &all);
    let mut rig =
        Rig::new_fixture_body_with_functions(&script, vec![("actual_place", actual_place)]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    press_bar(&mut rig, tab);
    rig
}

/// The ids and names of the shipped places of one kind, in the scenario file's order.
fn shipped_places_of(kind: &str) -> Vec<(String, String)> {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let scenario = ck_map::load_scenario(assets.join("scenarios/ireland-768"))
        .expect("the shipped Ireland scenario");
    scenario
        .locations
        .iter()
        .filter(|location| scenario.location_kinds.kinds[location.kind_index].id == kind)
        .map(|location| (location.id.clone(), location.name.clone()))
        .collect()
}

fn note_with(rig: &Rig, prefix: &str) -> String {
    notes(rig)
        .into_iter()
        .rev()
        .find(|line| line.starts_with(prefix))
        .unwrap_or_else(|| panic!("no note {prefix}: {:?}", notes(rig)))
}

fn note_point(rig: &Rig, name: &str) -> (f64, f64) {
    let line = note_with(rig, &format!("{name} "));
    let mut parts = line[name.len() + 1..].split_whitespace();
    (
        parts.next().unwrap().parse().unwrap(),
        parts.next().unwrap().parse().unwrap(),
    )
}

/// The centre of the picker row labelled `label`, as the last `announce_picker` marked it.
fn pick_point(rig: &Rig, label: &str) -> (f64, f64) {
    let prefix = format!("pick|{label}|");
    let line = note_with(rig, &prefix);
    let mut parts = line[prefix.len()..].split('|');
    (
        parts.next().unwrap().parse().unwrap(),
        parts.next().unwrap().parse().unwrap(),
    )
}

fn click_point(rig: &mut Rig, (x, y): (f64, f64)) {
    rig.feed(&[
        PointerEvent::Down(points(x, y)),
        PointerEvent::Up(points(x, y)),
    ]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
}

fn click_pick(rig: &mut Rig, label: &str) {
    let at = pick_point(rig, label);
    click_point(rig, at);
}

fn click(rig: &mut Rig, name: &str) {
    let at = note_point(rig, name);
    click_point(rig, at);
}

fn shown_scroll(rig: &Rig) -> u32 {
    note_with(rig, "shown ")
        .rsplit("scroll=")
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

fn ledger_content_height(rig: &Rig) -> f64 {
    let line = notes(rig)
        .into_iter()
        .rev()
        .find(|line| line.starts_with("ledger "))
        .expect("the ledger geometry");
    let content = line.split("content=").nth(1).expect("the content geometry");
    content.split_whitespace().nth(1).unwrap().parse().unwrap()
}

mod filters_and_sorts;
mod rows_and_hover;
mod width_and_sites;

use self::filters_and_sorts::LEDGER_WIDTH_CHECKS;
