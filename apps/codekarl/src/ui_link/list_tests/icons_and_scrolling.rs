//! List icon reuse, argument validation, scroll formulas, wheel routing, and visible row keys.

use super::*;

fn icon_reuse_script() -> String {
    format!(
        r##"{HEADER}
local ui = require("lib.ui")
local real_texture = ui.texture
local texture_names = {{}}
local active_icons = {{}}
local function icon_state()
  local count, name = 0, "-"
  for _, active_name in pairs(active_icons) do count = count + 1; name = active_name end
  return count, name
end
ui.texture = function(name)
  local token = real_texture(name)
  texture_names[token] = name
  return token
end
local real_create_quad = render.create_quad
render.create_quad = function(spec)
  local name = texture_names[spec.texture]
  local quad = real_create_quad(spec)
  if name ~= nil and (name:match("^ui/goods/") or name:match("^ui/theme/icon_")) then
    note(string.format("iconquad %s %g %g %g %g %s", name, spec.x, spec.y, spec.width, spec.height, tostring(spec.tint or "-")))
    active_icons[quad] = name
  end
  return quad
end
local real_destroy_quad = render.destroy_quad
render.destroy_quad = function(quad)
  local name = active_icons[quad]
  if name ~= nil then
    active_icons[quad] = nil
    local count = icon_state()
    note(string.format("icon destroy %s remaining %d", name, count))
  end
  return real_destroy_quad(quad)
end
w = windows.new{{title = "Goods", x = 100, y = 50, content_width = 100, content_height = 130}}
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 5, items = {{{{cells = {{{{text = "96.5 (100)", x = 16, align = "left"}}}}, icon = {{name = "location", colour = "#112233"}}}}}}}}
window.on_opened(function()
  local function replace(label, icon)
    lst:set_items({{{{cells = {{{{text = "value", x = 16, align = "left"}}}}, icon = icon}}}})
    local count, name = icon_state()
    note(string.format("icon state %s %d %s", label, count, name))
  end
  replace("oats", {{image = "goods/oats"}})
  replace("barley", {{image = "goods/barley"}})
  replace("theme", {{name = "location", colour = "#112233"}})
  replace("none", nil)
  note("no icon after removal " .. tostring(lst.lines[1].icon == nil))
  local function attempt(icon)
    local ok, err = pcall(lists.new, {{window = w, x = 0, y = 0, width = 100, rows = 1,
      items = {{{{cells = {{{{text = "x", x = 16, align = "left"}}}}, icon = icon}}}}}})
    note("invalid icon " .. tostring(ok) .. " " .. tostring(err):match("list%.new: [^\n]*"))
  end
  attempt({{name = "location", colour = "#ffffff", image = "goods/oats"}})
  attempt({{}})
end)
"##
    )
}

#[test]
fn image_icons_are_full_colour_centered_and_refresh_when_a_reused_row_changes_form() {
    let mut rig = Rig::new(&icon_reuse_script());
    rig.opened();
    let recorded = notes(&rig);
    assert!(
        recorded
            .iter()
            .any(|line| line == "iconquad ui/goods/oats.png 8 4 18 18 -"),
        "image icon is 9x9 UI pixels at (4,2), untinted: {recorded:?}"
    );
    assert!(
        recorded
            .iter()
            .any(|line| line == "iconquad ui/goods/barley.png 8 4 18 18 -"),
        "reused image rows load the replacement image: {recorded:?}"
    );
    assert_eq!(
        recorded
            .iter()
            .filter(|line| line.starts_with("iconquad ui/goods/"))
            .count(),
        2,
        "the replacement image quad is created without a stale third image: {recorded:?}"
    );
    assert_eq!(
        recorded
            .iter()
            .filter(|line| *line == "iconquad ui/theme/icon_location.png 8 2 18 22 #112233")
            .count(),
        2,
        "the existing theme icon and tint survive theme-to-image-to-theme reuse: {recorded:?}"
    );
    assert!(
        recorded
            .iter()
            .any(|line| line == "icon state oats 1 ui/goods/oats.png"),
        "image replacement leaves exactly its one current quad: {recorded:?}"
    );
    for state in [
        "icon state barley 1 ui/goods/barley.png",
        "icon state theme 1 ui/theme/icon_location.png",
        "icon state none 0 -",
    ] {
        assert!(recorded.iter().any(|line| line == state), "{recorded:?}");
    }
    let destroyed = recorded
        .iter()
        .filter(|line| line.starts_with("icon destroy "))
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(
        destroyed,
        [
            "icon destroy ui/theme/icon_location.png remaining 0",
            "icon destroy ui/goods/oats.png remaining 0",
            "icon destroy ui/goods/barley.png remaining 0",
            "icon destroy ui/theme/icon_location.png remaining 0",
        ],
        "each replacement removes the previous quad before leaving the row with its one next icon"
    );
    let refusals = recorded
        .iter()
        .filter(|line| line.contains("invalid icon false"))
        .collect::<Vec<_>>();
    assert_eq!(
        refusals.len(),
        2,
        "both malformed forms are refused: {recorded:?}"
    );
    assert!(
        refusals
            .iter()
            .all(|line| line.contains("name and colour") && line.contains("image"))
    );
}

// ---------------------------------------------------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------------------------------------------------

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "each refused argument is listed with its message in one table"
)]
fn a_bad_argument_is_refused_with_a_message_and_creates_nothing() {
    let script = format!(
        r#"{HEADER}
w = windows.new{{title = "Places", x = 100, y = 50, content_width = 200, content_height = 200}}
gone = windows.new{{title = "Gone", x = 10, y = 10, content_width = 50, content_height = 50}}
gone:close()
local good = {{window = w, x = 0, y = 0, width = 100, rows = 5, items = names(3)}}
local function with(field, value)
  local spec = {{}}
  for k, v in pairs(good) do spec[k] = v end
  spec[field] = value
  return spec
end
window.on_opened(function()
  local cases = {{
    {{"rows 0", with("rows", 0)}},
    {{"rows 257", with("rows", 257)}},
    {{"rows 1.5", with("rows", 1.5)}},
    {{"rows nan", with("rows", 0/0)}},
    {{"rows text", with("rows", "5")}},
    {{"width 0", with("width", 0)}},
    {{"width -4", with("width", -4)}},
    {{"width inf", with("width", 1/0)}},
    {{"width nan", with("width", 0/0)}},
    {{"x nan", with("x", 0/0)}},
    {{"y inf", with("y", 1/0)}},
    {{"items number", with("items", 5)}},
    {{"items object", with("items", {{a = "b"}})}},
    {{"items mixed", with("items", {{"a", 2}})}},
    {{"items sparse", with("items", {{"a", nil, "c"}})}},
    {{"on_select number", with("on_select", 5)}},
    {{"window closed", with("window", gone)}},
    {{"window missing", with("window", nil)}},
    {{"window text", with("window", "w")}},
  }}
  for _, case in ipairs(cases) do
    local ok, err = pcall(lists.new, case[2])
    note(case[1] .. " -> " .. tostring(ok) .. " " .. (tostring(err):match("list%.new: [^\n]*") or tostring(err)))
  end
  local many = {{}}
  for i = 1, 65537 do many[i] = "x" end
  local ok, err = pcall(lists.new, with("items", many))
  note("items 65537 -> " .. tostring(ok) .. " " .. (tostring(err):match("list%.new: [^\n]*") or tostring(err)))
  -- The limits themselves are accepted.
  local edge = lists.new(with("rows", 256))
  note("rows 256 ok")
  edge:destroy()
  local single = lists.new(with("rows", 1))
  note("rows 1 ok")
  single:destroy()
  local narrow = lists.new(with("width", 0.4))
  note("width " .. narrow.width)
  narrow:destroy()
end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    // The window's own quads, before any list but the one the script made at start-up has been refused or made.
    let published = rig.sink.count();
    let quads_before = rig.sink.quads().len();
    let regions_before = rig
        .harness
        .bridge
        .hit_regions()
        .expect("regions")
        .regions()
        .len();
    rig.opened();
    let lines = notes(&rig);
    let refused: Vec<&str> = lines
        .iter()
        .filter(|line| line.contains("-> false"))
        .map(String::as_str)
        .collect();
    assert_eq!(
        refused,
        [
            "rows 0 -> false list.new: rows must be an integer from 1 to 256",
            "rows 257 -> false list.new: rows must be an integer from 1 to 256",
            "rows 1.5 -> false list.new: rows must be an integer from 1 to 256",
            "rows nan -> false list.new: rows must be an integer from 1 to 256",
            "rows text -> false list.new: rows must be an integer from 1 to 256",
            "width 0 -> false list.new: width must be a finite number greater than 0",
            "width -4 -> false list.new: width must be a finite number greater than 0",
            "width inf -> false list.new: width must be a finite number greater than 0",
            "width nan -> false list.new: width must be a finite number greater than 0",
            "x nan -> false list.new: x and y must be finite numbers",
            "y inf -> false list.new: x and y must be finite numbers",
            "items number -> false list.new: items must be an array of strings or rows",
            "items object -> false list.new: items must be an array of strings or rows",
            "items mixed -> false list.new: item 2 is not a string or row table",
            "items sparse -> false list.new: items must be an array of strings or rows",
            "on_select number -> false list.new: on_select must be nil or a function",
            "window closed -> false list.new: window must be an open window",
            "window missing -> false list.new: window must be an open window",
            "window text -> false list.new: window must be an open window",
            "items 65537 -> false list.new: at most 65536 items",
        ]
    );
    // Every refusal came before anything was created, and the accepted limits left nothing behind: the callback made and destroyed
    // three lists, and the scene and the regions are what they were. A width below one UI pixel became one.
    assert!(lines.contains(&"width 2".to_owned()), "{lines:?}");
    assert!(lines.contains(&"rows 256 ok".to_owned()) && lines.contains(&"rows 1 ok".to_owned()));
    assert!(
        rig.sink.count() > published,
        "the callback did publish its create/destroy"
    );
    assert_eq!(rig.sink.quads().len(), quads_before);
    assert_eq!(
        rig.harness
            .bridge
            .hit_regions()
            .expect("regions")
            .regions()
            .len(),
        regions_before
    );
}

// ---------------------------------------------------------------------------------------------------------------------
// The scroll value
// ---------------------------------------------------------------------------------------------------------------------

/// A 3-row list over 100 items at 2 points per pixel, scripted in steps: each `rig.opened()` runs the next one.
fn steps_script(steps: &str) -> String {
    format!(
        r#"{HEADER}
w = windows.new{{title = "Places", x = 100, y = 50, content_width = 200, content_height = 200}}
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 3, items = names(100)}}
function sc(unit, amount)
  lst:on_event({{kind = "scroll", amount = amount, unit = unit}})
  note(string.format("pos=%g s=%g", lst.pos, lst.s))
end
local steps = {{
{steps}
}}
local n = 0
window.on_opened(function()
  n = n + 1
  steps[n]()
end)
"#
    )
}

#[test]
fn the_scroll_formulas_have_literal_positions_for_lines_and_points_at_two_points_per_pixel() {
    // h = 26. A positive amount scrolls toward earlier items (pos falls), a negative one toward later items.
    let steps = [
        ("lines", -1.0, "pos=26 s=26"),
        ("lines", 1.0, "pos=0 s=0"),
        ("lines", -0.5, "pos=13 s=14"),
        ("lines", 0.5, "pos=0 s=0"),
        ("points", -7.0, "pos=7 s=8"),
        ("points", 7.0, "pos=0 s=0"),
        ("points", -0.25, "pos=0.25 s=0"),
        ("points", 0.25, "pos=0 s=0"),
    ];
    let body = steps
        .iter()
        .map(|(unit, amount, _)| format!("function() sc('{unit}', {amount}) end,"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut rig = Rig::new_fixture_body(&steps_script(&body));
    for (index, (_, _, expected)) in steps.iter().enumerate() {
        rig.opened();
        let seen = notes(&rig);
        let last = seen
            .iter()
            .rev()
            .find(|line| line.starts_with("pos="))
            .unwrap();
        assert_eq!(last, expected, "step {}", index + 1);
    }
}

#[test]
fn fractional_remainders_carry_between_events_until_the_sum_crosses_the_snap() {
    let steps = (0..6)
        .map(|_| "function() sc('points', -0.75) end,")
        .collect::<Vec<_>>()
        .join("\n");
    let mut rig = Rig::new_fixture_body(&steps_script(&steps));
    let mut seen = Vec::new();
    for _ in 0..6 {
        rig.opened();
        let lines = notes(&rig);
        seen.push(
            lines
                .iter()
                .rev()
                .find(|line| line.starts_with("pos="))
                .unwrap()
                .clone(),
        );
    }
    // 0.75, 1.5, 2.25, 3.0, 3.75, 4.5 points: the displayed scroll moves by one UI pixel (2 points) when the sum first rounds to 1
    // (at 1.5: 0.75 is below the half), and by the next when it reaches 3.0.
    assert_eq!(
        seen,
        [
            "pos=0.75 s=0",
            "pos=1.5 s=2",
            "pos=2.25 s=2",
            "pos=3 s=4",
            "pos=3.75 s=4",
            "pos=4.5 s=4",
        ]
    );
}

#[test]
fn clamping_discards_the_excess_at_both_ends_and_an_unchanged_scroll_makes_no_scene_call() {
    let script = format!(
        r#"{HEADER}
w = windows.new{{title = "Places", x = 100, y = 50, content_width = 200, content_height = 200}}
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 3, items = names(5)}}
function sc(unit, amount)
  lst:on_event({{kind = "scroll", amount = amount, unit = unit}})
  note(string.format("pos=%g s=%g", lst.pos, lst.s))
end
local steps = {{
  function() sc("points", 50) end,   -- past the top: nothing to discard from, pos stays 0
  function() sc("points", -10) end,  -- and back: from 0 at once
  function() sc("points", -200) end, -- past the end (max_s = 52): clamped
  function() sc("points", 10) end,   -- and back: from the end at once
  function() sc("points", -0.25) end,
}}
local n = 0
window.on_opened(function()
  n = n + 1
  steps[n]()
end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    let step = |rig: &mut Rig| {
        let before = rig.sink.count();
        rig.opened();
        let lines = notes(rig);
        (
            lines
                .iter()
                .rev()
                .find(|line| line.starts_with("pos="))
                .unwrap()
                .clone(),
            rig.sink.count() - before,
        )
    };
    assert_eq!(
        step(&mut rig),
        ("pos=0 s=0".to_owned(), 0),
        "past the top: no change, no scene call"
    );
    assert_eq!(
        step(&mut rig),
        ("pos=10 s=10".to_owned(), 1),
        "from 0 at once"
    );
    assert_eq!(
        step(&mut rig),
        ("pos=52 s=52".to_owned(), 1),
        "clamped to max_s = (5 - 3) * 26"
    );
    assert_eq!(
        step(&mut rig),
        ("pos=42 s=42".to_owned(), 1),
        "from the end at once"
    );
    // A quarter point back toward the end: pos 42.25 snaps to the same 42, so no scene call.
    assert_eq!(step(&mut rig), ("pos=42.25 s=42".to_owned(), 0));
}

// ---------------------------------------------------------------------------------------------------------------------
// The stationary viewport hit and the wheel
// ---------------------------------------------------------------------------------------------------------------------

/// A list of `items` items and 5 rows at the window's content origin (106, 86 at 2 points per pixel), with or without `on_select`.
pub(super) fn routed_script(items: u32, with_select: bool) -> String {
    let select = if with_select {
        ", on_select = function(i) selected[#selected + 1] = i; note('select ' .. i) end"
    } else {
        ""
    };
    format!(
        r#"{HEADER}
w = windows.new{{title = "Places", x = 100, y = 50, content_width = 200, content_height = 200}}
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 5, items = names({items}){select}}}
note("base=" .. lst.base)
window.on_opened(function()
  note("base=" .. lst.base)
  note("keys=" .. (function() local n = 0 for _ in pairs(lst.row_keys) do n = n + 1 end return n end)())
end)
"#
    )
}

fn camera(rig: &Rig) -> Option<ck_map::Camera> {
    crate::map_app::lock(&rig.map).camera()
}

/// The last `update s=...` line.
fn displayed(rig: &Rig) -> String {
    notes(rig)
        .iter()
        .rev()
        .find(|line| line.starts_with("update "))
        .cloned()
        .unwrap_or_default()
}

#[test]
fn the_wheel_over_a_list_without_on_select_reaches_it_over_its_rows_and_scrolls_both_ways_and_never_zooms_the_map()
 {
    let mut rig = Rig::new_fixture_body(&routed_script(20, false));
    rig.opened();
    let area = format!("{}_area", note_of(&rig, "base"));
    let map = camera(&rig);
    // Over the rows area (no row has a key): the wheel one line toward later items, then back.
    rig.feed(&[scroll_lines(150.0, 100.0, -1)]);
    rig.deliver_fixture_frame();
    assert!(
        notes(&rig).contains(&format!("events=scroll:{area}:true")),
        "{:?}",
        notes(&rig)
    );
    assert_eq!(displayed(&rig), "update s=26 pos=26");
    rig.feed(&[scroll_lines(150.0, 200.0, 1)]);
    rig.deliver_fixture_frame();
    assert_eq!(displayed(&rig), "update s=0 pos=0");
    // To the end, and back from it: the viewport is still under the pointer at every scroll position.
    rig.feed(&[scroll_lines(110.0, 90.0, -40)]);
    rig.deliver_fixture_frame();
    assert_eq!(displayed(&rig), "update s=390 pos=390");
    rig.feed(&[scroll_lines(205.0, 215.0, 2)]);
    rig.deliver_fixture_frame();
    assert_eq!(displayed(&rig), "update s=338 pos=338");
    assert_eq!(camera(&rig), map, "the map did not zoom");
}

#[test]
fn the_wheel_over_the_empty_part_of_a_list_reaches_it_with_and_without_on_select() {
    for with_select in [false, true] {
        // Three items in five rows: rows 4 and 5 are empty space inside the viewport.
        let mut rig = Rig::new_fixture_body(&routed_script(3, with_select));
        rig.opened();
        let area = format!("{}_area", note_of(&rig, "base"));
        let map = camera(&rig);
        // y = 86 + 3 * 26 = 164 is where the last row ends.
        assert_eq!(
            rig.key_at(150.0, 190.0).as_deref(),
            Some(area.as_str()),
            "select {with_select}"
        );
        rig.feed(&[scroll_lines(150.0, 190.0, -1)]);
        rig.deliver_fixture_frame();
        assert!(
            notes(&rig).contains(&format!("events=scroll:{area}:true")),
            "select {with_select}: {:?}",
            notes(&rig)
        );
        // Nothing to scroll (max_s is 0), but the wheel was the list's and not the map's.
        assert_eq!(displayed(&rig), "update s=0 pos=0");
        assert_eq!(
            camera(&rig),
            map,
            "select {with_select}: the map did not zoom"
        );
    }
}

#[test]
fn the_wheel_over_a_row_with_on_select_reaches_the_list_through_the_row_key() {
    let mut rig = Rig::new_fixture_body(&routed_script(20, true));
    rig.opened();
    let base = note_of(&rig, "base");
    let map = camera(&rig);
    // Row 2 is at y 112..138: its centre is (150, 125).
    assert_eq!(rig.key_at(150.0, 125.0), Some(format!("{base}_row_2")));
    rig.feed(&[scroll_points(150.0, 125.0, -30)]);
    rig.deliver_fixture_frame();
    assert!(
        notes(&rig).contains(&format!("events=scroll:{base}_row_2:true")),
        "{:?}",
        notes(&rig)
    );
    assert_eq!(displayed(&rig), "update s=30 pos=30");
    assert_eq!(camera(&rig), map, "the map did not zoom");
    // With the map: a scroll outside the window's frame zooms it, so the checks above are not vacuous.
    rig.feed(&[scroll_lines(390.0, 300.0, 1)]);
    rig.deliver_fixture_frame();
    assert_ne!(
        camera(&rig),
        map,
        "a wheel away from every region zooms the map"
    );
}

// ---------------------------------------------------------------------------------------------------------------------
// Row keys
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn only_the_rows_in_view_have_keys_at_most_rows_plus_one_and_scrolling_swaps_them_in_one_callback()
{
    let script = format!(
        r#"{HEADER}
w = windows.new{{title = "Places", x = 100, y = 50, content_width = 200, content_height = 200}}
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 5, items = names(20), on_select = function() end}}
local function keys()
  local out = {{}}
  for i in pairs(lst.row_keys) do out[#out + 1] = i end
  table.sort(out)
  return table.concat(out, ",")
end
local steps = {{
  function() note("keys0=" .. keys()) end,
  function() lst:on_event({{kind = "scroll", amount = -13, unit = "points"}}); note("keys1=" .. keys()) end,
  function() lst:on_event({{kind = "scroll", amount = -2, unit = "lines"}}); note("keys2=" .. keys()) end,
  function() lst:set_pos(lst.max_s); note("keys3=" .. keys()) end,
}}
local n = 0
window.on_opened(function()
  n = n + 1
  steps[n]()
  note("base=" .. lst.base)
end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    rig.opened();
    // At s = 0 rows 1 to 5 are in view, and only they have keys.
    assert_eq!(note_of(&rig, "keys0"), "1,2,3,4,5");
    let base = note_of(&rig, "base");
    for row in 1..=5 {
        let y = 86.0 + 26.0 * f64::from(row - 1) + 13.0;
        assert_eq!(rig.key_at(150.0, y), Some(format!("{base}_row_{row}")));
    }
    // A half row (13 points snaps to 14): row 1 is cut at the top and row 6 shows at the bottom, 6 = rows + 1 keys; one callback
    // published the offset and the key swap together, as one frame.
    let published = rig.sink.count();
    rig.opened();
    assert_eq!(rig.sink.count(), published + 1);
    assert_eq!(note_of(&rig, "keys1"), "1,2,3,4,5,6");
    assert_eq!(rig.key_at(150.0, 90.0), Some(format!("{base}_row_1")));
    assert_eq!(rig.key_at(150.0, 210.0), Some(format!("{base}_row_6")));
    // Two more rows (s = 14 + 52 = 66): rows 3 to 8 are in view.
    rig.opened();
    assert_eq!(note_of(&rig, "keys2"), "3,4,5,6,7,8");
    assert_ne!(rig.key_at(150.0, 90.0), Some(format!("{base}_row_1")));
    // At the end (s = 390): rows 16 to 20.
    rig.opened();
    assert_eq!(note_of(&rig, "keys3"), "16,17,18,19,20");
}
