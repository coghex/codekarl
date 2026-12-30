//! List number tints, balance bars, over-limit cells, hover/press highlights, and retired keys.

use super::*;

// ---------------------------------------------------------------------------------------------------------------------
// Selecting a row
// ---------------------------------------------------------------------------------------------------------------------

/// The highlight quads of the rows group (the only ones as wide as a row of the list and as high as one), hover first. The lists of
/// these tests overflow, so a row is 5 UI pixels (10 points) narrower than the 100-point view (CK-299).
fn highlights(rig: &Rig) -> Vec<Rect> {
    quads_clipped_to(rig, (106.0, 86.0, 100.0, 130.0))
        .into_iter()
        .filter(|rect| (rect.2, rect.3) == (90.0, 26.0))
        .collect()
}

fn list_runs_at(rig: &Rig, y: u32) -> Vec<String> {
    notes(rig)
        .into_iter()
        .filter(|line| line.starts_with(&format!("line 2 {y} ")))
        .collect()
}

#[test]
fn number_lists_use_number_and_highlight_tints_and_plain_lists_stay_plain() {
    let script = format!(
        r#"{HEADER}
local text = require("lib.text")
local real_set = text.set
text.set = function(line, content) real_set(line, content); line.ck_test_text = content end
local real_segments = text.set_segments
text.set_segments = function(line, segments)
  real_segments(line, segments)
  local parts, content = {{}}, {{}}
  for _, segment in ipairs(segments) do
    parts[#parts + 1] = tostring(segment.colour or line.colour) .. "=" .. segment.text
    content[#content + 1] = segment.text
  end
  line.ck_test_runs = table.concat(parts, "|")
  line.ck_test_text = table.concat(content)
end
local real_move = text.move
text.move = function(line, x, y)
  real_move(line, x, y)
  if line.ck_test_text ~= nil then
    note(string.format("line %g %g %s", line.x, line.y, line.ck_test_runs or (line.colour .. "=" .. line.ck_test_text)))
  end
end
w = windows.new{{title = "Numbers", x = 100, y = 50, content_width = 200, content_height = 200}}
local cells = {{{{text = "412", x = 1, align = "left"}}}}
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 4, numbers = true, items = {{{{cells = cells}}, {{cells = cells}}, {{cells = cells}}, {{cells = cells}}, {{cells = cells}}, {{cells = cells}}}}, on_select = function() end}}
plain = lists.new{{window = w, x = 0, y = 60, width = 100, rows = 1, items = {{{{cells = cells}}}}, on_select = function() end}}
local function row(i) return lst.row_keys[i] end
local steps = {{
  function() dispatch({{}}, row(2)) end,
  function() dispatch({{ev("down", row(3), 150, 125)}}, row(3)) end,
  function() dispatch({{ev("up", row(3), 150, 125)}}, row(3)) end,
  function() dispatch({{}}, false) end,
  function() lst:set_pos(26); dispatch({{}}, row(3)) end,
  function() lst:set_items({{{{cells = cells}}, {{cells = cells}}, {{cells = cells}}, {{cells = cells}}, {{cells = cells}}, {{cells = cells}}}}) end,
}}
local n = 0
window.on_opened(function() n = n + 1; steps[n]() end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    rig.opened();
    let first = list_runs_at(&rig, 2);
    let hovered = list_runs_at(&rig, 28);
    assert!(
        first.iter().any(|line| line.ends_with("#5fb35a=412")),
        "{first:?}"
    );
    assert!(
        hovered.iter().any(|line| line.ends_with("#d4a8d7=412")),
        "{hovered:?}"
    );
    assert!(
        notes(&rig).iter().any(|line| line.ends_with("#ece3cb=412")),
        "a list without numbers keeps its text colour: {:?}",
        notes(&rig)
    );

    rig.opened();
    let previous_hover = list_runs_at(&rig, 28);
    let pressed = list_runs_at(&rig, 54);
    assert!(
        previous_hover
            .iter()
            .any(|line| line.ends_with("#5fb35a=412")),
        "{previous_hover:?}"
    );
    assert!(
        pressed.iter().any(|line| line.ends_with("#d4a8d7=412")),
        "{pressed:?}"
    );
    rig.opened();
    assert!(
        list_runs_at(&rig, 54)
            .iter()
            .any(|line| line.ends_with("#d4a8d7=412"))
    );
    rig.opened();
    assert!(
        list_runs_at(&rig, 54)
            .iter()
            .any(|line| line.ends_with("#5fb35a=412"))
    );
    rig.opened();
    assert!(
        list_runs_at(&rig, 54)
            .iter()
            .any(|line| line.ends_with("#d4a8d7=412")),
        "scroll keeps hovered colour"
    );
    rig.opened();
    assert!(
        list_runs_at(&rig, 54)
            .iter()
            .any(|line| line.ends_with("#d4a8d7=412")),
        "set_items keeps hovered colour"
    );
}

#[test]
fn bars_validate_draw_the_centered_balance_and_refresh_or_disappear_with_items() {
    let script = format!(
        r#"{HEADER}
w = windows.new{{title = "Bars", x = 100, y = 50, content_width = 200, content_height = 200}}
local function item(value)
  return {{cells = {{{{text = "good", x = 1, align = "left"}}}}, bar = {{x = 10, width = 46, value = value}}}}
end
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 5, items = {{item(0), item(0), item(0), item(nil), item(0)}}}}
local n = 0
window.on_opened(function()
  n = n + 1
  if n == 1 then
    lst:set_items({{item(-210 / 820), item(1), item(-5 / 510), item(nil), item(0)}})
  elseif n == 2 then
    lst:set_items({{item(1)}})
  elseif n == 3 then
    lst:set_items({{{{cells = {{{{text = "gone", x = 1, align = "left"}}}}}}}})
  end
end)
"#
    );
    let tint =
        |red: u8, green: u8, blue: u8| ck_render_2d::Tint::from_straight(red, green, blue, 255);
    let rects = |rig: &Rig, wanted| {
        rig.sink
            .quads()
            .into_iter()
            .filter(|quad| quad.tint == wanted)
            .map(|quad| (quad.x, quad.y, quad.width, quad.height))
            .collect::<Vec<_>>()
    };
    let mut rig = Rig::new_fixture_body(&script);
    rig.opened();
    let track = tint(0x3a, 0x33, 0x26);
    let dim = tint(0x9a, 0x92, 0x7e);
    let deficit = tint(0x4a, 0x7f, 0xd6);
    let surplus = tint(0xd9, 0x70, 0x2b);
    assert_eq!(
        rects(&rig, track),
        [
            (126.0, 96.0, 92.0, 6.0),
            (126.0, 122.0, 92.0, 6.0),
            (126.0, 148.0, 92.0, 6.0),
            (126.0, 174.0, 92.0, 6.0),
            (126.0, 200.0, 92.0, 6.0),
        ],
        "each row carries a full-width track"
    );
    assert_eq!(
        rects(&rig, dim),
        [
            (172.0, 94.0, 2.0, 10.0),
            (172.0, 120.0, 2.0, 10.0),
            (172.0, 146.0, 2.0, 10.0),
            (172.0, 172.0, 2.0, 10.0),
            (172.0, 198.0, 2.0, 10.0),
        ],
        "the tick is centred and extends one pixel beyond the track"
    );
    assert_eq!(rects(&rig, deficit), [(160.0, 96.0, 12.0, 6.0)]);
    assert_eq!(rects(&rig, surplus), [(174.0, 122.0, 44.0, 6.0)]);
    rig.opened();
    assert_eq!(rects(&rig, deficit), []);
    assert_eq!(rects(&rig, surplus), [(174.0, 96.0, 44.0, 6.0)]);
    rig.opened();
    assert_eq!(rects(&rig, track), [], "removing a bar removes its quads");
    assert_eq!(rects(&rig, dim), []);
}

#[test]
fn bar_hits_use_provider_units_after_scroll_and_window_movement() {
    let script = format!(
        r#"{HEADER}
local tooltip = require("lib.tooltip")
local providers = {{}}
local attach = tooltip.attach
tooltip.attach = function(key, source) providers[key] = source; return attach(key, source) end
w = windows.new{{title = "Bars", x = 100, y = 50, content_width = 200, content_height = 104}}
local function item(label)
  return {{cells = {{{{text = "g", x = 1, align = "left"}}}}, bar = {{x = 10, width = 46, value = -1}},
    tooltip = function(_, _, cell) return {{"price"}}, tostring(cell) end}}
end
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 4, tooltips = true,
  items = {{item("first"), item("second"), item("third"), item("fourth"), item("fifth")}}}}
local function report(name, key, dx)
  local x = lst.origin_x + lst.x + dx
  local y = lst.origin_y + lst.y - lst.s + 3
  local _, part = providers[key](x, y)
  note(name .. "=" .. tostring(part))
end
window.on_opened(function()
  report("before", lst.row_keys[1], 10 * P - 1)
  report("edge", lst.row_keys[1], 10 * P)
  lst:scroll({{amount = -1, unit = "lines"}})
  report("scrolled", lst.row_keys[2], 10 * P)
  w:move_to(130, 60)
  report("moved", lst.row_keys[2], 10 * P)
end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    rig.opened();
    let lines = notes(&rig);
    for expected in ["before=nil", "edge=bar", "scrolled=bar", "moved=bar"] {
        assert!(
            lines.iter().any(|line| line == expected),
            "{expected}: {lines:?}"
        );
    }
}

#[test]
fn bar_admission_rejects_invalid_values_before_drawing_and_keeps_the_old_items() {
    let script = format!(
        r#"{HEADER}
w = windows.new{{title = "Bars", x = 100, y = 50, content_width = 200, content_height = 200}}
local function attempt(name, bar)
  local ok, err = pcall(function()
    return lists.new{{window = w, x = 0, y = 0, width = 100, rows = 1,
      items = {{{{cells = {{{{text = "x", x = 1, align = "left"}}}}, bar = bar}}}}}}
  end)
  note(name .. " " .. tostring(ok) .. " " .. tostring(err))
end
attempt("not_table", 5)
attempt("missing_x", {{width = 3}})
attempt("negative_x", {{x = -1, width = 3}})
attempt("fraction_x", {{x = 1.5, width = 3}})
attempt("nan_x", {{x = 0/0, width = 3}})
attempt("missing_width", {{x = 0}})
attempt("zero_width", {{x = 0, width = 0}})
attempt("small_width", {{x = 0, width = 2}})
attempt("fraction_width", {{x = 0, width = 3.5}})
attempt("infinite_width", {{x = 0, width = math.huge}})
attempt("high", {{x = 0, width = 3, value = 1.5}})
attempt("low", {{x = 0, width = 3, value = -2}})
attempt("nan_value", {{x = 0, width = 3, value = 0/0}})
attempt("text_value", {{x = 0, width = 3, value = "half"}})
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 1,
  items = {{{{cells = {{{{text = "kept", x = 1, align = "left"}}}}, bar = {{x = 1, width = 3}}}}}}}}
local ok, err = pcall(function()
  lst:set_items({{{{cells = {{{{text = "bad", x = 1, align = "left"}}}}, bar = {{x = -1, width = 3}}}}}})
end)
note("set_items " .. tostring(ok) .. " " .. tostring(err) .. " text=" .. lst.items[1].cells[1].text)
for _, value in ipairs({{-1, 0, 1}}) do
  local kept = lists.new{{window = w, x = 0, y = 30, width = 100, rows = 1,
    items = {{{{cells = {{{{text = "valid", x = 1, align = "left"}}}}, bar = {{x = 0, width = 3, value = value}}}}}}}}
  kept:destroy()
end
local no_value = lists.new{{window = w, x = 0, y = 60, width = 100, rows = 1,
  items = {{{{cells = {{{{text = "valid", x = 1, align = "left"}}}}, bar = {{x = 0, width = 3}}}}}}}}
no_value:destroy()
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    rig.opened();
    let lines = notes(&rig);
    for name in [
        "not_table",
        "missing_x",
        "negative_x",
        "fraction_x",
        "nan_x",
        "missing_width",
        "zero_width",
        "small_width",
        "fraction_width",
        "infinite_width",
        "high",
        "low",
        "nan_value",
        "text_value",
    ] {
        assert!(
            lines.iter().any(|line| line.contains(&format!("{name} false "))
                && line.contains("list.new: item 1 bar needs whole x >= 0, whole width >= 3 and a value from -1 to 1 or nil")),
            "{name}: {lines:?}"
        );
    }
    assert!(
        lines.iter().any(|line| line.contains("set_items false ")
            && line.contains("list:set_items: item 1 bar needs whole x >= 0, whole width >= 3 and a value from -1 to 1 or nil")
            && line.ends_with("text=kept")),
        "invalid replacement leaves the old checked row in place: {lines:?}"
    );
}

#[test]
fn over_limit_cells_keep_their_colour_through_highlight_release_scroll_and_replacement() {
    let script = format!(
        r#"{HEADER}
local text = require("lib.text")
local real_set_segments = text.set_segments
text.set_segments = function(line, segments)
  real_set_segments(line, segments)
  local parts, content = {{}}, {{}}
  for _, segment in ipairs(segments) do
    parts[#parts + 1] = tostring(segment.colour or line.colour) .. "=" .. segment.text
    content[#content + 1] = segment.text
  end
  line.ck_test_runs = table.concat(parts, "|")
  line.ck_test_text = table.concat(content)
end
local real_move = text.move
text.move = function(line, x, y)
  real_move(line, x, y)
  if line.ck_test_text ~= nil then note(string.format("line %g %g %s", line.x, line.y, line.ck_test_runs)) end
end
w = windows.new{{title = "Limits", kind = "place", x = 100, y = 50, content_width = 200, content_height = 200}}
local function item(value, limit)
  return {{cells = {{
    {{text = value .. "%", x = 1, align = "left", over_limit = value > limit}},
    {{text = " / ", x = 45, align = "left"}},
    {{text = tostring(limit), x = 66, align = "left"}},
  }}}}
end
local items = {{item(112, 100), item(100, 100), item(113, 100), item(90, 100), item(80, 100), item(70, 100)}}
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 3, numbers = true, items = items,
  on_select = function() end}}
local function row(i) return lst.row_keys[i] end
local steps = {{
  function() dispatch({{}}, row(1)) end,
  function() dispatch({{ev("down", row(1), 150, 75)}}, row(1)) end,
  function() dispatch({{ev("up", row(1), 150, 75)}}, row(1)) end,
  function() dispatch({{}}, false) end,
  function() lst:set_pos(26); dispatch({{}}, row(3)) end,
  function() lst:set_items(items); dispatch({{}}, row(3)) end,
}}
local n = 0
window.on_opened(function() n = n + 1; steps[n]() end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    for _ in 0..6 {
        rig.opened();
    }
    let recorded = notes(&rig);
    assert!(
        recorded.iter().any(|line| line.ends_with("#f66155=112%"))
            && recorded.iter().any(|line| line.ends_with("#5fb35a=100")),
        "the limit numerator is red and its denominator remains green: {recorded:?}"
    );
    assert!(
        recorded.iter().any(|line| line.ends_with("#4b0b06=112%"))
            && recorded.iter().any(|line| line.ends_with("#5fb35a=100")),
        "hovered and pressed place rows use the dark over-limit highlight: {recorded:?}"
    );
    assert!(
        recorded.iter().any(|line| line.ends_with("#5fb35a=100%"))
            && recorded.iter().any(|line| line.ends_with("#5fb35a=100")),
        "at-limit numbers stay green: {recorded:?}"
    );
    // Scroll and set_items both redraw the still-highlighted over-limit item in the place highlight colour.
    assert!(
        recorded
            .iter()
            .filter(|line| line.ends_with("#4b0b06=113%"))
            .count()
            >= 2,
        "the over-limit marker survives scroll and checked_items copying: {recorded:?}"
    );
    assert!(
        recorded.iter().any(|line| line.ends_with("#663069=100")),
        "the highlighted denominator keeps its ordinary highlighted number colour: {recorded:?}"
    );
}

#[test]
fn a_click_selects_once_and_overflow_cancel_a_stray_up_or_an_up_outside_select_nothing() {
    let script = format!(
        r#"{HEADER}
w = windows.new{{title = "Places", x = 100, y = 50, content_width = 200, content_height = 200}}
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 5, items = names(20),
  on_select = function(i) selected[#selected + 1] = i end}}
local function row(i) return lst.row_keys[i] end
local steps = {{
  -- a click on row 3: down, up
  function() dispatch({{ev("down", row(3), 150, 125)}}); dispatch({{ev("up", row(3), 150, 125)}}) end,
  -- the same in one packet
  function() dispatch({{ev("down", row(4), 150, 151), ev("up", row(4), 150, 151)}}) end,
  -- an up with no down of its own
  function() dispatch({{ev("up", row(2), 150, 99)}}) end,
  -- the down of one row and the up of another: the second row was never pressed
  function() dispatch({{ev("down", row(1), 150, 90)}}); dispatch({{ev("up", row(2), 150, 99)}}) end,
  -- cancel in between
  function() dispatch({{ev("down", row(5), 150, 177)}}); dispatch({{ev("cancel", row(5), 150, 177)}}); dispatch({{ev("up", row(5), 150, 177)}}) end,
  -- the up outside the row's published rectangle (inside = false)
  function() dispatch({{ev("down", row(5), 150, 177)}}); dispatch({{ev("up", row(5), 150, 230, false)}}) end,
  -- overflow in between: clicks nothing and releases the row
  function() dispatch({{ev("down", row(2), 150, 99)}}); dispatch({{}}, false, true); dispatch({{ev("up", row(2), 150, 99)}}) end,
  -- an overflow packet with a retained down and up
  function() dispatch({{ev("down", row(2), 150, 99), ev("up", row(2), 150, 99)}}, false, true) end,
  -- and a fresh click afterwards still selects
  function() dispatch({{ev("down", row(2), 150, 99)}}); dispatch({{ev("up", row(2), 150, 99)}}) end,
}}
local n = 0
window.on_opened(function()
  n = n + 1
  steps[n]()
  note("selected=" .. table.concat(selected, ","))
end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    let expected = [
        "3", "3,4", "3,4", "3,4", "3,4", "3,4", "3,4", "3,4", "3,4,2",
    ];
    for (index, expected) in expected.iter().enumerate() {
        rig.opened();
        assert_eq!(note_of(&rig, "selected"), *expected, "step {}", index + 1);
    }
}

#[test]
fn a_hovered_row_and_a_pressed_row_show_the_white_highlight_in_the_themes_row_colours() {
    let tint =
        |red: u8, green: u8, blue: u8| ck_render_2d::Tint::from_straight(red, green, blue, 255);
    let script = |drive: &str| {
        format!(
            r#"{HEADER}
w = windows.new{{title = "Places", x = 100, y = 50, content_width = 200, content_height = 200}}
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 5, items = names(20), on_select = function() end}}
local function row(i) return lst.row_keys[i] end
window.on_opened(function() {drive} end)
"#
        )
    };
    let shown = |rig: &Rig| -> Vec<(Rect, ck_render_2d::Tint)> {
        rig.sink
            .quads()
            .iter()
            .filter(|quad| (quad.width, quad.height) == (90.0, 26.0) && quad.x > -1.0e11)
            .map(|quad| ((quad.x, quad.y, quad.width, quad.height), quad.tint))
            .collect()
    };
    // The Places window is kind `window`: row_hover is its outline (#6e130f), row_pressed its hot colour (#a71d17). Row 3 is the
    // third row of the list at the content origin (106, 86): y 86 + 2 * 26 = 138.
    let mut rig = Rig::new(&script("dispatch({}, row(3))"));
    rig.opened();
    assert_eq!(
        shown(&rig),
        [((106.0, 138.0, 90.0, 26.0), tint(0x6e, 0x13, 0x0f))]
    );
    let mut rig = Rig::new(&script("dispatch({ev('down', row(3), 150, 125)}, row(3))"));
    rig.opened();
    assert_eq!(
        shown(&rig),
        [((106.0, 138.0, 90.0, 26.0), tint(0xa7, 0x1d, 0x17))]
    );
    // The highlight is the shared `white` texture: nothing loads the old button art.
    assert!(
        !std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/ui/button")
            .exists()
    );
}

#[test]
fn rows_have_the_hover_and_pressed_looks_drawn_by_quads_parked_when_unused() {
    let script = format!(
        r#"{HEADER}
w = windows.new{{title = "Places", x = 100, y = 50, content_width = 200, content_height = 200}}
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 5, items = names(20), on_select = function() end}}
local function row(i) return lst.row_keys[i] end
local steps = {{
  function() dispatch({{}}, row(3)) end,
  function() dispatch({{ev("down", row(3), 150, 125)}}, row(3)) end,
  function() dispatch({{ev("up", row(3), 150, 125)}}, row(3)) end,
  function() dispatch({{}}, false) end,
}}
local n = 0
window.on_opened(function() n = n + 1; steps[n]() end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    let parked = |rect: Rect| rect.0 < -1.0e11;
    let before = highlights(&rig);
    assert_eq!(before.len(), 2, "a hover and a pressed quad");
    assert!(parked(before[0]) && parked(before[1]), "{before:?}");
    // Hover on row 3 (local y 52): the hover quad moves onto it.
    rig.opened();
    let hovered = highlights(&rig);
    assert_eq!((hovered[0].0, hovered[0].1), (106.0, 86.0 + 52.0));
    assert!(parked(hovered[1]));
    // Pressed: the pressed quad takes the row and the hover look steps aside.
    rig.opened();
    let pressed = highlights(&rig);
    assert!(parked(pressed[0]), "{pressed:?}");
    assert_eq!((pressed[1].0, pressed[1].1), (106.0, 86.0 + 52.0));
    // Released while still over it: hover again.
    rig.opened();
    let released = highlights(&rig);
    assert_eq!((released[0].0, released[0].1), (106.0, 86.0 + 52.0));
    assert!(parked(released[1]));
    // The pointer leaves.
    rig.opened();
    let left = highlights(&rig);
    assert!(parked(left[0]) && parked(left[1]), "{left:?}");
}

#[test]
fn a_press_selects_the_item_as_displayed_whatever_the_scroll_when_the_ui_dispatches_it() {
    let mut rig = Rig::new_fixture_body(&format!(
        "{}\nwindow.on_opened(function() lst:on_event({{kind = 'scroll', amount = -3, unit = 'lines'}}) end)",
        routed_script(20, true)
    ));
    let base = note_of(&rig, "base");
    // The player presses and releases on the row at (150, 125): item 2 (displayed at s = 0).
    assert_eq!(rig.key_at(150.0, 125.0), Some(format!("{base}_row_2")));
    rig.feed(&[
        PointerEvent::Down(points(150.0, 125.0)),
        PointerEvent::Up(points(150.0, 125.0)),
    ]);
    // Before the UI dispatches the click, the UI itself scrolls three rows: the item under that point is another now.
    rig.opened();
    assert_eq!(rig.key_at(150.0, 125.0), Some(format!("{base}_row_5")));
    rig.deliver_fixture_frame();
    // The click is on item 2: the one the player pointed at.
    assert!(
        notes(&rig).contains(&"select 2".to_owned()),
        "{:?}",
        notes(&rig)
    );
    assert!(!notes(&rig).contains(&"select 5".to_owned()));
}

#[test]
fn a_row_key_removed_while_its_row_is_pressed_cancels_the_press_and_selects_nothing() {
    let mut rig = Rig::new_fixture_body(&format!(
        "{}\nwindow.on_opened(function() lst:on_event({{kind = 'scroll', amount = -4, unit = 'lines'}}) end)",
        routed_script(20, true)
    ));
    let base = note_of(&rig, "base");
    rig.feed(&[PointerEvent::Down(points(150.0, 125.0))]);
    rig.deliver_fixture_frame();
    assert_eq!(rig.key_at(150.0, 125.0), Some(format!("{base}_row_2")));
    assert!(notes(&rig).contains(&format!("events=down:{base}_row_2:true")));
    // The UI scrolls four rows (104 points): row 2 leaves the view and its key is removed.
    let before = highlights(&rig);
    assert_eq!(before.len(), 2);
    rig.opened();
    assert_ne!(rig.key_at(150.0, 125.0), Some(format!("{base}_row_2")));
    // The router cancels the gesture it held for the removed key; the release then selects nothing.
    rig.feed(&[PointerEvent::Move(points(151.0, 126.0))]);
    rig.feed(&[PointerEvent::Up(points(151.0, 126.0))]);
    rig.deliver_fixture_frame();
    let lines = notes(&rig);
    assert!(
        lines
            .iter()
            .any(|line| line.contains(&format!("cancel:{base}_row_2"))),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|line| line.starts_with("select ")),
        "{lines:?}"
    );
    // And the pressed look went with the key: the pressed quad is parked (the hover quad follows the pointer, which is over another
    // row now).
    assert!(highlights(&rig)[1].0 < -1.0e11, "{:?}", highlights(&rig));
}

/// A list destroyed after an edit made outside a dispatch (which retires the removed rows' widgets until the next dispatch ends) is
/// not reached by a packet still naming a retired key: `how` is how it is destroyed, by itself or with its window.
fn retired_key_script(how: &str) -> String {
    format!(
        r#"{}
window.on_opened(function()
  local retired = lst.row_keys[2]
  -- Outside any dispatch (a game callback or a layout would do it): row 2 leaves the view; its widget is retired, not unregistered.
  lst:on_event({{kind = 'scroll', amount = -4, unit = 'lines'}})
  note("retired=" .. tostring(lst.row_keys[2] == nil and pointer.widget(retired) ~= nil))
  {how}
  note("closed=" .. tostring(lst.closed))
  note("widget=" .. tostring(pointer.widget(retired) ~= nil))
  -- The packet was routed against the frame the player pointed at: it still names the retired key, hovered and as events.
  local ok, err = pcall(dispatch, {{ev("down", retired, 150, 125), ev("up", retired, 150, 125)}}, retired)
  note("packet=" .. tostring(ok) .. " " .. tostring(ok and "" or err))
  ok, err = pcall(dispatch, {{}}, false)
  note("leave=" .. tostring(ok) .. " " .. tostring(ok and "" or err))
  ok, err = pcall(dispatch, {{}}, false, true)
  note("overflow=" .. tostring(ok) .. " " .. tostring(ok and "" or err))
end)
"#,
        routed_script(20, true)
    )
}

#[test]
fn a_retired_row_key_cannot_reach_a_list_destroyed_before_the_next_dispatch() {
    for how in ["lst:destroy()", "w:close()"] {
        let mut rig = Rig::new_fixture_body(&retired_key_script(how));
        rig.opened();
        let lines = notes(&rig);
        for expected in [
            "retired=true",
            "closed=true",
            "widget=false",
            "packet=true ",
            "leave=true ",
            "overflow=true ",
        ] {
            assert!(
                lines.contains(&expected.to_owned()),
                "{how}: {expected:?} missing: {lines:?}"
            );
        }
        assert!(
            !lines.iter().any(|line| line.starts_with("select ")),
            "{how}: {lines:?}"
        );
    }
}
