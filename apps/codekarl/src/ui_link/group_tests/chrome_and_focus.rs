use super::*;

#[test]
fn window_chrome_content_and_hit_rectangles_match_the_p2_literals() {
    let script = r#"
local windows = require("lib.window")
local label = require("lib.label")
w = windows.new{title = "A", content_width = 120, content_height = 60, x = 24, y = 30}
label.new{x = 0, y = 0, text = "A", group = w.content}
window.on_opened(function() end)
"#;
    let mut rig = Rig::new(script);
    rig.opened();

    let quads = rig.sink.quads();
    // The chrome in painter order: the body frame (cut 7, both corners: 66 by 53 UI pixels), the title bar (cut 7, top-left, 66 by 15),
    // the title "A" at 8 UI pixels, and the close button (a cut-3 frame of 10 by 15 and its glyph).
    let chrome: Vec<(f64, f64, f64, f64)> = quads[..32]
        .iter()
        .map(|quad| (quad.x, quad.y, quad.width, quad.height))
        .collect();
    let expected = [
        // the body: fill tiles, bands, line tiles, edges
        (24.0, 30.0, 16.0, 16.0),
        (140.0, 120.0, 16.0, 16.0),
        (40.0, 32.0, 114.0, 14.0),
        (26.0, 46.0, 128.0, 74.0),
        (26.0, 120.0, 114.0, 14.0),
        (24.0, 30.0, 16.0, 16.0),
        (140.0, 120.0, 16.0, 16.0),
        (40.0, 30.0, 116.0, 2.0),
        (154.0, 32.0, 2.0, 88.0),
        (26.0, 134.0, 114.0, 2.0),
        (24.0, 46.0, 2.0, 90.0),
        // the title bar: fill tile, bands, line tile, edges
        (24.0, 30.0, 16.0, 16.0),
        (40.0, 32.0, 114.0, 14.0),
        (26.0, 46.0, 128.0, 12.0),
        (24.0, 30.0, 16.0, 16.0),
        (40.0, 30.0, 116.0, 2.0),
        (154.0, 32.0, 2.0, 28.0),
        (26.0, 58.0, 128.0, 2.0),
        (24.0, 46.0, 2.0, 14.0),
        // the title: at x = 8 UI pixels (16 points) in
        (40.0, 34.0, 10.0, 22.0),
        // the close button's frame
        (134.0, 30.0, 8.0, 8.0),
        (146.0, 52.0, 8.0, 8.0),
        (142.0, 32.0, 10.0, 6.0),
        (136.0, 38.0, 16.0, 14.0),
        (136.0, 52.0, 10.0, 6.0),
        (134.0, 30.0, 8.0, 8.0),
        (146.0, 52.0, 8.0, 8.0),
        (142.0, 30.0, 12.0, 2.0),
        (152.0, 32.0, 2.0, 20.0),
        (136.0, 58.0, 10.0, 2.0),
        (134.0, 38.0, 2.0, 22.0),
        // and its glyph, centred in the button
        (138.0, 34.0, 10.0, 22.0),
    ];
    assert_eq!(chrome, expected);
    let content = quads
        .iter()
        .find(|quad| quad.clip.is_some())
        .expect("content label quad");
    assert_eq!((content.x, content.y), (30.0, 66.0));
    assert_eq!(
        content.clip.unwrap(),
        ck_render_2d::PointRect {
            x: 30.0,
            y: 66.0,
            width: 120.0,
            height: 60.0
        }
    );

    let regions = rig.harness.bridge.hit_regions().unwrap();
    let rect = |key: &str| {
        regions
            .regions()
            .iter()
            .find(|region| region.key() == key)
            .unwrap()
            .rect()
    };
    assert_eq!(
        rect("window_frame_1"),
        HitRect::from_points(24.0, 30.0, 132.0, 106.0).unwrap()
    );
    assert_eq!(
        rect("window_title_2"),
        HitRect::from_points(24.0, 30.0, 110.0, 30.0).unwrap()
    );
    assert_eq!(
        rect("button_3"),
        HitRect::from_points(134.0, 30.0, 20.0, 30.0).unwrap()
    );
}

#[test]
fn a_place_windows_chrome_has_the_cyan_outline_the_amber_divider_and_dark_title_text_and_a_window_has_no_divider()
 {
    let tint =
        |red: u8, green: u8, blue: u8| ck_render_2d::Tint::from_straight(red, green, blue, 255);
    let (body, cyan, amber, dark, red, light) = (
        tint(0x15, 0x11, 0x0a),
        tint(0x4f, 0xb3, 0xc8),
        tint(0xc9, 0x93, 0x2e),
        tint(0x15, 0x11, 0x0a),
        tint(0x6e, 0x13, 0x0f),
        tint(0xec, 0xe3, 0xcb),
    );
    let script = |kind: &str| {
        format!(
            r#"
local windows = require("lib.window")
w = windows.new{{title = "A", kind = "{kind}", content_width = 120, content_height = 60, x = 24, y = 30}}
window.on_opened(function() end)
"#
        )
    };
    // A place window (P = 2): the body frame (11 quads) fills near-black and outlines cyan; the title bar (8 quads) is cyan; the divider
    // (quad 19) is one amber UI pixel high on the row under the title bar, from the second to the second-to-last column; the title is
    // dark; the close button is a title-style button: cyan, with a dark glyph.
    let mut rig = Rig::new(&script("place"));
    rig.opened();
    let quads = rig.sink.quads();
    for (index, quad) in quads[..11].iter().enumerate() {
        assert_eq!(
            quad.tint,
            if index < 5 { body } else { cyan },
            "body quad {index}"
        );
    }
    for (index, quad) in quads[11..19].iter().enumerate() {
        assert_eq!(quad.tint, cyan, "title bar quad {index}");
    }
    let divider = &quads[19];
    assert_eq!(
        (divider.x, divider.y, divider.width, divider.height),
        (26.0, 60.0, 128.0, 2.0)
    );
    assert_eq!(divider.tint, amber);
    assert_eq!(quads[20].tint, dark, "the title");
    for (index, quad) in quads[21..32].iter().enumerate() {
        assert_eq!(quad.tint, cyan, "close button frame quad {index}");
    }
    assert_eq!(quads[32].tint, dark, "the close button's glyph");
    assert_eq!(quads.len(), 33);
    // A window of the default kind: the red outline and no divider; the title and the close glyph are the text colour on the red bar.
    let mut rig = Rig::new(&script("window"));
    rig.opened();
    let quads = rig.sink.quads();
    for (index, quad) in quads[..11].iter().enumerate() {
        assert_eq!(
            quad.tint,
            if index < 5 { body } else { red },
            "body quad {index}"
        );
    }
    assert_eq!(
        quads[19].tint, light,
        "the title follows the title bar directly: no divider quad"
    );
    assert_eq!(quads.len(), 32);
}

#[test]
fn an_unowned_key_does_not_raise_a_window_and_escape_closes_only_the_top() {
    let script = r#"
local windows = require("lib.window")
local button = require("lib.button")
first = windows.new{title = "First", content_width = 120, content_height = 60, x = 24, y = 30}
second = windows.new{title = "Second", content_width = 120, content_height = 60, x = 150, y = 30}
button.new{x = 310, y = 200, text = "Free", on_click = function()
  assert(windows.top() == second, "an unowned key does not raise a window")
  click()
end}
window.on_opened(function()
  assert(windows.top() == second)
end)
"#;
    let mut rig = Rig::new(script);
    rig.opened();
    rig.feed(&[down(315.0, 205.0), up(315.0, 205.0)]);
    let summary = rig.deliver();
    assert_eq!(clicks(&summary), 1);

    let escape = r#"
local windows = require("lib.window")
a = windows.new{title = "A", content_width = 20, content_height = 20, x = 10, y = 10}
b = windows.new{title = "B", content_width = 20, content_height = 20, x = 40, y = 10}
window.on_opened(function()
  assert(windows.top() == b)
  assert(windows.close_request("key") == false and b.closed and windows.top() == a,
    "Escape closes the top and leaves the other window")
  assert(windows.close_request("key") == false and a.closed and windows.top() == nil,
    "second Escape closes the remaining window")
  assert(windows.close_request("key") == true, "Escape with no windows requests application close")
  assert(windows.close_request("button") == true, "the OS close button always requests application close")
end)
"#;
    let mut rig = Rig::new(escape);
    rig.opened();
}

#[test]
fn escape_closes_the_top_tooltip_then_the_open_list_bar_picker_then_the_top_window_one_each() {
    use super::listbar_tests::{MARKS, PROBE, frame, hover, point, rig as listbar_rig};
    // A locked tooltip (hovered over its source long enough, then left), an open picker and a window: three presses close them in
    // that order, and a fourth asks to quit.
    let mut rig = listbar_rig(
        &format!("new_window(120, 100) new_bar() {MARKS} {PROBE}"),
        &[
            r#"
bar:view({row("a", "ringfort", 1), row("b", "crannog", 2)})
mark("probe", 630, 420)
"#,
            r#"
eq(count_hits("tooltip_panel_"), 1, "the tooltip is open")
bar.filter_button.on_click()
expect(bar.picker ~= nil and not W.closed)
"#,
            r#"
eq(count_hits("tooltip_panel_"), 0, "the first Escape closed the tooltip")
expect(bar.picker ~= nil and not W.closed, "and nothing else")
"#,
            r#"
expect(bar.picker == nil and not W.closed, "the second closed the picker, not the window")
"#,
            r#"
expect(W.closed, "the third closed the window")
"#,
        ],
    );
    rig.opened();
    let probe = point(&rig, "probe");
    hover(&mut rig, probe);
    for _ in 0..150 {
        frame(&mut rig);
    }
    hover(&mut rig, (700.0, 550.0));
    rig.opened();
    assert!(rig.escape(), "Escape closes the tooltip");
    rig.opened();
    assert!(rig.escape(), "Escape closes the picker");
    rig.opened();
    assert!(rig.escape(), "Escape closes the window");
    rig.opened();
    assert!(!rig.escape(), "with nothing else open, Escape asks to quit");
}

#[test]
fn the_production_place_panel_updates_in_place_and_help_raises_on_a_second_click() {
    let script = format!(
        r"
callbacks = {{}}
local windows = require('lib.window')
local lists = require('lib.list')
-- The panel's lists, as they are created: a second selection must update the one panel, not open another.
created_lists = 0
local actual_list_new = lists.new
lists.new = function(spec)
  created_lists = created_lists + 1
  return actual_list_new(spec)
end
game = {{
  on_time = function(callback) callbacks.time = callback end,
  on_select = function(callback) callbacks.select = callback end,
  on_hover = function(callback) callbacks.hover = callback end,
  control = function() end,
  place = function(id, revision)
    return {{id = id, workers = 0, dependents = 0, food_days = 0, footprint_m2 = 0, prepared_m2 = 0, max_buildable_m2 = 0, storage_used_l = 0, storage_capacity_l = 0,
      overflow_lost = 0, prices = {{}}, pops = {{}}, buildings = {{}}}}
  end,
}}
{} 
callbacks.time({{day = 1, month = 1, year = 768, hour = 0, paused = true, speed = 1, economy_revision = 1}})
callbacks.select({{id = 'place-a', name = 'Place A', kind = 'town', size = 2}})
place = windows.top()
place:move_to(200, 200)
callbacks.select({{id = 'place-b', name = 'A Much Longer Place', kind = 'city', size = 7}})
assert(windows.top() == place, 'the second selection updates and raises the existing place window')
assert(place.title == '', 'the place name is no longer drawn as a separate window title')
assert(place.title_items[1].items[1].labels[1] == 'A Much Longer Place', 'the first tab carries the selected place name')
assert(created_lists == 1, 'the update refreshes the one panel list and opens no other')
local x, y = place:position()
assert(x == 200 and y == 200, 'place update preserves its top-left')
-- After each click is dispatched: the first opens Help, the second raises it. (The rig's own update callback replaces any set here.)
local stage = 1
local help
local dispatch = pointer.dispatch
pointer.dispatch = function(events)
  dispatch(events)
  if stage == 1 then
    help = windows.top()
    assert(help ~= place and help.title == 'Help', 'the first Help click opens the Help window')
    place:raise()
    assert(windows.top() == place, 'the place window covers Help')
  elseif stage == 2 then
    assert(windows.top() == help, 'a second Help click raises the existing Help window')
    help:close()
    assert(windows.top() == place, 'closing Help reveals the one updated place window')
    place:close()
    assert(windows.top() == nil, 'there is no duplicate place window')
    window.record('stages done')
  end
  stage = stage + 1
end
",
        include_str!("../../../../../scripts/ui/main.lua")
    );
    let mut rig = Rig::new(&script);
    rig.opened();
    let regions = rig.harness.bridge.hit_regions().expect("published hits");
    // The time bar's buttons come first, in creation order: the three transports, Help (`?`), the event log and the graphs.
    let buttons: Vec<String> = regions
        .regions()
        .iter()
        .take_while(|region| !region.key().starts_with("window_frame_"))
        .filter(|region| region.key().starts_with("button_"))
        .map(|region| region.key().to_owned())
        .collect();
    let help_key = buttons
        .get(3)
        .cloned()
        .expect("the production time bar has a Help button");
    let point = (0..400)
        .flat_map(|y| (0..400).map(move |x| (f64::from(x) + 0.5, f64::from(y) + 0.5)))
        .find(|(x, y)| regions.key_at(points(*x, *y)) == Some(help_key.as_str()))
        .unwrap_or_else(|| {
            panic!(
                "the Help button {help_key} has a point in the viewport; regions: {:?}",
                regions
                    .regions()
                    .iter()
                    .map(ck_render_2d::HitRegion::key)
                    .collect::<Vec<_>>()
            )
        });
    rig.feed(&[down(point.0, point.1), up(point.0, point.1)]);
    let _ = rig.deliver();
    rig.feed(&[down(point.0, point.1), up(point.0, point.1)]);
    let _ = rig.deliver();
    let recorded = rig.tables.lock().unwrap_or_else(PoisonError::into_inner);
    assert!(
        recorded.contains(&ConfigValue::String("stages done".to_owned())),
        "both clicks were checked: {recorded:?}"
    );
}

#[test]
fn a_close_button_click_closes_but_dragging_off_the_close_button_does_not() {
    let script = r#"
local windows = require("lib.window")
w = windows.new{title = "A", content_width = 120, content_height = 60, x = 24, y = 30}
window.on_opened(function()
  local x = 134
  local y = 35
  pointer.dispatch({overflow = false, held = true, events = {{kind = "down", key = w.close_button.key, x = x, y = y, inside = true}}})
  pointer.dispatch({overflow = false, held = false, events = {{kind = "up", key = w.close_button.key, x = 100, y = 60, inside = false}}})
  assert(not w.closed, "press then drag off does not close")
  pointer.dispatch({overflow = false, held = true, events = {{kind = "down", key = w.close_button.key, x = x, y = y, inside = true}}})
  pointer.dispatch({overflow = false, held = false, events = {{kind = "up", key = w.close_button.key, x = x, y = y, inside = true}}})
  assert(w.closed and windows.top() == nil, "clicking the close button destroys the window")
end)
"#;
    let mut rig = Rig::new(script);
    rig.opened();
}

#[test]
fn the_click_follows_the_inside_computed_at_routing_not_the_frame_the_ui_later_publishes() {
    let script = format!(
        "{OFFSET_BUTTON}\nwindow.on_opened(function() render.set_group_offset(g, 300, 250) end)\n"
    );
    let mut rig = Rig::new(&script);
    rig.feed(&[down(115.0, 65.0)]);
    let summary = rig.deliver();
    assert!(pressed(&summary));
    // The up is routed against the regions the player was pointing at: inside.
    rig.feed(&[up(115.0, 65.0)]);
    // Before the UI dispatches it, the UI moves the group and a new offset is published: the button is elsewhere now.
    rig.opened();
    assert_eq!(rig.key_at(115.0, 65.0), None);
    assert_eq!(rig.key_at(315.0, 265.0).as_deref(), Some("button_1"));
    let summary = rig.deliver();
    assert_eq!(text(&summary, "events"), "up:button_1:true");
    assert_eq!(
        clicks(&summary),
        1,
        "the click is the one for the frame the player pointed at"
    );
}

#[test]
fn hiding_the_group_of_a_captured_key_cancels_the_gesture() {
    let script = format!(
        "{OFFSET_BUTTON}\nwindow.on_opened(function() render.set_group_visible(g, false) end)\n"
    );
    let mut rig = Rig::new(&script);
    rig.feed(&[down(115.0, 65.0)]);
    let summary = rig.deliver();
    assert!(pressed(&summary));
    rig.opened();
    assert_eq!(
        rig.key_at(115.0, 65.0),
        None,
        "a hidden group publishes nothing"
    );
    rig.feed(&[PointerEvent::Move(points(116.0, 66.0))]);
    rig.feed(&[up(116.0, 66.0)]);
    let summary = rig.deliver();
    let events = text(&summary, "events");
    assert!(events.contains("cancel:button_1:false"), "{events}");
    assert_eq!(clicks(&summary), 0);
    assert!(!pressed(&summary));
}

// ---------------------------------------------------------------------------------------------------------------------
// The library's group option
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn the_librarys_group_option_puts_quads_and_keys_in_the_group() {
    let script = r#"
local button = require("lib.button")
local panel = require("lib.panel")
local label = require("lib.label")
g = render.create_group()
render.set_group_offset(g, 100, 50)
loose = panel.new{x = 4, y = 6, width = 20, height = 20}
inside = panel.new{x = 4, y = 6, width = 20, height = 20, group = g}
label.new{x = 20, y = 20, text = "A", group = g}
a = button.new{x = 10, y = 10, text = "Go", on_click = click, group = g}
window.on_opened(function() end)
"#;
    let mut rig = Rig::new(script);
    rig.opened();
    let frame = rig.sink.quads();
    let xs: Vec<(f64, f64)> = frame.iter().map(|quad| (quad.x, quad.y)).collect();
    // Painter order: the base group first (the loose panel's eleven quads), then the group in its own creation order: the panel's
    // eleven, the label's glyph and the button's eleven and two glyphs. Every grouped quad is translated by the offset; the loose one
    // is not.
    assert_eq!(xs[0], (4.0, 6.0), "the quad without a group");
    assert_eq!(xs[11], (104.0, 56.0), "the grouped panel");
    assert_eq!(xs[22], (120.0, 70.0), "the grouped label's glyph");
    assert_eq!(xs[23], (110.0, 60.0), "the button's frame");
    assert_eq!(frame.len(), 11 + 11 + 1 + 11 + 2);
    // The hit key is the group's: its region is translated.
    assert_eq!(rig.key_at(115.0, 65.0).as_deref(), Some("button_1"));
    assert_eq!(rig.key_at(15.0, 15.0), None);
    // Destroying the button removes its key (without naming the group).
    let _ = rig.deliver();
}
