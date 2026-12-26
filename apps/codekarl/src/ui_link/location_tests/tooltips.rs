use super::*;
use crate::ui_link::widget_witness_tests::points;
use ck_window::PointerPosition;

#[test]
fn built_icon_buttons_and_tabs_have_their_spec_tooltip_labels() {
    let mut rig = rig(&[
        r#"time(1, 1); select_place('rowan', 'Rowan'); tabs_by_title.Rowan:select('pops', true)
for _, key in ipairs({"location", "pops"}) do note_tooltip("places_" .. key, bar_buttons[key].key) end
for _, key in ipairs({"location", "pops"}) do note_tooltip_kind("places_" .. key, bar_buttons[key].key) end
for _, key in ipairs({"stockpile", "yield", "elevation"}) do
  note_tooltip("mode_" .. key, mode_buttons[key].key); note_tooltip_kind("mode_" .. key, mode_buttons[key].key)
end
for _, key in ipairs({"rewind", "fast_forward"}) do note_tooltip("time_" .. key, time_buttons[key].key) end
for _, key in ipairs({"rewind", "fast_forward"}) do note_tooltip_kind("time_" .. key, time_buttons[key].key) end
for index = 1, 5 do note_tooltip("speed_" .. index, "speed_" .. index) end
for index = 1, 5 do note_tooltip_kind("speed_" .. index, "speed_" .. index) end
for _, key in ipairs({"cards", "rows"}) do note_tooltip("look_" .. key, look_buttons[key].key) end
for _, key in ipairs({"cards", "rows"}) do note_tooltip_kind("look_" .. key, look_buttons[key].key) end
note_tooltip("location_full", tabs_by_title.Rowan.buttons[1].key)
note_tooltip_kind("location_full", tabs_by_title.Rowan.buttons[1].key)
bar_buttons.location.on_click()
for index, tab in ipairs(tabs_by_title.ledger.items) do note_tooltip("ledger_" .. tab.key, tabs_by_title.ledger.buttons[index].key) end
for index, tab in ipairs(tabs_by_title.ledger.items) do note_tooltip_kind("ledger_" .. tab.key, tabs_by_title.ledger.buttons[index].key) end
announce_main_tooltips()"#,
        r#"time(1, 1, true); note_tooltip("time_pause", time_buttons.pause.key); note_tooltip_kind("time_pause", time_buttons.pause.key)"#,
        r#"note("location_tier " .. tabs_by_title.Rowan.tier); note_tooltip("location_short", tabs_by_title.Rowan.buttons[1].key); note_tooltip_kind("location_short", tabs_by_title.Rowan.buttons[1].key)"#,
    ]);
    rig.opened();
    let recorded = notes(&rig);
    assert_tooltip_labels(&recorded, BUILT_ICON_TOOLTIP_LABELS);
    assert_tooltip_modes(&recorded, BUILT_ICON_TOOLTIP_MODES);
    assert_tooltip_kinds(&recorded, BUILT_ICON_TOOLTIP_KINDS);
    assert!(
        recorded
            .iter()
            .any(|line| line.starts_with("tooltip location_full title=Rowan|"))
    );
    assert!(
        recorded
            .iter()
            .any(|line| line == "tooltip_kind location_full lockable")
    );

    rig.opened();
    assert!(
        notes(&rig)
            .iter()
            .any(|line| line == "tooltip time_pause play part=-")
    );
    assert!(
        notes(&rig)
            .iter()
            .any(|line| line == "tooltip_kind time_pause label")
    );

    rig.deliver_fixture_frame_at(640, 900, 2);
    rig.opened();
    let recorded = notes(&rig);
    assert!(
        recorded
            .iter()
            .any(|line| line == "location_tier 2" || line == "location_tier 3")
    );
    assert!(
        recorded
            .iter()
            .any(|line| line.starts_with("tooltip location_short title=Rowan|"))
    );
    assert!(
        recorded
            .iter()
            .any(|line| line == "tooltip_kind location_short lockable")
    );
}

const BUILT_ICON_TOOLTIP_LABELS: &[(&str, &str)] = &[
    ("places_location", "places"),
    ("places_pops", "pops"),
    ("time_rewind", "slower"),
    ("time_fast_forward", "faster"),
    ("speed_1", "speed 1"),
    ("speed_2", "speed 2"),
    ("speed_3", "speed 3"),
    ("speed_4", "speed 4"),
    ("speed_5", "speed 5"),
    ("look_cards", "cards"),
    ("look_rows", "list"),
    ("ledger_locations", "places"),
    ("ledger_pops", "pops"),
];

const BUILT_ICON_TOOLTIP_MODES: &[(&str, &str)] = &[
    ("mode_stockpile", "stockpile map"),
    ("mode_yield", "yield map"),
    ("mode_elevation", "elevation map"),
];

const BUILT_ICON_TOOLTIP_KINDS: &[(&str, &str)] = &[
    ("places_location", "label"),
    ("places_pops", "label"),
    ("time_rewind", "label"),
    ("time_fast_forward", "label"),
    ("speed_1", "label"),
    ("speed_2", "label"),
    ("speed_3", "label"),
    ("speed_4", "label"),
    ("speed_5", "label"),
    ("look_cards", "label"),
    ("look_rows", "label"),
    ("ledger_locations", "label"),
    ("ledger_pops", "label"),
    ("mode_stockpile", "lockable"),
    ("mode_yield", "lockable"),
    ("mode_elevation", "lockable"),
    ("date", "lockable"),
];

fn assert_tooltip_kinds(recorded: &[String], expected: &[(&str, &str)]) {
    for (name, kind) in expected {
        assert!(
            recorded
                .iter()
                .any(|line| line == &format!("tooltip_kind {name} {kind}")),
            "wrong source kind for {name}: {recorded:?}"
        );
    }
}

fn assert_tooltip_labels(recorded: &[String], expected: &[(&str, &str)]) {
    for (name, words) in expected {
        assert!(
            recorded
                .iter()
                .any(|line| line == &format!("tooltip {name} {words} part=-")),
            "missing {name}={words}: {recorded:?}"
        );
    }
}

fn assert_tooltip_modes(recorded: &[String], expected: &[(&str, &str)]) {
    for (name, title) in expected {
        assert!(
            recorded
                .iter()
                .any(|line| line.starts_with(&format!("tooltip {name} title={title}|"))),
            "missing {name} title={title}: {recorded:?}"
        );
    }
}

fn point_note(rig: &Rig, prefix: &str) -> (f64, f64) {
    let line = notes(rig)
        .into_iter()
        .find(|line| line.starts_with(prefix))
        .unwrap_or_else(|| panic!("no point note {prefix}: {:?}", notes(rig)));
    let mut values = line[prefix.len()..]
        .split_whitespace()
        .map(|value| value.parse::<f64>().unwrap());
    (values.next().unwrap(), values.next().unwrap())
}

#[test]
fn card_tooltip_dispatch_returns_herds_and_plain_pop_cards_stay_silent() {
    let mut rig = rig(&[r#"VIEWS[1].cards.buildings[1].herds = {
  {species = "cattle", head = 27, maximum = 36},
  {species = "pigs", head = 9, maximum = 12},
  {species = "sheep", head = 10, maximum = 20},
}
time(1, 1); select_place("cards", "Cards"); tabs_by_title.Cards:select("buildings", true)
local text = require("lib.text"); local real_set = text.set
text.set = function(line, value) real_set(line, value); if capture_tooltips then note("tooltip_text " .. value) end end
capture_tooltips = true
local P = require("lib.ui").P
local building = card_object.items[1]
local cattle_x = 5 + 4
local pigs_x = 5 + 11 + font.layout("27/36").width + 10
local left, top = card_object.origin_x + card_object.x, card_object.origin_y + card_object.y + card_object.tops[1]
note(string.format("cattle_point %g %g", left + cattle_x * P, top + 19 * P))
note(string.format("pigs_point %g %g", left + (pigs_x + 4) * P, top + 19 * P))
local cattle_count_right = 16 + font.layout("27/36").width
note(string.format("gap_point %g %g", left + (cattle_count_right + 3) * P, top + 19 * P))
local content, part = building.tooltip(cattle_x + 4, 19)
note("card_cattle_source title=" .. content.title .. " part=" .. tostring(part))
content, part = building.tooltip(pigs_x + 4, 19)
note("card_pigs_source title=" .. content.title .. " part=" .. tostring(part))"#]);
    rig.opened();

    let cattle = point_note(&rig, "cattle_point ");
    let pigs = point_note(&rig, "pigs_point ");
    assert!(
        rig.key_at(cattle.0, cattle.1).is_some(),
        "the cattle icon is inside its card hit key"
    );
    assert!(
        rig.key_at(pigs.0, pigs.1).is_some(),
        "the pig icon is inside its card hit key"
    );
    rig.feed(&[PointerEvent::Move(points(cattle.0, cattle.1))]);
    for _ in 0..22 {
        rig.deliver_fixture_frame_at(1800, 900, 2);
    }
    assert!(
        notes(&rig).iter().any(|line| line == "tooltip_text cattle"),
        "real card pointer dispatch should open the cattle tooltip without a Lua error: {:?}",
        notes(&rig)
    );
    assert!(
        notes(&rig)
            .iter()
            .any(|line| line == "card_cattle_source title=cattle part=cattle"),
        "the card provider returns cattle with the cattle part"
    );

    let before_pigs = notes(&rig).len();
    rig.feed(&[PointerEvent::Move(points(pigs.0, pigs.1))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    assert!(
        !notes(&rig)[before_pigs..]
            .iter()
            .any(|line| line == "tooltip_text pigs"),
        "changing species on one card restarts the delay"
    );
    for _ in 0..22 {
        rig.deliver_fixture_frame_at(1800, 900, 2);
    }
    assert!(
        notes(&rig)[before_pigs..]
            .iter()
            .any(|line| line == "tooltip_text pigs"),
        "the delayed card tooltip then changes to pigs"
    );
    assert!(
        notes(&rig)
            .iter()
            .any(|line| line == "card_pigs_source title=pigs part=pigs"),
        "the card provider returns pigs with the pigs part"
    );

    let before_gap = notes(&rig).len();
    let gap = point_note(&rig, "gap_point ");
    rig.feed(&[PointerEvent::Move(points(gap.0, gap.1))]);
    for _ in 0..22 {
        rig.deliver_fixture_frame_at(1800, 900, 2);
    }
    assert!(
        !notes(&rig)[before_gap..]
            .iter()
            .any(|line| line.starts_with("tooltip_text ")),
        "blank space after a herd count has no tooltip"
    );
}

#[test]
fn pop_card_tooltip_dispatch_opens_its_necessities_breakdown() {
    let mut rig = rig(&[
        r#"VIEWS[1].cards.pops[1].food_energy = {needs_recorded = true, meal_recorded = true,
  necessity_parts_pm = {900, 1000, 700, 1000}, necessity_weights_pm = {500, 100, 150, 250}}
time(1, 1); select_place("cards", "Cards"); tabs_by_title.Cards:select("pops", true)
local text = require("lib.text"); local real_set = text.set; local P = require("lib.ui").P
text.set = function(line, value)
  real_set(line, value)
  if capture_tooltips then
    note("tooltip_text " .. value)
    note(string.format("tooltip_right %s=%g", value, line.x + line.width * P))
  end
end
capture_tooltips = true
local left, top = card_object.origin_x + card_object.x, card_object.origin_y + card_object.y + card_object.tops[1]
note(string.format("pop_food_point %g %g", left + 40 * P, top + 36 * P))"#,
    ]);
    rig.opened();
    let pop = point_note(&rig, "pop_food_point ");
    assert!(
        rig.key_at(pop.0, pop.1).is_some(),
        "the pop card has a passive hit key"
    );
    rig.feed(&[PointerEvent::Move(points(pop.0, pop.1))]);
    for _ in 0..22 {
        rig.deliver_fixture_frame_at(1800, 900, 2);
    }
    let captured = notes(&rig);
    assert!(
        captured
            .iter()
            .any(|line| line.starts_with("tooltip_text food")),
        "the pop card's necessities bar opens its food breakdown: {captured:?}"
    );
    let right_of = |label: &str| {
        let prefix = format!("tooltip_right {label}=");
        captured
            .iter()
            .rev()
            .find_map(|line| line.strip_prefix(&prefix))
            .map(str::to_owned)
    };
    let r90 = right_of("90%").expect("90% rendered in met column");
    let r100 = right_of("100%").expect("100% rendered in met column");
    assert_eq!(r90, r100, "T2 met column right-aligns 90% and 100%");
    let r50 = right_of("50%").expect("50% rendered in weight column");
    let r10 = right_of("10%").expect("10% rendered in weight column");
    assert_eq!(r50, r10, "T2 weight column right-aligns 50% and 10%");
}

#[test]
fn pop_card_fields_route_to_their_shared_tooltips() {
    let mut rig = rig(
        &[r#"local anonymous, crew = table.unpack(VIEWS[1].cards.pops)
anonymous.characters, anonymous.away = 0, 0
crew.workers, crew.employed, crew.characters, crew.away = 51, 5, 44, 2
time(1, 1); select_place("cards", "Cards"); tabs_by_title.Cards:select("pops", true)
local function text(content)
  if content == nil then return "nil" end
  if content.title ~= nil then return "title=" .. content.title end
  local lines = {}
  for _, line in ipairs(content) do
    local chunks = {}
    if type(line) == "table" then
      for _, span in ipairs(line) do chunks[#chunks + 1] = type(span) == "table" and span.text or tostring(span) end
    else chunks[1] = tostring(line) end
    lines[#lines + 1] = table.concat(chunks)
  end
  if #lines == 13 then return lines[1] .. "|... 13 lines" end
  return table.concat(lines, "|")
end
local function tip(name, item, x, y)
  if type(item.tooltip) ~= "function" then note(name .. " <missing>"); return end
  local content, part = item.tooltip(x, y)
  note(name .. " " .. text(content) .. " part=" .. tostring(part or "-"))
end
local P = require("lib.ui").P
local pop = card_object.items[1]
note_tooltip_kind("pop_card_item", card_object.base .. "_item_" .. card_object.generation .. "_1")
local width = card_object.width // P
tip("pop_kind", pop, 20, 4)
tip("pop_culture", pop, 20, 15)
tip("pop_religion", pop, 17 + font.layout("ulaid · ").width + 1, 15)
tip("pop_size", pop, width - 12, 4)
tip("pop_sexes", pop, width - 35, 15)
tip("pop_ages", pop, 45, 28)
tip("pop_needs_word", pop, 12, 38)
tip("pop_necessities", pop, 40, 38)
local third = math.max(3, (width - 45) // 3)
tip("pop_niceties", pop, 36 + third, 38)
tip("pop_luxuries", pop, 36 + 2 * third, 38)
tip("pop_jobs", pop, 30, 49)
tip("pop_mood", pop, 80, 49)
tip("pop_food", pop, width - 10, 49)
tip("crew_jobs", card_object.items[2], 30, 49)
local lines = {}
for _, line in ipairs(require("lib.location").lines("pops", VIEWS[1].cards)) do
  if line:find("employed") or line:find("characters") or line:find("away") then lines[#lines + 1] = line end
end
note("crew_lines" .. table.concat(lines))
local employment_line = require("lib.location").employment_line
note("crew_row " .. employment_line(anonymous) .. "|" .. employment_line(crew))
local create_quad, bar = render.create_quad, {}
render.create_quad = function(spec)
  if spec.x == 23 * P and spec.y == 49 * P then bar[#bar + 1] = spec.width // P end
  return create_quad(spec)
end
card_object.items[2].draw(card_object.group, 0, 0, card_object.width)
render.create_quad = create_quad
note("crew_bar " .. table.concat(bar, "/"))
"#],
    );
    rig.opened();
    let captured = notes(&rig);
    for expected in [
        "pop_kind title=peasant part=kind",
        "pop_culture title=Ulaid part=culture",
        "pop_religion title=Christianity part=religion",
        "pop_size workers 108|dependents 72|births 2, deaths 1 part=size",
        "pop_sexes men 180, employed 0, free 0|women 0, employed 0, free 0 part=sexes",
        "pop_needs_word title=needs part=needs",
        "pop_necessities title=necessities part=necessities",
        "pop_niceties title=niceties part=niceties",
        "pop_luxuries title=luxuries part=luxuries",
        "pop_jobs employed 96|unemployed 12 part=jobs",
        "pop_mood title=satisfaction part=mood",
        "pop_food title=food for the year part=food_for_year",
    ] {
        assert!(
            captured.iter().any(|line| line == expected),
            "missing {expected}: {captured:?}"
        );
    }
    let crew = captured.iter().filter(|line| line.starts_with("crew_"));
    assert_eq!(
        crew.collect::<Vec<_>>(),
        [
            "crew_jobs employed 5|unemployed 0|characters 44|away 2 part=jobs",
            "crew_lines  employed: 96  unemployed: 12  employed: 5  unemployed: 0  characters: 44  away: 2",
            "crew_row employed 96, unemployed 12|employed 5, unemployed 0, characters 44, away 2",
            "crew_bar 26/26",
        ]
    );
    assert!(
        captured
            .iter()
            .any(|line| line == "tooltip_kind pop_card_item lockable"),
        "pop card fields remain lockable: {captured:?}"
    );
}

#[test]
fn storage_tooltip_shows_method_owner_limit_and_goods() {
    let mut rig = rig(&[r"local b = VIEWS[1].cards.buildings[1]
b.storage_method = 'raised_timber'; b.storage_owner_type = 'noble'
b.storage_receipt_limit_ml = 125000000; b.storage_owners = {{pop = 1, share_pm = 750}, {pop = 2, share_pm = 250}}
b.store_used_l = 20000; b.store_capacity_l = 250000
b.stock = {{good = 'oats', amount = 20, charged_ml = 700000, outside = false}}
time(1, 1); select_place('cards', 'Cards'); tabs_by_title.Cards:select('buildings', true)
local P = require('lib.ui').P
local width = card_object.width // P
local pw, sw = font.layout('positions').width, font.layout('storage').width
local count_width = font.layout('80/88').width
local room = width - (5 + pw + 4 + 4 + count_width + 12 + sw + 4 + 6)
local pb = room >= 34 and 24 or math.floor(room / 2)
local x = 5 + pw + 4 + pb + 4 + count_width + 12 + sw + 4
local content, part = card_object.items[1].tooltip(x + 1, 31)
note('storage part=' .. tostring(part))
for _, line in ipairs(content) do
  local chunks = {}; for _, span in ipairs(line) do chunks[#chunks + 1] = type(span) == 'table' and span.text or tostring(span) end
  note('storage ' .. table.concat(chunks))
end"]);
    rig.opened();
    let captured = notes(&rig);
    for expected in [
        "storage part=store_bar",
        "storage used 20.00 / 250.00 m³",
        "storage keepers admit up to 125.00 m³",
        "storage method raised timber",
        "storage owner type noble",
        "storage pop 1 · 75.0%",
        "storage pop 2 · 25.0%",
        "storage oats 20",
    ] {
        assert!(
            captured.iter().any(|line| line == expected),
            "missing {expected}: {captured:?}"
        );
    }
}

#[test]
fn building_card_fields_route_to_their_shared_tooltips() {
    let mut rig = rig(&[r#"VIEWS[1].cards.buildings[1].herds = {
  {species = "cattle", head = 27, maximum = 36},
  {species = "pigs", head = 9, maximum = 12},
  {species = "sheep", head = 10, maximum = 20},
}

time(1, 1); select_place("cards", "Cards"); tabs_by_title.Cards:select("buildings", true)
local function text(content)
  if content == nil then return "nil" end
  if content.title ~= nil then return "title=" .. content.title end
  local lines = {}
  for _, line in ipairs(content) do
    local chunks = {}
    if type(line) == "table" then
      for _, span in ipairs(line) do chunks[#chunks + 1] = type(span) == "table" and span.text or tostring(span) end
    else chunks[1] = tostring(line) end
    lines[#lines + 1] = table.concat(chunks)
  end
  if #lines == 13 then return lines[1] .. "|... 13 lines" end
  return table.concat(lines, "|")
end
local function tip(name, item, x, y)
  if type(item.tooltip) ~= "function" then note(name .. " <missing>"); return end
  local content, part = item.tooltip(x, y)
  note(name .. " " .. text(content) .. " part=" .. tostring(part or "-"))
end
local P = require("lib.ui").P
local building = card_object.items[1]
note_tooltip_kind("building_card_item", card_object.base .. "_item_" .. card_object.generation .. "_1")
local width = card_object.width // P
local positions_width, storage_width = font.layout("positions").width, font.layout("storage").width
local count = "80/88"
local count_width = font.layout(count).width
local fixed = 5 + positions_width + 4 + 4 + count_width + 12 + storage_width + 4 + 6
local room = width - fixed
local positions_bar_width = room >= 34 and 24 or math.floor(room / 2)
local positions_bar_x = 5 + positions_width + 4
local count_x = positions_bar_x + positions_bar_width + 4
local storage_x = count_x + count_width + 12
local storage_bar_x = storage_x + storage_width + 4
tip("building_kind", building, 20, 4)
local wage_text = "offers"
local wage_left = width - 5 - font.layout(wage_text).width
tip("building_wage_value", building, wage_left + 1, 4)
local method_x = 17 + font.layout("subsistence farm").width + 4
tip("building_method_one", building, method_x + 1, 4)
tip("building_housing", building, width - 28, 15)
tip("building_positions_word", building, 10, 26)
tip("building_positions_bar", building, positions_bar_x + positions_bar_width // 2, 31)
tip("building_positions_count", building, count_x + 1, 26)
tip("building_storage_word", building, storage_x + 1, 26)
tip("building_storage_bar", building, storage_bar_x + 1, 31)
tip("building_herd_icon", building, 9, 19)
tip("building_herd_count", building, 20, 19)
local pigs_x = 5 + 11 + font.layout("27/36").width + 10
tip("building_pigs_icon", building, pigs_x + 2, 19)
tip("building_pigs_count", building, pigs_x + 12, 19)"#]);
    rig.opened();
    let captured = notes(&rig);
    for expected in [
        "building_kind title=subsistence farm part=kind",
        "building_wage_value peasant labour: 3.2 per month part=wage",
        "building_method_one title=methods part=methods",
        "building_housing title=housing part=housing",
        "building_positions_word title=position part=positions",
        "building_positions_bar filled 80|open 8 part=staff_bar",
        "building_positions_count filled 80|open 8 part=staff_count",
        "building_storage_word title=storage part=storage",
        "building_storage_bar used 6400 L of 8000 L part=store_bar",
        "building_herd_icon title=cattle part=cattle",
        "building_herd_count cattle 27 of 36 part=cattle",
        "building_pigs_icon title=pigs part=pigs",
        "building_pigs_count pigs 9 of 12 part=pigs",
    ] {
        assert!(
            captured.iter().any(|line| line == expected),
            "missing {expected}: {captured:?}"
        );
    }
    assert!(
        captured
            .iter()
            .any(|line| line == "tooltip_kind building_card_item lockable"),
        "building card fields remain lockable: {captured:?}"
    );
}

#[test]
fn building_card_hover_restarts_when_moving_from_term_to_its_bar() {
    let mut rig = rig(&[
        r#"time(1, 1); select_place("cards", "Cards"); tabs_by_title.Cards:select("buildings", true)
local text = require("lib.text"); local real_set = text.set
text.set = function(line, value) real_set(line, value); if capture_tooltips then note("tooltip_text " .. value) end end
capture_tooltips = true
local P = require("lib.ui").P
local item = card_object.items[1]
local positions_width, storage_width = font.layout("positions").width, font.layout("storage").width
local building = VIEWS[1].cards.buildings[1]
local count_width = font.layout(building.filled .. "/" .. (building.filled + building.open)).width
local W = card_object.width // P
local R = W - (5 + positions_width + 4 + 4 + count_width + 12 + storage_width + 4 + 6)
local positions_bar_width = R >= 34 and 24 or math.floor(R / 2)
local left, top = card_object.origin_x + card_object.x, card_object.origin_y + card_object.y + card_object.tops[1]
note(string.format("positions_point %g %g", left + (5 + positions_width // 2) * P, top + 26 * P))
note(string.format("positions_bar_point %g %g", left + (5 + positions_width + 4 + positions_bar_width // 2) * P, top + 31 * P))"#,
    ]);
    rig.opened();

    let positions = point_note(&rig, "positions_point ");
    let positions_bar = point_note(&rig, "positions_bar_point ");
    assert!(rig.key_at(positions.0, positions.1).is_some());
    assert!(rig.key_at(positions_bar.0, positions_bar.1).is_some());
    rig.feed(&[PointerEvent::Move(points(positions.0, positions.1))]);
    for _ in 0..22 {
        rig.deliver_fixture_frame_at(1800, 900, 2);
    }
    assert!(
        notes(&rig)
            .iter()
            .any(|line| line == "tooltip_text position"),
        "the positions explanation appears after its hover delay: {:?}",
        notes(&rig)
    );

    let before_bar = notes(&rig).len();
    rig.feed(&[PointerEvent::Move(points(positions_bar.0, positions_bar.1))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    assert!(
        !notes(&rig)[before_bar..]
            .iter()
            .any(|line| line == "tooltip_text 80"),
        "moving from the term to its class bar restarts the tooltip delay"
    );
    for _ in 0..22 {
        rig.deliver_fixture_frame_at(1800, 900, 2);
    }
    assert!(
        notes(&rig)[before_bar..]
            .iter()
            .any(|line| line == "tooltip_text 80"),
        "the staff class appears after the restarted delay: {:?}",
        notes(&rig)
    );
}

#[test]
fn a_changed_tooltip_delay_is_used_by_the_next_shipped_tooltip() {
    let directory = crate::testing::Dir::new();
    let config_path = directory.0.join("config.toml");
    std::fs::write(&config_path, "").expect("write isolated config");
    let config = crate::config::load(&config_path).expect("load isolated config");
    let settings = crate::settings::Runtime::new(&config, None).expect("settings runtime");
    let mut rig = rig_with_settings(
        &[
            r#"local text = require("lib.text"); local real_set = text.set
text.set = function(line, value) real_set(line, value); if capture_tooltips then note("tooltip_text " .. value) end end
capture_tooltips = true
settings.set("ui.tooltips.delay", 1.5); time(1, 1); announce_main_tooltips()"#,
        ],
        settings.extension(),
    );
    rig.opened();

    let recorded = notes(&rig);
    let hit = recorded
        .iter()
        .find_map(|line| line.strip_prefix("date_hit "))
        .expect("the shipped UI publishes the date tooltip hit region");
    let rect = hit
        .split_whitespace()
        .map(|value| value.parse::<f64>().expect("numeric date hit bound"))
        .collect::<Vec<_>>();
    let point = (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
    rig.feed(&[PointerEvent::Move(points(point.0, point.1))]);
    for _ in 0..24 {
        rig.deliver_fixture_frame_at(1800, 900, 2);
    }
    assert!(
        !notes(&rig).iter().any(|line| line == "tooltip_text date"),
        "the changed delay has not elapsed after 24 frame updates"
    );
    for _ in 0..100 {
        rig.deliver_fixture_frame_at(1800, 900, 2);
    }
    assert!(
        notes(&rig).iter().any(|line| line == "tooltip_text date"),
        "the shipped tooltip appears after the delay measured by frame updates"
    );
}

#[test]
fn a_changed_disabled_tooltip_lock_never_locks_the_next_shipped_tooltip() {
    let directory = crate::testing::Dir::new();
    let config_path = directory.0.join("config.toml");
    std::fs::write(&config_path, "").expect("write isolated config");
    let config = crate::config::load(&config_path).expect("load isolated config");
    let settings = crate::settings::Runtime::new(&config, None).expect("settings runtime");
    let mut rig = rig_with_settings(
        &[
            r#"local text = require("lib.text"); local real_set = text.set
        local real_destroy = text.destroy
text.set = function(line, value)
  line.ck_date = value == "date"
  real_set(line, value)
  if capture_tooltips then note("tooltip_text " .. value) end
end
text.destroy = function(line)
  if line.ck_date then note("tooltip_destroy date") end
  return real_destroy(line)
end
capture_tooltips = true
settings.set("ui.tooltips.lock", "disabled"); time(1, 1); announce_main_tooltips()"#,
        ],
        settings.extension(),
    );
    rig.opened();
    rig.feed(&[PointerEvent::Move(main_date_pointer(&rig))]);
    for _ in 0..100 {
        rig.deliver_fixture_frame_at(1800, 900, 2);
    }
    assert!(notes(&rig).iter().any(|line| line == "tooltip_text date"));
    rig.feed(&[PointerEvent::Move(points(1700.0, 800.0))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    assert!(
        notes(&rig)
            .iter()
            .any(|line| line == "tooltip_destroy date"),
        "a tooltip with locking disabled is destroyed when its hover ends"
    );
}

#[test]
fn a_changed_tooltip_lock_timer_locks_the_next_shipped_tooltip_at_the_new_time() {
    let directory = crate::testing::Dir::new();
    let config_path = directory.0.join("config.toml");
    std::fs::write(&config_path, "").expect("write isolated config");
    let config = crate::config::load(&config_path).expect("load isolated config");
    let settings = crate::settings::Runtime::new(&config, None).expect("settings runtime");
    let mut rig = rig_with_settings(
        &[
            r#"local text = require("lib.text"); local real_set = text.set
text.set = function(line, value) real_set(line, value); if capture_tooltips then note("tooltip_text " .. value) end end
capture_tooltips = true
settings.set("ui.tooltips.lock_timer", 0.3); time(1, 1); announce_main_tooltips()"#,
        ],
        settings.extension(),
    );
    rig.opened();
    rig.feed(&[PointerEvent::Move(main_date_pointer(&rig))]);
    for _ in 0..70 {
        rig.deliver_fixture_frame_at(1800, 900, 2);
    }
    assert!(notes(&rig).iter().any(|line| line == "tooltip_text date"));
    assert_eq!(tooltip_panel_count(&rig), 1, "the date tooltip opened");

    rig.feed(&[PointerEvent::Move(points(1700.0, 800.0))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    assert_eq!(
        tooltip_panel_count(&rig),
        1,
        "the tooltip stays open after the changed lock timer expires"
    );
}

fn main_date_pointer(rig: &Rig) -> PointerPosition {
    let hit = notes(rig)
        .into_iter()
        .find_map(|line| line.strip_prefix("date_hit ").map(str::to_owned))
        .expect("the shipped UI publishes the date tooltip hit region");
    let rect = hit
        .split_whitespace()
        .map(|value| value.parse::<f64>().expect("numeric date hit bound"))
        .collect::<Vec<_>>();
    points(rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0)
}

fn tooltip_panel_count(rig: &Rig) -> usize {
    rig.harness
        .bridge
        .hit_regions()
        .expect("published hit regions")
        .regions()
        .iter()
        .filter(|region| region.key().starts_with("tooltip_panel_"))
        .count()
}

#[test]
fn the_date_and_yield_map_mode_use_their_glossary_explanations() {
    let mut rig = rig(&["time(1, 1) announce_main_tooltips()"]);
    rig.opened();
    let captured = notes(&rig);
    assert!(
        captured
            .iter()
            .any(|line| line.starts_with("tooltip date title=date|")),
        "{captured:?}"
    );
    assert!(
        captured
            .iter()
            .any(|line| line.starts_with("tooltip yield title=yield map|")),
        "{captured:?}"
    );
    let hit = captured
        .iter()
        .find_map(|line| line.strip_prefix("date_hit "))
        .expect("main.lua publishes the date readout hit region");
    let rect = hit
        .split_whitespace()
        .map(|value| value.parse::<f64>().expect("numeric date hit bound"))
        .collect::<Vec<_>>();
    assert_eq!(rect.len(), 4, "{hit}");
    let date_point = (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
    assert_eq!(
        rig.key_at(date_point.0, date_point.1).as_deref(),
        Some("date_readout"),
        "the date's own hit rectangle routes to its explanation key"
    );
}

#[test]
fn location_tab_words_and_place_tab_open_their_sources_without_a_window_title() {
    let mut rig = rig(&["time(1, 1) select_place('rowan', 'Rowan'); announce_location_tooltips()"]);
    rig.opened();
    let captured = notes(&rig);
    assert!(
        captured
            .iter()
            .any(|line| line.starts_with("tooltip people_word title=population|")),
        "{captured:?}"
    );
    assert!(
        captured
            .iter()
            .any(|line| line
                .starts_with("tooltip people_number peasants 120|workers 80, dependents 40")),
        "{captured:?}"
    );
    assert!(
        captured
            .iter()
            .any(|line| line
                .starts_with("tooltip food_number peasants 120|workers 80, dependents 40")),
        "{captured:?}"
    );
    assert!(
        captured.iter().any(|line| line == "tooltip title <none>"),
        "{captured:?}"
    );
    assert!(
        captured
            .iter()
            .any(|line| line.starts_with("tooltip location_tab title=Rowan|")),
        "{captured:?}"
    );
    for name in [
        "location_tab",
        "people_word",
        "people_number",
        "food_number",
    ] {
        assert!(
            captured
                .iter()
                .any(|line| line == &format!("tooltip_kind {name} lockable")),
            "{name} stays lockable: {captured:?}"
        );
    }
    let mut tab_kinds = captured
        .iter()
        .filter(|line| line.starts_with("tooltip_kind tab_"));
    assert!(
        tab_kinds.clone().count() > 0,
        "tab kinds were captured: {captured:?}"
    );
    assert!(
        tab_kinds.all(|line| line.ends_with(" lockable")),
        "all location tab cells stay lockable: {captured:?}"
    );
    let expected = [
        ("tab_1_1", "title=population|"),
        ("tab_2_1", "peasants 120|"),
        ("tab_2_2", "title=population|"),
        ("tab_2_3", "peasants 120|"),
        ("tab_2_4", "title=worker|"),
        ("tab_3_2", "title=dependent|"),
        ("tab_5_1", "title=food for the year|"),
        ("tab_6_1", "title=housing|"),
        ("tab_7_1", "title=basic housing|"),
        ("tab_7_2", "basic "),
        ("tab_8_1", "title=makeshift housing|"),
        ("tab_8_2", "basic "),
        ("tab_9_1", "title=crowding|"),
        ("tab_9_2", "people "),
        ("tab_11_1", "title=building land|"),
        ("tab_11_2", "in use "),
        ("tab_12_1", "title=storage|"),
        ("tab_12_2", "pops "),
        ("tab_13_1", "title=overflow|"),
        ("tab_13_2", "nothing lost"),
    ];
    for (name, expected) in expected {
        assert!(
            captured
                .iter()
                .any(|line| line.starts_with(&format!("tooltip {name} {expected}"))),
            "{name} must route to {expected}: {captured:?}"
        );
    }
}

#[test]
fn housing_figure_keeps_the_place_class_source_and_number_tints() {
    let mut rig = rig(&[
        r"colour_watch = true; time(1, 1); select_place('rowan', 'Rowan')
local rows = require('lib.location').rows(require('lib.location').lines('location', game.place('rowan', 1), 266), 266)
local found = false
for _, row in ipairs(rows) do
  if type(row) == 'table' and row.cells[1] and row.cells[1].text == 'basic' then
    local content = row.tooltip(0, 0, 2)
    assert(content ~= nil, 'basic figure has the housing source')
    found = true
  end
end
assert(found, 'basic housing row')",
    ]);
    rig.opened();
    let recorded = notes(&rig);
    assert!(
        tint_line(&recorded, "makeshift", "#92ddea", "makeshift"),
        "{recorded:?}"
    );
    assert!(tint_line(&recorded, "10", "#5fb35a", "10"), "{recorded:?}");
    assert!(tint_line(&recorded, "/20", "#ece3cb", "/"), "{recorded:?}");
    assert!(tint_line(&recorded, "/20", "#5fb35a", "20"), "{recorded:?}");
}

#[test]
fn ledger_pop_row_explains_its_kind_and_uses_its_size_and_place_cells() {
    let mut rig = rig(&[
        "time(1, 1) announce_bars()",
        "announce_ledger()",
        "announce_ledger_tabs()",
        "announce_ledger_pop_tips()",
    ]);
    rig.opened();
    press_bar(&mut rig, "location");
    rig.opened();
    rig.opened();
    click_tab(&mut rig, "pops");
    rig.opened();
    let captured = notes(&rig);
    assert!(
        captured
            .iter()
            .any(|line| line.starts_with("tooltip pop_icon title=")),
        "the row's icon explains the pop kind: {captured:?}"
    );
    assert!(
        captured
            .iter()
            .any(|line| line == "tooltip_kind pop_icon lockable"),
        "ledger pop rows remain lockable: {captured:?}"
    );
    assert!(
        captured
            .iter()
            .any(|line| line.starts_with("tooltip pop_kind title=")),
        "the kind and culture cell explains the pop kind: {captured:?}"
    );
    let size = captured
        .iter()
        .find(|line| line.starts_with("tooltip pop_size workers "))
        .expect("the size cell opens the selected pop's workers and dependents");
    let numbers = |line: &str| -> Vec<u32> {
        line.split(|character: char| !character.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .filter_map(|part| part.parse().ok())
            .collect()
    };
    let size_numbers = numbers(size);
    let total = captured
        .iter()
        .find(|line| line.starts_with("pop_size_total "))
        .expect("the displayed pop size");
    let shown = numbers(total);
    assert!(
        size.contains("dependents ") && size.contains("births ") && size.contains("deaths "),
        "{size}"
    );
    assert_eq!(
        size_numbers[0] + size_numbers[1],
        shown[0],
        "the breakdown is this row's size: {size} {total}"
    );
    assert!(
        captured
            .iter()
            .any(|line| line.starts_with("tooltip pop_place title=")),
        "the place cell explains the place: {captured:?}"
    );
}

fn method_tooltip_setup(split: bool) -> String {
    let setup = if split {
        "VIEWS[1].cards.buildings[1].methods = {{id='mixed_farming',levels=15},{id='coastal_subsistence',levels=3},{id='monastic_farming',levels=1}}"
    } else {
        "VIEWS[1].cards.buildings[1].methods = {{id='mixed_farming',levels=15}}"
    };
    format!(
        r"{setup}
local ui = require('lib.ui')
local real_texture = ui.texture
local textures = {{}}
ui.texture = function(name) local id = real_texture(name); textures[id] = name; return id end
local real_quad = render.create_quad
render.create_quad = function(spec)
  local name = textures[spec.texture]
  if name and name:find('ui/location/icon_method_', 1, true) then note('method_quad ' .. name .. ' tint=' .. tostring(spec.tint or '-')) end
  return real_quad(spec)
end
local real_hit = render.set_hit
render.set_hit = function(key, rects, group)
  if key:match('^tooltip_span_') and rects and rects[1] then
    local r = rects[1]; note(string.format('method_link %g %g', r.x + r.width / 2, r.y + r.height / 2))
  end
  return real_hit(key, rects, group)
end
local text = require('lib.text'); local real_set = text.set
text.set = function(line, value) real_set(line, value); if capture_methods then note('method_text ' .. value) end end
capture_methods = true
time(1, 1); select_place('cards', 'Cards'); tabs_by_title.Cards:select('buildings', true)
local x = card_object.origin_x + card_object.x + (17 + font.layout('subsistence farm').width + 5) * ui.P
local y = card_object.origin_y + card_object.y + card_object.tops[1] + 4 * ui.P
note(string.format('method_point %g %g', x, y))"
    )
}

#[test]
fn method_card_tooltip_draws_the_breakdown_and_links_each_method() {
    for split in [false, true] {
        let first = method_tooltip_setup(split);
        let mut rig = rig(&[&first]);
        rig.opened();
        let point = point_note(&rig, "method_point ");
        rig.feed(&[PointerEvent::Move(points(point.0, point.1))]);
        for _ in 0..82 {
            rig.deliver_fixture_frame_at(1800, 900, 2);
        }
        let captured = notes(&rig);
        assert!(
            captured.iter().any(|line| line == "method_text methods"),
            "{captured:?}"
        );
        assert!(
            captured.iter().any(|line| line
                .contains("method_quad ui/location/icon_method_mixed_farming.png tint=-")),
            "{captured:?}"
        );
        assert!(
            captured.iter().any(|line| line == "method_text 15"),
            "{captured:?}"
        );
        if split {
            assert!(
                captured.iter().any(|line| line.contains(
                    "method_quad ui/location/icon_method_coastal_subsistence.png tint=-"
                )),
                "{captured:?}"
            );
            assert!(
                captured.iter().any(|line| line == "method_text 3"),
                "{captured:?}"
            );
        }
        let links: Vec<_> = captured
            .iter()
            .filter_map(|line| line.strip_prefix("method_link "))
            .map(|line| {
                let mut values = line
                    .split_whitespace()
                    .map(|value| value.parse::<f64>().unwrap());
                (values.next().unwrap(), values.next().unwrap())
            })
            .collect();
        assert_eq!(links.len(), if split { 3 } else { 1 }, "{captured:?}");
        if split {
            assert!(
                captured
                    .iter()
                    .any(|line| line == "method_text monastic farming"),
                "{captured:?}"
            );
        }
        for (link, expected) in
            links
                .iter()
                .zip(["mixed farming", "coastal subsistence", "monastic farming"])
        {
            let before = notes(&rig).len();
            rig.feed(&[PointerEvent::Move(points(link.0, link.1))]);
            for _ in 0..22 {
                rig.deliver_fixture_frame_at(1800, 900, 2);
            }
            assert!(
                notes(&rig)[before..]
                    .iter()
                    .any(|line| line == &format!("method_text {expected}")),
                "{}",
                notes(&rig).join("\n")
            );
        }
    }
}
