use super::*;

#[test]
fn ck499_standing_building_condition_line_shows_warning_and_derelict() {
    let make = |condition: u32| {
        let script = format!(
            r"local b = VIEWS[1].cards.buildings[1]
b.herds = {{}}; b.condition = {condition}
time(1, 1); select_place('cards', 'Cards'); tabs_by_title.Cards:select('buildings', true)"
        );
        let mut rig = rig(&[&script]);
        rig.opened();
        notes(&rig)
    };
    let worn = make(30_000);
    assert!(
        worn.iter().any(|line| line.contains("condition 25.0%")),
        "{worn:?}"
    );
    assert!(
        worn.iter()
            .any(|line| line.starts_with("cardquad ") && line.ends_with(" #f66155")),
        "{worn:?}"
    );
    assert!(
        worn.iter()
            .any(|line| line.starts_with("cardquad ") && line.ends_with(" 2 10 #9a927e")),
        "halfway tick: {worn:?}"
    );
    let gold = make(88_800);
    assert!(
        gold.iter()
            .any(|line| line.starts_with("cardquad ") && line.ends_with(" #f0a830")),
        "74% condition must be gold: {gold:?}"
    );
    let green = make(90_000);
    assert!(
        green
            .iter()
            .any(|line| line.starts_with("cardquad ") && line.ends_with(" #5fb35a")),
        "75% condition must be green: {green:?}"
    );
    let derelict = make(0);
    assert!(
        derelict
            .iter()
            .any(|line| line.contains("derelict") && line.contains("#f66155")),
        "{derelict:?}"
    );
    let barely_standing = make(1);
    assert!(
        barely_standing
            .iter()
            .any(|line| line.contains("condition <0.1%")),
        "{barely_standing:?}"
    );
}

#[test]
fn ck499_building_card_shows_ruin_strip_and_salvage_tooltip() {
    let mut rig = rig(&[r"local b = VIEWS[1].cards.buildings[1]
b.herds = {}
b.condition = 60000
b.ruins = {{form='timber', units=3, year=768, month=3, months_left=12,
  salvage={{class='timber', amount='93/5'}}}}
time(1, 1); select_place('cards', 'Cards'); tabs_by_title.Cards:select('buildings', true)
local card = card_object.items[1]
local tip, part = card.tooltip(10, 54)
note('ruin tooltip ' .. tostring(tip and tip.title) .. ' ' .. tostring(part))
if tip then for _, line in ipairs(tip) do note('ruin line ' .. line) end end
"]);
    rig.opened();
    let recorded = notes(&rig);
    assert!(
        recorded
            .iter()
            .any(|line| line.contains("1 level collapsed · gone in 1 y")),
        "{recorded:?}"
    );
    assert!(
        recorded
            .iter()
            .any(|line| line == "ruin tooltip collapsed levels ruins"),
        "{recorded:?}"
    );
    assert!(
        recorded.iter().any(|line| line.contains("timber: 93/5")),
        "{recorded:?}"
    );
}

#[test]
fn ck499_ruins_only_row_has_no_standing_condition_line() {
    let mut rig = rig(&[r"local b = VIEWS[1].cards.buildings[1]
b.herds = {}; b.condition = 0; b.ruins_only = true
b.ruins = {{form='drystone', units=5, year=768, month=3, salvage={}}}
time(1, 1); select_place('cards', 'Cards'); tabs_by_title.Cards:select('buildings', true)
local tip, part = card_object.items[1].tooltip(10, 42)
note('ruin-only tooltip ' .. tostring(tip and tip.title) .. ' ' .. tostring(part))
"]);
    rig.opened();
    let recorded = notes(&rig);
    assert!(
        recorded
            .iter()
            .any(|line| line == "ruin-only tooltip collapsed levels ruins"),
        "{recorded:?}"
    );
    assert!(
        !recorded.iter().any(|line| line.contains("derelict")),
        "{recorded:?}"
    );
}

#[test]
fn storage_keeper_limit_renders_a_tick_on_the_capacity_bar() {
    let make = |limit: &str| {
        let first = format!(
            r"local b = VIEWS[1].cards.buildings[1]
b.storage_method = 'raised_timber'; b.storage_owner_type = 'noble'
b.store_used_l = 20000; b.store_capacity_l = 250000
{limit}
time(1, 1) select_place('cards', 'Cards')"
        );
        let mut rig = rig_at(&[&first, "announce_tabs()"], 1280, 800, 2);
        rig.opened();
        rig.opened();
        click_tab_at(&mut rig, "pops", (1280, 800));
        click_tab_at(&mut rig, "buildings", (1280, 800));
        notes(&rig)
    };
    let baseline = make("");
    let limited = make("VIEWS[1].cards.buildings[1].storage_receipt_limit_ml = 125000000");
    assert!(
        limited.iter().any(|line| line.starts_with("cardquad ")
            && line.ends_with(" 2 10 #9a927e")
            && !baseline.contains(line)),
        "a half-capacity keeper limit adds a visible tick: {limited:?}"
    );
}

#[test]
fn herd_counts_use_full_colour_icons_on_cards() {
    let mut rig = rig(&[
        "time(1, 1) select_place('cards', 'Cards'); tabs_by_title.Cards:select('buildings', true)",
    ]);
    rig.opened();
    let card_icons = notes(&rig);
    for (name, icon_x, count_x, colour, count) in [
        ("cattle", 10, 32, "#9a927e", "27/36"),
        ("sheep", 112, 134, "#9a927e", "10/20"),
        ("pigs", 214, 236, "#ece3cb", "64/64"),
    ] {
        assert!(
            card_icons.iter().any(|line| {
                line == &format!("goodsquad ui/goods/{name}.png {icon_x} 30 18 18 -")
            }),
            "card herd {name} icon is at ({},15) UI pixels, untinted 9x9: {card_icons:?}",
            icon_x / 2
        );
        assert!(
            card_text_with_colour_at(&card_icons, count_x, 28, colour, count),
            "card herd {name} count is at ({},14) UI pixels with {colour}: {card_icons:?}",
            count_x / 2
        );
    }
    assert_eq!(
        card_run_count_at(&card_icons, 236, 28, "#5fb35a", "64"),
        2,
        "both maximum herd digits are green: {card_icons:?}"
    );
    assert!(
        card_run_at(&card_icons, 236, 28, "#ece3cb", "/"),
        "maximum herd separator keeps text colour: {card_icons:?}"
    );
}

#[test]
fn unlisted_herds_use_the_unknown_icon_on_cards() {
    let mut rig = rig(&[
        r"VIEWS[1].cards.prices = {price('moonstone', 4500, 4), price('quartz', 2500, 3)}
VIEWS[1].cards.buildings[1].herds = {
  {species = 'cattle', head = 27, maximum = 36}, {species = 'goats', head = 5, maximum = 8}
}
time(1, 1); select_place('cards', 'Cards'); tabs_by_title.Cards:select('buildings', true)
local building = card_object.items[1]
local function text(value)
  if type(value) ~= 'table' then return value == nil and '<none>' or tostring(value) end
  if type(value.text) == 'string' then return value.text end
  local result = {}
  for _, part in ipairs(value) do result[#result + 1] = text(part) end
  return table.concat(result)
end
local function tip(name, x, y)
  local content, part = building.tooltip(x, y)
  note(name .. ' ' .. text(content and content.title or content) .. ' part=' .. tostring(part or '-'))
end
local goats_x = 5 + 11 + font.layout('27/36').width + 10
tip('goats_icon_card', goats_x + 1, 19); tip('goats_count_card', goats_x + 12, 19)
",
    ]);
    rig.opened();
    let card = notes(&rig);
    assert!(
        card.iter()
            .any(|line| line == "goodsquad ui/goods/fallback/unknown.png 112 30 18 18 -"),
        "the card herd icon uses the fallback at the normal location and size: {card:?}"
    );
    assert!(
        card.iter()
            .any(|line| line == "goats_icon_card <none> part=goats")
    );
    assert!(
        card.iter()
            .any(|line| line == "goats_count_card goats 5 of 8 part=goats"),
        "unknown herd count retains the herd class: {card:?}"
    );
    assert!(
        !card.iter().any(|line| line.contains("ui/goods/goats.png")),
        "no per-species texture is loaded: {card:?}"
    );
    assert_eq!(
        card.iter()
            .filter(|line| line.as_str() == "goodsload ui/goods/fallback/unknown.png")
            .count(),
        1,
        "two unknown goods and a herd share one cached fallback texture: {card:?}"
    );
}

const BUILDING_CARD_LAYOUT_PROBE: &str = r##"
local P = require("lib.ui").P
local building = VIEWS[1].cards.buildings[1]
local item = card_object.items[1]
local captured, record = {}, note
note = function(value) captured[#captured + 1] = value; record(value) end
local p, s = font.layout("positions").width, font.layout("storage").width
local function layout(width)
  local count = building.filled .. "/" .. (building.filled + building.open)
  local c = font.layout(count).width
  local fixed = 5 + p + 4 + 4 + c + 12 + s + 4 + 6
  local room = width - fixed
  local out = {step = 6, count = count, count_width = c}
  if room >= 34 then
    out.step, out.positions_x, out.positions_width = 1, 5, p
    out.positions_bar_x, out.positions_bar_width = 5 + p + 4, 24
    out.count_x = out.positions_bar_x + out.positions_bar_width + 4
    out.storage_x = out.count_x + c + 12
    out.storage_bar_x, out.storage_bar_width = out.storage_x + s + 4, room - 24
  elseif room >= 12 then
    out.step, out.positions_x, out.positions_width = 2, 5, p
    out.positions_bar_width = math.floor(room / 2)
    out.positions_bar_x = 5 + p + 4
    out.count_x = out.positions_bar_x + out.positions_bar_width + 4
    out.storage_x = out.count_x + c + 12
    out.storage_bar_x, out.storage_bar_width = out.storage_x + s + 4, room - out.positions_bar_width
  elseif width >= 5 + p + 4 + c + 12 + s + 6 then
    out.step, out.positions_x, out.positions_width = 3, 5, p
    out.count_x, out.storage_x = 5 + p + 4, 5 + p + 4 + c + 12
  elseif width >= 5 + p + 4 + c + 6 then
    out.step, out.positions_x, out.positions_width = 4, 5, p
    out.count_x = 5 + p + 4
  elseif width >= 5 + p + 6 then
    out.step, out.positions_x, out.positions_width = 5, 5, p
  end
  return out
end
local function tip(x, y)
  local content, part = item.tooltip(x, y)
  return content, part
end
local function expect_tip(x, y, expected_title, expected_part)
  local content, part = tip(x, y)
  assert(part == expected_part, "tooltip part at " .. x .. "," .. y .. ": " .. tostring(part))
  if expected_title ~= nil then
    assert(content ~= nil and content.title == expected_title,
      "tooltip title at " .. x .. "," .. y .. ": " .. tostring(content and content.title))
  elseif expected_part == nil then
    assert(content == nil, "unexpected tooltip at " .. x .. "," .. y .. " part=" .. tostring(part)
      .. " title=" .. tostring(content and content.title))
  end
end
local function draw_case(name, width, expected_step, filled, open)
  building.filled, building.open = filled or 80, open or 8
  local expected = layout(width)
  assert(expected.step == expected_step, name .. " expected step " .. expected_step .. " got " .. expected.step)
  local start = #captured + 1
  local draw_ok, drawn = pcall(item.draw, card_object.group, 0, 0, width * P)
  assert(draw_ok, name .. " draw failed: " .. tostring(drawn))
  local actual_text, actual_tracks = {}, {}
  for index = start, #captured do
    local line = captured[index]
    local x, y, line_width, colour, content = line:match("^cardtext ([%d%.]+) ([%d%.]+) (%d+) ([^ ]+) (.*)$")
    if x ~= nil and tonumber(y) == 50 then
      actual_text[#actual_text + 1] = {x = tonumber(x), width = tonumber(line_width), text = content}
      assert(tonumber(x) + tonumber(line_width) <= (width - 6) * P,
        name .. " text exceeds the right margin: " .. line)
    end
    local _, quad_x, quad_y, quad_width, quad_height, tint =
      line:match("^cardquad (%S+) ([%d%.]+) ([%d%.]+) ([%d%.]+) ([%d%.]+) (%S+)$")
    if quad_x ~= nil and tonumber(quad_y) == 60 and tonumber(quad_height) == 6 and tint == "#3a3326" then
      actual_tracks[#actual_tracks + 1] = {x = tonumber(quad_x), width = tonumber(quad_width)}
      assert(tonumber(quad_x) + tonumber(quad_width) <= (width - 6) * P,
        name .. " bar exceeds the right margin: " .. line)
      assert(tonumber(quad_width) >= 6 * P, name .. " bar is narrower than six UI pixels: " .. line)
    end
  end
  local expected_text = {}
  if expected.positions_x ~= nil then expected_text[#expected_text + 1] = {x = expected.positions_x, text = "positions"} end
  if expected.count_x ~= nil then expected_text[#expected_text + 1] = {x = expected.count_x, text = expected.count} end
  if expected.storage_x ~= nil then expected_text[#expected_text + 1] = {x = expected.storage_x, text = "storage"} end
  assert(#actual_text == #expected_text, name .. " third-line text count: " .. #actual_text .. " vs " .. #expected_text)
  for index, wanted in ipairs(expected_text) do
    local got = actual_text[index]
    assert(got.text == wanted.text and got.x == wanted.x * P,
      name .. " third-line text " .. index .. " expected " .. wanted.text .. " at " .. wanted.x * P
        .. ", got " .. got.text .. " at " .. got.x)
    assert(got.width == font.layout(wanted.text).width,
      name .. " uses the measured font width for " .. wanted.text .. ": got " .. got.width
        .. " expected " .. font.layout(wanted.text).width)
  end
  local expected_tracks = {}
  if expected.positions_bar_x ~= nil then
    expected_tracks[#expected_tracks + 1] = {x = expected.positions_bar_x, width = expected.positions_bar_width}
    expected_tracks[#expected_tracks + 1] = {x = expected.storage_bar_x, width = expected.storage_bar_width}
  end
  assert(#actual_tracks == #expected_tracks, name .. " track count: " .. #actual_tracks .. " vs " .. #expected_tracks)
  for index, wanted in ipairs(expected_tracks) do
    local got = actual_tracks[index]
    assert(got.x == wanted.x * P and got.width == wanted.width * P,
      name .. " track " .. index .. " geometry mismatch")
  end

  if expected.positions_x ~= nil then
    expect_tip(expected.positions_x + p // 2, 26, "position", "positions")
  else
    expect_tip(5, 26, nil, nil)
  end
  if expected.positions_bar_x ~= nil then
    expect_tip(expected.positions_bar_x + expected.positions_bar_width // 2, 31, nil, "staff_bar")
  else
    expect_tip(5 + p + 1, 31, nil, nil)
  end
  if expected.count_x ~= nil then
    expect_tip(expected.count_x + 1, 26, nil, "staff_count")
  else
    expect_tip(5 + p + 5, 26, nil, nil)
  end
  if expected.storage_x ~= nil then
    expect_tip(expected.storage_x + 1, 26, "storage", "storage")
  else
    if expected.count_x ~= nil then
      expect_tip(expected.count_x + expected.count_width + 1, 26, nil, nil)
    else
      expect_tip(5 + p + 2, 26, nil, nil)
    end
  end
  if expected.storage_bar_x ~= nil then
    expect_tip(expected.storage_bar_x + 1, 31, nil, "store_bar")
  else
    local after_label
    if expected.storage_x ~= nil then after_label = expected.storage_x + s + 1
    elseif expected.count_x ~= nil then after_label = expected.count_x + expected.count_width + 13
    else after_label = 5 + p + 2 end
    expect_tip(after_label, 31, nil, nil)
  end
  if drawn ~= nil and drawn.destroy ~= nil then drawn:destroy() end
end

local W = card_object.width // P
local ordinary = layout(W)
assert(ordinary.step == 1, "the normal 1280x800 card uses the approved full layout")
draw_case("approved-usual-12-16", W, 1, 12, 4)
draw_case("usual", W, 1)
local F = 5 + p + 4 + 4 + font.layout("80/88").width + 12 + s + 4 + 6
draw_case("full-minimum", F + 34, 1)
draw_case("shared-below-full", F + 33, 2)
draw_case("shared-minimum", F + 12, 2)
draw_case("no-bars", F + 11, 3)
local T4 = 5 + p + 4 + font.layout("80/88").width + 6
draw_case("no-storage", T4, 4)
draw_case("below-no-storage", T4 - 1, 5)
local T5 = 5 + p + 6
draw_case("positions-only", T5, 5)
draw_case("empty", T5 - 1, 6)
draw_case("minimum-empty", 5 + p + 5, 6)
draw_case("long-count", W, 2, 1000, 0)
building.filled, building.open = 80, 8
local min_width = require("lib.location").min_width()
local _, outer_height = panel_window:size()
panel_window:set_outer_size(min_width, outer_height)
local narrow_width = card_object.width // P
local narrow = layout(narrow_width)
draw_case("minimum-window", narrow_width, narrow.step)
note("ck284 width measurements " .. p .. " " .. s .. " " .. font.layout("80/88").width .. " " .. W
  .. " " .. narrow_width .. " " .. min_width)
"##;

#[test]
fn building_card_third_line_uses_real_widths_for_each_fallback_step() {
    let rig = rig_at(
        &[
            "time(1, 1) select_place('cards', 'Cards')",
            "announce_tabs(); tabs_by_title.Cards:select('buildings', true)",
            BUILDING_CARD_LAYOUT_PROBE,
        ],
        1280,
        800,
        2,
    );
    let mut rig = rig;
    rig.opened();
    rig.opened();
    rig.opened();
    let captured = notes(&rig);
    assert!(
        captured
            .iter()
            .any(|line| line.starts_with("ck284 width measurements ")),
        "measured font and card widths were recorded: {captured:?}"
    );
}

fn cards_rendered_fixture() -> Rig {
    let mut rig = rig(&[
        "time(1, 1) select_place('cards', 'Cards')",
        "announce_tabs()",
    ]);
    rig.opened();
    rig.opened();
    click_tab(&mut rig, "pops");
    assert_eq!(
        card_stacks(&rig).last().map(String::as_str),
        Some("gap=3 heights=61,61")
    );
    click_tab(&mut rig, "buildings");
    rig
}

fn cards_rendered_fixture_at(width: u32, height: u32, scale: u32) -> Rig {
    let mut rig = rig_at(
        &[
            "time(1, 1) select_place('cards', 'Cards')",
            "announce_tabs()",
        ],
        width,
        height,
        scale,
    );
    rig.opened();
    rig.opened();
    click_tab_at(&mut rig, "pops", (width, height));
    click_tab_at(&mut rig, "buildings", (width, height));
    rig
}

fn card_text_at(recorded: &[String], x: u32, y: u32, value: &str) -> bool {
    recorded
        .iter()
        .any(|line| line.starts_with(&format!("cardtext {x} {y} ")) && line.ends_with(value))
}

fn card_text_with_colour_at(
    recorded: &[String],
    x: u32,
    y: u32,
    colour: &str,
    value: &str,
) -> bool {
    let suffix = format!(" {colour} {value}");
    recorded
        .iter()
        .any(|line| line.starts_with(&format!("cardtext {x} {y} ")) && line.ends_with(&suffix))
}

fn card_run_count_at(recorded: &[String], x: u32, y: u32, colour: &str, value: &str) -> usize {
    let wanted = format!("cardrun {x} {y} {colour}={value}");
    recorded.iter().filter(|line| *line == &wanted).count()
}

fn card_quad_at(recorded: &[String], x: u32, y: u32, width: u32, colour: &str) -> bool {
    recorded.iter().any(|line| {
        line.starts_with("cardquad ") && line.contains(&format!(" {x} {y} {width} 6 {colour}"))
    })
}

#[test]
fn pop_cards_render_mockup_text_positions_and_mood() {
    let recorded = notes(&cards_rendered_fixture());
    for (x, y, value) in [
        (34, 6, "peasant"),
        (34, 28, "ulaid · christianity"),
        (10, 66, "needs"),
        (10, 88, "job"),
        (110, 88, "mood"),
        (164, 88, "+12"),
        (164, 216, "-3"),
    ] {
        assert!(card_text_at(&recorded, x, y, value), "{value} at ({x},{y})");
    }
    for (colour, value) in [
        ("#92ddea", "peasant"),
        ("#92ddea", "ulaid"),
        ("#92ddea", "christianity"),
        ("#92ddea", "needs"),
        ("#5fb35a", "12"),
        ("#5fb35a", "3"),
        ("#ece3cb", "+"),
        ("#ece3cb", "-"),
        ("#9a927e", " · "),
    ] {
        assert!(card_run(&recorded, colour, value), "{value:?} in {colour}");
    }
    assert!(card_text_at(&recorded, 526, 6, "180 ^"));
}

#[test]
fn pop_card_bars_cover_ratios_clamps_and_empty_jobs() {
    let recorded = notes(&cards_rendered_fixture());
    for (x, y, width) in [(70, 76, 162), (236, 76, 100), (402, 76, 12), (46, 98, 46)] {
        assert!(
            card_quad_at(&recorded, x, y, width, "#ece3cb"),
            "fill at ({x},{y}) width {width}"
        );
    }
    assert!(
        card_quad_at(&recorded, 70, 204, 162, "#ece3cb"),
        "necessities clamp to the track"
    );
    assert!(
        card_quad_at(&recorded, 46, 226, 52, "#3a3326"),
        "zero workers leave the job track empty"
    );
    assert!(!card_quad_at(&recorded, 46, 226, 0, "#ece3cb"));
}

#[test]
fn building_cards_render_mockup_values_and_empty_or_clamped_bars() {
    let rig = cards_rendered_fixture_at(1280, 800, 2);
    let recorded = notes(&rig);
    assert_eq!(
        card_stacks(&rig).get(1).map(String::as_str),
        Some("gap=3 heights=50,39,39,39,39")
    );
    for text in ["offers", "housing 3", "80/88"] {
        assert!(
            recorded.iter().any(|line| line.contains(text)),
            "missing {text}: {recorded:?}"
        );
    }
    for (colour, value) in [
        ("#92ddea", "subsistence farm"),
        ("#92ddea", "monastery"),
        ("#5fb35a", "27"),
        ("#5fb35a", "36"),
        ("#9a927e", "/"),
        ("#92ddea", "positions"),
        ("#92ddea", "storage"),
    ] {
        assert!(
            card_run(&recorded, colour, value),
            "{value:?} in {colour}: {recorded:?}"
        );
    }
    assert!(card_text_at(&recorded, 32, 74, "27/36"));
    assert!(recorded.iter().any(|line| {
        line.starts_with("goodsquad ui/goods/cattle.png ") && line.ends_with(" 18 18 -")
    }));
    assert!(
        card_quad_at(&recorded, 116, 60, 42, "#ece3cb"),
        "the positions bar uses the approved 24px width and fills 21px"
    );
    assert!(
        card_quad_at(&recorded, 346, 60, 44, "#ece3cb"),
        "the storage bar fills proportionally within the remaining width: {recorded:?}"
    );
    assert!(
        card_quad_at(&recorded, 116, 166, 48, "#3a3326"),
        "empty positions track"
    );
    assert!(
        card_quad_at(&recorded, 322, 166, 80, "#3a3326"),
        "zero-capacity storage track: {recorded:?}"
    );
    assert!(card_run(&recorded, "#92ddea", "storage"));
    assert!(
        card_quad_at(&recorded, 322, 334, 80, "#ece3cb"),
        "over-capacity storage fill clamps to its track"
    );
    assert!(
        card_quad_at(&recorded, 322, 418, 80, "#3a3326"),
        "zero of 8000 draws the track"
    );
    assert!(
        !card_quad_at(&recorded, 290, 418, 0, "#ece3cb"),
        "zero fill creates no quad"
    );
}

#[test]
fn card_content_is_clipped_without_wrapping_long_place_values() {
    let mut rig = Rig::new_fixture_body(&script(&[
        "time(1, 1) select_place('fada', 'Fada')",
        "announce_tabs()",
    ]));
    // 300 points leaves a narrow card; long values are clipped by the group's viewport and do not wrap.
    rig.deliver_fixture_frame_at(300, 600, 2);
    rig.opened();
    rig.opened();
    click_tab_at(&mut rig, "pops", (300, 600));
    assert_eq!(
        card_stacks(&rig).last().map(String::as_str),
        Some("gap=3 heights=61,61")
    );
}

// ---------------------------------------------------------------------------------------------
// The pops and buildings bars (CK-296, slice L3)
// ---------------------------------------------------------------------------------------------

#[test]
fn pop_cards_filter_by_type_with_a_count_the_same_items_show_as_rows_and_a_tick_nothing_passes_shows_no_card()
 {
    let mut rig = panel_rig(&[
        "time(1, 1) select_place('cards', 'Cards') announce_tabs()",
        "announce_panel_bar('cards') note_kinds('all_cards')",
        "announce_ppicker()",
        "announce_panel_bar('cards') note_kinds('monk_cards') announce_look()",
        "announce_panel_bar('cards') note_kinds('monk_rows')",
        "time(2, 2) announce_panel_bar('cards') note_kinds('no_monks_rows') announce_look()",
        "announce_panel_bar('cards') note_kinds('no_monks_cards') announce_tabs()",
        "select_place('nobody', 'No Economy') announce_panel_bar('cards') announce_look()",
    ]);
    rig.opened();
    click_tab(&mut rig, "pops");
    rig.opened();
    assert_eq!(
        card_stacks(&rig).last().map(String::as_str),
        Some("gap=3 heights=61,61,61,61,61")
    );
    assert_eq!(
        pnote(&rig, "all_cards "),
        "all_cards peasant@1,clergy@2,peasant@3,noble@4,clergy@5"
    );
    assert_eq!(
        pnote(&rig, "pcount "),
        "pcount ",
        "no count with nothing ticked"
    );
    pclick(&mut rig, "pbar_filter");
    rig.opened();
    assert_eq!(
        pnote(&rig, "ppicker "),
        "ppicker filter clergy,noble,peasant"
    );
    ppick_click(&mut rig, "clergy");
    rig.opened();
    assert_eq!(pnote(&rig, "monk_cards "), "monk_cards clergy@2,clergy@5");
    assert_eq!(
        card_stacks(&rig).last().map(String::as_str),
        Some("gap=3 heights=61,61")
    );
    assert_eq!(pnote(&rig, "pcount "), "pcount 2 of 5");
    // The look changes to rows: the same items, in the same order, with the same choices and the same bar.
    click_look(&mut rig, "rows");
    rig.opened();
    assert_eq!(pnote(&rig, "monk_rows "), "monk_rows clergy@2,clergy@5");
    assert_eq!(
        card_stacks(&rig).last().map(String::as_str),
        Some("gap=1 heights=13,13,13"),
        "the header and the two rows"
    );
    assert_eq!(pnote(&rig, "pcount "), "pcount 2 of 5");
    assert!(
        pnote(&rig, "pstate ").starts_with("pstate ticks=1 sort=nil bars=2 "),
        "{}",
        pnote(&rig, "pstate ")
    );
    // A new revision with no monks: the tick stays and no item passes. Rows: only the header; cards: no card.
    rig.opened();
    assert_eq!(pnote(&rig, "pcount "), "pcount 0 of 2");
    assert_eq!(
        card_stacks(&rig).last().map(String::as_str),
        Some("gap=1 heights=13"),
        "only the header"
    );
    click_look(&mut rig, "cards");
    rig.opened();
    assert_eq!(pnote(&rig, "pcount "), "pcount 0 of 2");
    assert_eq!(
        card_stacks(&rig).last().map(String::as_str),
        Some("gap=3 heights="),
        "no card, and not the `no pops` line"
    );
    // A place with no pops still says so, with no count.
    rig.opened();
    assert_eq!(
        card_stacks(&rig).last().map(String::as_str),
        Some("gap=3 heights=13")
    );
    assert_eq!(pnote(&rig, "pcount "), "pcount ");
}

#[test]
fn building_kind_sort_uses_displayed_titles_instead_of_ids() {
    let mut rig = panel_rig(&[
        "time(1, 1); select_place('cards', 'Cards'); tabs_by_title.Cards:select('buildings', true); panel_bar:choose(1); note_kinds('by_kind')",
    ]);
    rig.opened();
    assert_eq!(
        pnote(&rig, "by_kind "),
        "by_kind granary@5,monastery@2,monastery@4,storehouse@3,farm@1",
        "kind sorting follows titles, putting subsistence farm after storehouse"
    );
}

#[test]
fn building_cards_order_by_positions_and_the_wage_hover_names_the_original_index() {
    let mut rig = panel_rig(&[
        "time(1, 1) select_place('cards', 'Cards') announce_tabs()",
        "announce_panel_bar('cards') note_kinds('all_buildings')",
        "announce_ppicker()",
        r"note_kinds('by_positions')
local P = require('lib.ui').P
local width = card_object.width // P
local wage_text = 'wage 3'
local wage_left = width - 5 - font.layout(wage_text).width
card_object.items[1].tooltip(wage_left + font.layout('wage ').width + 1, 4)
note('wage_hover ' .. last_content.class .. ' ' .. last_content.args.place .. ' ' .. last_content.args.building)",
    ]);
    rig.opened();
    click_tab(&mut rig, "buildings");
    rig.opened();
    assert_eq!(
        pnote(&rig, "all_buildings "),
        "all_buildings farm@1,monastery@2,storehouse@3,monastery@4,granary@5"
    );
    pclick(&mut rig, "pbar_sort");
    rig.opened();
    assert_eq!(
        pnote(&rig, "ppicker "),
        "ppicker sort default,kind,positions,highest offer"
    );
    ppick_click(&mut rig, "positions");
    rig.opened();
    assert_eq!(
        pnote(&rig, "by_positions "),
        "by_positions monastery@4,farm@1,monastery@2,storehouse@3,granary@5",
        "most positions filled first; equal ones in the given order"
    );
    assert_eq!(pnote(&rig, "wage_hover "), "wage_hover wage cards 4");
}

/// What every card of the stack was drawn with: the `width` of each `draw`.
pub(super) const CARD_WIDTH_SPY: &str = r#"
card_widths = {}
do
  local cards_library = require("lib.cards")
  local real_new = cards_library.new
  local function spy(items)
    for _, item in ipairs(items) do
      local draw = item.draw
      item.draw = function(group, x, y, width)
        card_widths[#card_widths + 1] = width
        return draw(group, x, y, width)
      end
    end
  end
  cards_library.new = function(spec)
    spy(spec.items)
    local created = real_new(spec)
    local real_set_items = created.set_items
    function created:set_items(items, gap)
      spy(items)
      return real_set_items(self, items, gap)
    end
    return created
  end
end
"#;

#[test]
fn a_card_stack_taller_than_its_view_draws_its_cards_5_pixels_narrower_and_crosses_back_when_a_filter_makes_it_fit()
 {
    let mut rig = rig_with_prelude_at(
        &format!("{PANEL_BARS}\n{PANEL_FIXTURE}\n{CARD_WIDTH_SPY}"),
        &[
            "time(1, 1) select_place('cards', 'Cards') announce_tabs()",
            "announce_tabs()",
            // The pops tab at a window 380 points high: five cards of 61 pixels do not fit the 242 points of view.
            r"expect_that(card_object.content_height > card_object.height, 'five cards overflow')
local width = panel_window.content_width
eq_that(card_object.width, width)
eq_that(card_object.row_w, width - 10, 'the stack gives the row width')
for _, w in ipairs(card_widths) do eq_that(w, width - 10, 'every card was drawn 5 pixels narrower') end
panel_bar:toggle(1, 'noble')",
            r"local width = panel_window.content_width
expect_that(card_object.content_height <= card_object.height, 'one card fits')
eq_that(card_widths[#card_widths], width, 'drawn again at the full width')
panel_bar:clear()",
            r"local width = panel_window.content_width
eq_that(card_widths[#card_widths], width - 10, 'and the narrower again when the filter is cleared')",
        ],
        1800,
        380,
        2,
    );
    rig.opened();
    rig.opened();
    click_tab_at(&mut rig, "pops", (1800, 380));
    rig.opened();
    rig.opened();
    rig.opened();
}

/// What the first pop card drew in a window `height` points high, as the rig recorded it (`cardtext x y width colour value` and
/// `cardquad texture x y width height colour`, in points inside the card's group), and where its tooltip answers (`tip` notes, in UI pixels).
fn pop_card_drawing(height: u32) -> (Vec<String>, String) {
    let mut rig = rig_at(
        &[
            "time(1, 1) select_place('cards', 'Cards')",
            "announce_tabs()",
            r"local P = require('lib.ui').P
local pop = card_object.items[1]
local full, row = card_object.width // P, card_object.row_w // P
local function part(x) local content, name = pop.tooltip(x, 4); return tostring(name) end
note('tip full=' .. full .. ' row=' .. row .. ' at_row_edge=' .. part(row - 6) .. ' at_full_edge=' .. part(full - 6))",
        ],
        1800,
        height,
        2,
    );
    rig.opened();
    rig.opened();
    click_tab_at(&mut rig, "pops", (1800, height));
    rig.opened();
    let recorded = notes(&rig);
    let drawn = recorded
        .iter()
        .filter(|line| line.starts_with("cardtext ") || line.starts_with("cardquad "))
        .cloned()
        .collect();
    let tip = recorded
        .iter()
        .rev()
        .find(|line| line.starts_with("tip "))
        .expect("the tooltip note")
        .clone();
    (drawn, tip)
}

/// The `x` of the first `cardtext` line that ends with `value`.
fn text_x(drawn: &[String], value: &str) -> i64 {
    drawn
        .iter()
        .find(|line| line.starts_with("cardtext ") && line.ends_with(&format!(" {value}")))
        .unwrap_or_else(|| panic!("no card text {value}: {drawn:?}"))
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap()
}

/// The width of the card's frame quad that starts at x 2 and is 106 high (the fill under the line).
fn frame_width(drawn: &[String]) -> i64 {
    let line = drawn
        .iter()
        .find(|line| {
            line.starts_with("cardquad ") && line.contains(" 2 8 ") && line.contains(" 106 #")
        })
        .unwrap_or_else(|| panic!("no frame quad: {drawn:?}"));
    let parts: Vec<&str> = line.split_whitespace().collect();
    parts[4].parse().unwrap()
}

#[test]
fn an_overflowing_card_stack_draws_its_frame_and_right_aligned_numbers_5_pixels_narrower_and_its_tooltips_follow()
 {
    let (fits, fit_tip) = pop_card_drawing(900);
    let (over, over_tip) = pop_card_drawing(380);
    // A window 900 high holds the two cards; one 380 high does not, so its stack has the bar and its cards are 5 UI pixels (10 points)
    // narrower: the frame, and the numbers aligned to the right edge. What is aligned to the left stays.
    assert_eq!(frame_width(&over), frame_width(&fits) - 10, "{over:?}");
    assert_eq!(
        text_x(&over, "180 ^"),
        text_x(&fits, "180 ^") - 10,
        "the size, right-aligned"
    );
    assert_eq!(
        text_x(&over, "peasant"),
        text_x(&fits, "peasant"),
        "the kind, left-aligned"
    );
    // The tooltip answers where the card is drawn: at the narrower edge the size's tooltip answers and at the old edge it does not; a
    // card that fits answers at the full-width edge.
    let field = |tip: &str, name: &str| {
        tip.split_whitespace()
            .find_map(|part| part.strip_prefix(&format!("{name}=")).map(str::to_owned))
            .unwrap_or_else(|| panic!("no {name} in {tip}"))
    };
    let (full, row) = (
        field(&over_tip, "full").parse::<i64>().unwrap(),
        field(&over_tip, "row").parse::<i64>().unwrap(),
    );
    assert_eq!(row, full - 5, "{over_tip}");
    assert_eq!(field(&over_tip, "at_row_edge"), "size", "{over_tip}");
    assert_eq!(field(&over_tip, "at_full_edge"), "nil", "{over_tip}");
    assert_eq!(field(&fit_tip, "row"), field(&fit_tip, "full"), "{fit_tip}");
    assert_eq!(field(&fit_tip, "at_full_edge"), "size", "{fit_tip}");
}

#[test]
fn building_card_remeasures_and_keeps_method_and_herd_targets() {
    let mut rig = rig(&[r"
VIEWS[1].cards.buildings[1].kind = 'demesne'
VIEWS[1].cards.buildings[1].wage = 12500
VIEWS[1].cards.buildings[1].herds = {
  {species='cattle', head=27, maximum=36}, {species='pigs', head=64, maximum=64},
  {species='sheep', head=10, maximum=20}, {species='horses', head=12, maximum=20}}
time(1, 1); select_place('cards', 'Cards'); tabs_by_title.Cards:select('buildings', true)
local item = card_object.items[1]
assert(item.measure(133 * require('lib.ui').P) == 61)
item.draw(require('lib.ui').create_group(), 0, 0, 133 * require('lib.ui').P)
local method_x = 17 + font.layout('demesne').width + 4
local tip, part = item.tooltip(method_x + 1, 4)
assert(tip.title == 'methods' and part == 'methods' and #tip == 2)
assert(tip[1][1].icon:match('mixed_farming'))
local wage_left = 133 - 5 - font.layout('wage 12.5').width
assert(method_x + 9 + 8 <= wage_left, 'method and wage have their eight pixel gap')
local wage, wage_part = item.tooltip(wage_left + font.layout('wage ').width + 1, 4)
assert(wage ~= nil and wage_part == 'wage', 'wage value stays reachable')
local horses = 5 + 11 + font.layout('10/20').width + 10
local horse_tip, horse_part = item.tooltip(horses + 1, 49)
assert(horse_tip ~= nil and horse_part == 'horses')
local building = VIEWS[1].cards.buildings[1]
building.kind = 'extraordinarily long building'
building.herds = {}
assert(item.measure(133 * require('lib.ui').P) == 39)
item.draw(require('lib.ui').create_group(), 0, 0, 133 * require('lib.ui').P)
local fallback, fallback_part = item.tooltip(6, 15)
assert(fallback ~= nil and fallback.title == 'methods' and fallback_part == 'methods')
building.herds = {{species='cattle', head=1, maximum=1}}
assert(item.measure(133 * require('lib.ui').P) == 39, 'herd fits after the moved method')
item.draw(require('lib.ui').create_group(), 0, 0, 133 * require('lib.ui').P)
local moved, moved_part = item.tooltip(6, 15)
assert(moved ~= nil and moved.title == 'methods' and moved_part == 'methods')
local icon, icon_part = item.tooltip(19, 16)
local count, count_part = item.tooltip(30, 15)
assert(icon ~= nil and icon_part == 'cattle', 'herd icon follows the method')
assert(count ~= nil and count_part == 'cattle', 'herd count follows its icon')
"]);
    rig.opened();
}

#[test]
fn location_method_and_demesne_art_matches_the_approved_pixels() {
    for (name, expected) in [
        ("coastal_subsistence", 0x4569_4a9d_dc92_abb9_u64),
        ("demesne_farming", 0x3a77_7b05_6a90_6b8d),
        ("mixed_farming", 0x684f_d0f3_ca29_42fa),
        ("monastic_farming", 0x1d83_fe2d_8e57_f825),
        ("monastic_fishing", 0x0b28_1040_6517_519e),
        ("split", 0x21b4_81e3_6ee5_44a5),
        ("turf_cutting", 0x3132_bfc4_2155_9892),
        ("wood_focus", 0x07bb_7c87_6c5e_2b71),
        ("woodcutting", 0x07bb_7c87_6c5e_2b71),
        ("demesne", 0x40fa_7500_bbd6_b079),
    ] {
        let file = if name == "demesne" {
            "icon_demesne.png".to_owned()
        } else {
            format!("icon_method_{name}.png")
        };
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/ui/location")
            .join(file);
        let mut reader =
            png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()))
                .read_info()
                .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert_eq!((info.width, info.height), (9, 11));
        let hash = pixels[..info.buffer_size()]
            .iter()
            .fold(0xcbf2_9ce4_8422_2325_u64, |h, byte| {
                (h ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
            });
        assert_eq!(hash, expected, "{name}");
    }
    for name in [
        "sea_fishing",
        "river_fishing",
        "pond_fishing",
        "shore_gathering",
        "seabird_fowling",
        "cattle_herding",
        "sheep_herding",
        "pig_keeping",
        "horse_herding",
        "butchering",
        "milking",
        "shearing",
        "monastic_garden",
        "beekeeping",
        "brewing",
        "mead_making",
        "butter_making",
        "cheese_making",
        "salt_boiling",
        "fish_curing",
        "meat_salting",
        "bone_boiling",
        "weaving",
        "tanning",
        "clay_digging",
        "stone_gathering",
        "quarrying",
        "limestone_quarrying",
        "bog_ore_digging",
        "hewing",
        "dressing",
        "lime_burning",
        "charcoal_burning",
        "smelting",
        "smithing",
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/ui/location")
            .join(format!("icon_method_{name}.png"));
        let mut reader =
            png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()))
                .read_info()
                .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert_eq!((info.width, info.height), (9, 11), "{name}");
        assert!(
            pixels[..info.buffer_size()]
                .chunks_exact(4)
                .any(|px| px[3] > 0),
            "{name} has opaque pixels"
        );
    }
}

#[test]
fn building_cards_remeasure_at_the_scrollbar_threshold() {
    let mut rig = rig(&[r"
local building = VIEWS[1].cards.buildings[1]
building.herds = {{species='cattle', head=10000, maximum=100000}, {species='sheep', head=24, maximum=30}}
time(1, 1); select_place('cards', 'Cards'); tabs_by_title.Cards:select('buildings', true)
local ui, cards = require('lib.ui'), require('lib.cards')
local item = card_object.items[1]
local herd_width = 11 + font.layout('10000/100000').width + 10 + 11 + font.layout('24/30').width
local width = 5 + herd_width + 8 + 5 + font.layout('housing 3').width
assert(item.measure(width * ui.P) == 39, 'eight pixel gap fits')
assert(item.measure((width - 5) * ui.P) == 50, 'scrollbar moves herd to bottom')
local stack = cards.new{window=window_objects.Cards, x=0, y=0, width=width * ui.P, height=39 * ui.P, gap=3, items={item}}
assert(stack.row_w == width * ui.P and stack.items[1].height == 39)
local dummy = {height=1, draw=function() return nil end}
stack:set_items({item, dummy})
assert(stack.row_w == (width - 5) * ui.P and stack.items[1].height == 50)
assert(stack.tops[2] == 53 * ui.P, 'next card follows the measured frame')
local herd, part = item.tooltip(6, 39)
assert(herd ~= nil and part == 'cattle', 'herd icon follows bottom line')
local housing = item.tooltip(width - 5 - 5 - font.layout('housing 3').width + 1, 15)
assert(housing ~= nil and housing.title == 'housing')
stack:set_items({item})
assert(stack.row_w == width * ui.P and stack.items[1].height == 39)
local herd_again, again_part = item.tooltip(6, 15)
assert(herd_again ~= nil and again_part == 'cattle', 'herd returns beside housing')
stack:destroy()
"]);
    rig.opened();
}

#[test]
fn building_cards_draw_the_selected_method_and_building_icons() {
    let mut rig = rig(&[r"
local building = VIEWS[1].cards.buildings[1]
building.kind = 'demesne'
time(1, 1); select_place('cards', 'Cards'); tabs_by_title.Cards:select('buildings', true)
local ui = require('lib.ui')
local real_texture, real_quad = ui.texture, render.create_quad
local texture_names, seen = {}, {}
ui.texture = function(name) local token = real_texture(name); texture_names[token] = name; return token end
render.create_quad = function(spec)
  local name = texture_names[spec.texture]
  if name and (name:find('ui/location/icon_', 1, true) or name:find('ui/theme/icon_', 1, true)) then seen[name] = (seen[name] or 0) + 1 end
  return real_quad(spec)
end
local function draw(item)
  seen = {}
  local view = item.draw(ui.create_group(), 0, 0, 200 * ui.P)
  view:destroy()
  return seen
end
building.methods = {{id='mixed_farming', levels=15}}
local single = draw(card_object.items[1])
assert(single['ui/location/icon_method_mixed_farming.png'] == 1 and single['ui/location/icon_method_split.png'] == nil, 'single method')
building.methods = {{id='mixed_farming', levels=15}, {id='coastal_subsistence', levels=3}}
local split = draw(card_object.items[1])
assert(split['ui/location/icon_method_split.png'] == 1 and split['ui/location/icon_method_mixed_farming.png'] == nil, 'split method')
local storehouse = draw(card_object.items[3])
for name in pairs(storehouse) do assert(not name:find('icon_method_', 1, true), 'storehouse has no method icon') end
local demesne = draw(card_object.items[1])
assert(demesne['ui/location/icon_demesne.png'] == 1, 'demesne kind icon')
building.kind = 'nunnery'
building.methods = {{id='nunnery_farming', levels=1}}
time(2, 2)
local nunnery = draw(card_object.items[1])
assert(nunnery['ui/theme/icon_monastery.png'] == 1, 'nunnery kind icon')
assert(nunnery['ui/location/icon_method_monastic_farming.png'] == 1, 'nunnery method icon')
building.methods = {{id='sea_fishing', levels=2}}
local fishing = draw(card_object.items[1])
assert(fishing['ui/location/icon_method_sea_fishing.png'] == 1, 'sea_fishing method icon')
building.methods = {{id='smelting', levels=1}}
local bloomery = draw(card_object.items[1])
assert(bloomery['ui/location/icon_method_smelting.png'] == 1, 'smelting method icon')
building.methods = {{id='nunnery_farming', levels=1}}
local detail = require('lib.location_detail').new{
  view={width=1800,height=900}, top=function() return 0 end,
  open_character=function() end, on_go=function() end,
}
seen = {}
detail:open('building', 'cards', 'Cards', 1, 2, 2, 0)
assert(seen['ui/location/icon_method_monastic_farming.png'] == 1, 'building detail aliases nunnery_farming to monastic_farming')
local goods_art = require('lib.goods_art')
assert(goods_art.good_icon('white_fish') == 'goods/white_fish', 'white_fish uses own icon')
assert(goods_art.good_icon('eels') == 'goods/eels', 'eels uses own icon')
assert(goods_art.good_icon('shellfish') == 'goods/shellfish', 'shellfish uses own icon')
assert(goods_art.good_icon('wrought_iron') == 'goods/wrought_iron', 'wrought_iron uses own icon')
assert(goods_art.good_icon('unknown_future_good') == 'goods/fallback/unknown', 'unknown fallback kept')
assert(goods_art.method_icon_name('nunnery_farming') == 'icon_method_monastic_farming', 'nunnery_farming alias shared')
"]);
    rig.opened();
}

/// The pops tab of `place` at hour 1 in the look `look`, with `later` as the steps to come. The first pop of `cards` is the same at every hour
/// but hour 8, when another pop of the same kind stands in its place. Notes `pop_card`, a point on the first pop, and `detail` for each click.
fn hourly_pops(place: &str, look: &str, later: &[&str]) -> Rig {
    let first = format!("local place, look = '{place}', '{look}'\n{HOURLY_POPS}");
    let steps: Vec<&str> = std::iter::once(first.as_str())
        .chain(later.iter().copied())
        .collect();
    let mut rig = rig(&steps);
    rig.opened();
    rig
}

const HOURLY_POPS: &str = r#"
VIEWS[1].cards.pops[1].id = "910a2dec89025cc1"
for hour = 2, 7 do VIEWS[hour] = VIEWS[1] end
local other, others = {}, {}
for key, value in pairs(VIEWS[1].cards.pops[1]) do other[key] = value end
other.id = "975835de1c9756ce"
for key, value in pairs(VIEWS[1].cards) do others[key] = value end
others.pops = {other}
VIEWS[8] = {cards = others}
require("lib.location_detail").open = function(_, kind, place, _, index) note("detail " .. kind .. " " .. place .. " " .. index) end
require("lib.list_look").set(look)
time(1, 1); select_place(place, "Pops"); tabs_by_title.Pops:select("pops", true)
local text = require("lib.text"); local real_set = text.set
text.set = function(line, value) real_set(line, value); note("text " .. value) end
local P = require("lib.ui").P
-- The rows have a header above the first pop.
local index, down = look == "rows" and 2 or 1, look == "rows" and 6 or 36
note(string.format("pop_card %g %g", card_object.origin_x + card_object.x + 40 * P,
  card_object.origin_y + card_object.y + card_object.tops[index] + down * P))"#;

/// Presses the first pop, runs the next step and releases at the same point; the clicks so far.
fn press_over_a_step(rig: &mut Rig) -> Vec<String> {
    let (x, y) = ppoint(rig, "pop_card");
    rig.feed(&[PointerEvent::Down(points(x, y))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    rig.feed(&[PointerEvent::Up(points(x, y))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    pop_clicks(rig)
}

#[test]
fn a_card_tooltip_opens_and_stays_open_while_hours_pass_faster_than_its_wait() {
    let mut rig = hourly_pops(
        "cards",
        "cards",
        &[
            "time(2, 2)",
            "time(3, 3)",
            "time(4, 4)",
            "time(5, 5)",
            r#"note("tooltip_open " .. tostring(require("lib.tooltip").close_top()))"#,
        ],
    );
    let (x, y) = ppoint(&rig, "pop_card");
    rig.feed(&[PointerEvent::Move(points(x, y))]);
    // An hour is 10 frames of 16 ms, about half the wait of 0.3 s.
    for hour in 1..=5 {
        if hour > 1 {
            rig.opened();
        }
        for _ in 0..10 {
            rig.deliver_fixture_frame_at(1800, 900, 2);
        }
        let shown = notes(&rig).iter().any(|line| line == "text necessities");
        assert_eq!(shown, hour >= 2, "tooltip shown by the end of hour {hour}");
    }
    rig.opened();
    assert_eq!(pnote(&rig, "tooltip_open"), "tooltip_open true");
}

#[test]
fn a_press_on_a_pop_held_over_a_new_hour_clicks_it_once_in_both_looks() {
    for look in ["cards", "rows"] {
        let mut rig = hourly_pops("cards", look, &["time(2, 2)"]);
        assert_eq!(
            press_over_a_step(&mut rig),
            ["detail pop cards 1"],
            "{look}"
        );
    }
}

#[test]
fn a_press_on_a_pop_card_held_over_a_scroll_step_clicks_nothing() {
    let scroll = "card_object:scroll({unit = 'lines', amount = -1}) note('scroll ' .. card_object:scroll_position())";
    let mut rig = hourly_pops("scrolling", "cards", &[scroll]);
    // The step is 26 points: the same card is still under the pointer.
    assert!(press_over_a_step(&mut rig).is_empty());
    assert_eq!(pnote(&rig, "scroll "), "scroll 26");
}

#[test]
fn a_press_on_a_pop_card_that_another_pop_replaces_clicks_nothing() {
    let mut rig = hourly_pops("cards", "cards", &["time(8, 8)"]);
    let clicks = press_over_a_step(&mut rig);
    assert!(clicks.is_empty(), "{clicks:?}");
    // The card that stands there now takes a press of its own.
    pclick(&mut rig, "pop_card");
    assert_eq!(pop_clicks(&rig), ["detail pop cards 1"]);
}

fn pop_clicks(rig: &Rig) -> Vec<String> {
    notes(rig)
        .into_iter()
        .filter(|line| line.starts_with("detail "))
        .collect()
}
