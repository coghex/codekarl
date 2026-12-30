use super::*;

// ---------------------------------------------------------------------------------------------------------------------
// Routing with groups, and the `inside` of each event
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn a_press_and_release_at_a_grouped_buttons_translated_position_clicks_once() {
    let mut rig = Rig::new(OFFSET_BUTTON);
    assert_eq!(rig.key_at(115.0, 65.0).as_deref(), Some("button_1"));
    rig.feed(&[down(115.0, 65.0)]);
    rig.feed(&[up(115.0, 65.0)]);
    let summary = rig.deliver();
    assert_eq!(
        text(&summary, "events"),
        "down:button_1:true,up:button_1:true"
    );
    assert_eq!(clicks(&summary), 1);
    assert!(!pressed(&summary));
}

#[test]
fn a_press_at_the_untranslated_position_goes_to_the_map() {
    let mut rig = Rig::new(OFFSET_BUTTON);
    // The button was laid out at local (10, 10); without its group's offset that is where a naive hit test would look.
    assert_eq!(rig.key_at(15.0, 15.0), None);
    rig.feed(&[down(15.0, 15.0)]);
    rig.feed(&[up(15.0, 15.0)]);
    let summary = rig.deliver();
    assert_eq!(
        text(&summary, "events"),
        "map_down:false:false,map_click:false:false",
        "the map press is reported for tooltip dismissal"
    );
    assert_eq!(clicks(&summary), 0);
}

const CLIPPED_BUTTON: &str = r#"
local button = require("lib.button")
g = render.create_group()
render.set_group_offset(g, 100, 50)
a = button.new{x = 10, y = 10, text = "Go", on_click = click, group = g}
-- Only the left half of the button, x 110..126, is visible.
render.set_group_clip(g, {x = 110, y = 60, width = 16, height = 30})
window.on_opened(function() end)
"#;

#[test]
fn a_release_on_the_visible_half_of_a_clipped_button_clicks() {
    let mut rig = Rig::new(CLIPPED_BUTTON);
    rig.feed(&[down(115.0, 65.0)]);
    rig.feed(&[up(120.0, 65.0)]);
    let summary = rig.deliver();
    assert_eq!(
        text(&summary, "events"),
        "down:button_1:true,up:button_1:true"
    );
    assert_eq!(clicks(&summary), 1);
}

#[test]
fn a_release_on_the_clipped_half_has_inside_false_and_does_not_click() {
    let mut rig = Rig::new(CLIPPED_BUTTON);
    rig.feed(&[down(115.0, 65.0)]);
    // x 135 is inside the button's rectangle and outside its group's clip, so outside the published region.
    rig.feed(&[up(135.0, 65.0)]);
    let summary = rig.deliver();
    assert_eq!(
        text(&summary, "events"),
        "down:button_1:true,up:button_1:false"
    );
    assert_eq!(clicks(&summary), 0);
    assert!(!pressed(&summary), "the gesture ended without a click");
}

#[test]
fn a_press_on_the_clipped_half_is_not_a_hit() {
    let mut rig = Rig::new(CLIPPED_BUTTON);
    assert_eq!(rig.key_at(135.0, 65.0), None);
    rig.feed(&[down(135.0, 65.0)]);
    rig.feed(&[up(135.0, 65.0)]);
    let summary = rig.deliver();
    assert_eq!(
        text(&summary, "events"),
        "map_down:false:false,map_click:false:false"
    );
    assert_eq!(clicks(&summary), 0);
}

#[test]
fn a_key_scrolled_outside_its_clip_is_not_hit() {
    let script = r#"
local button = require("lib.button")
g = render.create_group()
-- The clip stays where it is: x 100..150, y 50..100. The button, at x 110..142, starts inside it.
render.set_group_clip(g, {x = 100, y = 50, width = 50, height = 50})
a = button.new{x = 110, y = 60, text = "Go", on_click = click, group = g}
window.on_opened(function() render.set_group_offset(g, 200, 0) end)
"#;
    let mut rig = Rig::new(script);
    assert_eq!(rig.key_at(115.0, 65.0).as_deref(), Some("button_1"));
    // Scrolled away: the button's rectangle is now x 310..342, wholly outside the clip, so nothing is published for it.
    rig.opened();
    assert_eq!(rig.key_at(315.0, 65.0), None);
    assert_eq!(rig.key_at(115.0, 65.0), None);
    assert!(
        rig.harness
            .bridge
            .hit_regions()
            .unwrap()
            .regions()
            .is_empty()
    );
    rig.feed(&[down(315.0, 65.0)]);
    rig.feed(&[up(315.0, 65.0)]);
    let summary = rig.deliver();
    assert_eq!(
        text(&summary, "events"),
        "map_down:false:false,map_click:false:false"
    );
    assert_eq!(clicks(&summary), 0);
}

const DRAGGABLE_WINDOW: &str = r#"
local windows = require("lib.window")
w = windows.new{title = "Test", content_width = 120, content_height = 60, x = 24, y = 30}
require("lib.panel").new{x = 0, y = 0, width = 20, height = 20, group = w.content}
window.on_opened(function() end)
"#;

#[test]
fn a_window_title_drag_moves_its_frame_and_hit_regions_together() {
    let mut rig = Rig::new(DRAGGABLE_WINDOW);
    let title = rig.key_at(30.0, 35.0).expect("the title is hittable");
    assert!(title.starts_with("window_title_"));

    rig.feed(&[
        down(30.0, 35.0),
        PointerEvent::Move(points(110.0, 115.0)),
        up(110.0, 115.0),
    ]);
    let _ = rig.deliver();

    assert_eq!(rig.key_at(30.0, 35.0), None, "old title bounds are removed");
    assert_eq!(rig.key_at(110.0, 115.0).as_deref(), Some(title.as_str()));
    let content = rig
        .sink
        .quads()
        .into_iter()
        .find(|quad| quad.clip.is_some())
        .expect("the content group has a clipped quad");
    assert_eq!((content.x, content.y), (110.0, 146.0));
    let clip = content.clip.expect("content remains clipped");
    assert_eq!(
        (clip.x, clip.y, clip.width, clip.height),
        (110.0, 146.0, 120.0, 60.0)
    );
}

#[test]
fn a_non_draggable_window_keeps_its_close_button_and_other_windows_still_drag() {
    let script = r#"
local windows = require("lib.window")
local pointer = require("lib.pointer")
local w = windows.new{title = "ledger", content_width = 120, content_height = 60, x = 24, y = 30, draggable = false}
window.on_opened(function()
  assert(w.close_button ~= nil, "draggable=false keeps the close button")
  local function title_event(kind, x, y)
    return {kind = kind, key = w.title_key, x = x, y = y, inside = true}
  end
  pointer.dispatch({overflow = false, held = true, events = {title_event("down", 30, 35)}})
  pointer.dispatch({overflow = false, held = true, events = {title_event("move", 90, 95)}})
  pointer.dispatch({overflow = false, held = false, events = {title_event("up", 90, 95)}})
  local x, y = w:position()
  assert(x == 24 and y == 30, "a non-draggable title does not move the window")
  local close = w.close_button
  local cx, cy = 24 + close.x + close.width / 2, 30 + close.y + close.height / 2
  pointer.dispatch({overflow = false, held = true, events = {{kind = "down", key = close.key, x = cx, y = cy, inside = true}}})
  pointer.dispatch({overflow = false, held = false, events = {{kind = "up", key = close.key, x = cx, y = cy, inside = true}}})
  assert(w.closed, "the close button still closes the non-draggable window")

  local movable = windows.new{title = "Help", content_width = 120, content_height = 60, x = 24, y = 30}
  local function movable_event(kind, x, y)
    return {kind = kind, key = movable.title_key, x = x, y = y, inside = true}
  end
  pointer.dispatch({overflow = false, held = true, events = {movable_event("down", 30, 35)}})
  pointer.dispatch({overflow = false, held = true, events = {movable_event("move", 90, 95)}})
  pointer.dispatch({overflow = false, held = false, events = {movable_event("up", 90, 95)}})
  x, y = movable:position()
  assert(x == 84 and y == 90, "existing windows remain draggable by default")
end)
"#;
    let mut rig = Rig::new(script);
    rig.opened();
}

#[test]
fn a_window_title_drag_ends_on_cancel_and_pointer_overflow() {
    let script = r#"
local windows = require("lib.window")
local pointer = require("lib.pointer")
w = windows.new{title = "Test", content_width = 120, content_height = 60, x = 24, y = 30}
window.on_opened(function()
  local function event(kind, x, y)
    return {kind = kind, key = w.title_key, x = x, y = y, inside = true}
  end
  pointer.dispatch({overflow = false, held = true, events = {event("down", 30, 35)}})
  pointer.dispatch({overflow = false, held = false, events = {event("cancel", 30, 35)}})
  pointer.dispatch({overflow = false, held = false, events = {event("move", 80, 80)}})
  local x, y = w:position()
  assert(x == 24 and y == 30, "cancel ends the title drag")

  pointer.dispatch({overflow = false, held = true, events = {event("down", 30, 35)}})
  pointer.dispatch({overflow = true, held = false, events = {}})
  pointer.dispatch({overflow = false, held = false, events = {event("move", 90, 90)}})
  x, y = w:position()
  assert(x == 24 and y == 30, "overflow ends the title drag")
end)
"#;
    let mut rig = Rig::new(script);
    rig.opened();
}

#[test]
fn a_fixed_window_has_an_exact_seventeen_pixel_minimum_and_title_click_closes() {
    {
        let script = r#"
local windows = require("lib.window")
local pointer = require("lib.pointer")
w = windows.new{title = "", fixed = true, content_width = require("lib.ui").P, content_height = 20, x = 24, y = 30,
  on_title_click = function() w:close() end}
window.on_opened(function()
  local width = w:size()
  assert(width == 17 * require("lib.ui").P, "fixed windows with empty title and one-pixel content use the exact minimum")
  assert(w.close_button == nil, "fixed windows have no close button")
  local original_x, original_y = w:position()
  local key = w.title_key
  local function event(kind, x, y, inside)
    return {kind = kind, key = key, x = x, y = y, inside = inside}
  end
  pointer.dispatch({overflow = false, held = true, events = {event("down", 30, 35, true)}})
  pointer.dispatch({overflow = false, held = true, events = {event("move", 90, 95, true)}})
  local x, y = w:position()
  assert(x == original_x and y == original_y, "a fixed title does not drag")
  pointer.dispatch({overflow = false, held = false, events = {event("up", 90, 95, false)}})
  assert(not w.closed, "release outside does not close")
  pointer.dispatch({overflow = false, held = true, events = {event("down", 30, 35, true)}})
  pointer.dispatch({overflow = false, held = false, events = {event("cancel", 30, 35, false)}})
  pointer.dispatch({overflow = false, held = false, events = {event("up", 30, 35, true)}})
  assert(not w.closed, "cancel does not leave a title click armed")
  pointer.dispatch({overflow = false, held = true, events = {event("down", 30, 35, true)}})
  pointer.dispatch({overflow = true, held = false, events = {}})
  pointer.dispatch({overflow = false, held = false, events = {event("up", 30, 35, true)}})
  assert(not w.closed, "overflow does not leave a title click armed")
  pointer.dispatch({overflow = false, held = true, events = {event("down", 30, 35, true)}})
  pointer.dispatch({overflow = false, held = false, events = {event("up", 30, 35, true)}})
  assert(w.closed and windows.top() == nil, "a title click closes the fixed window")
end)
"#;
        let mut rig = Rig::new(script);
        rig.opened();
    }
}

#[test]
fn pressing_a_lower_windows_title_raises_it_and_owned_content_still_clicks() {
    let script = r#"
local windows = require("lib.window")
local button = require("lib.button")
first = windows.new{title = "First", content_width = 120, content_height = 60, x = 24, y = 30}
button.new{x = 0, y = 0, text = "Go", group = first.content, owner = first, on_click = click}
second = windows.new{title = "Second", content_width = 120, content_height = 60, x = 150, y = 30}
window.on_opened(function() assert(windows.top() == first, "pressing the lower title raises its window") end)
"#;
    let mut rig = Rig::new(script);
    rig.feed(&[down(30.0, 35.0), up(30.0, 35.0)]);
    let _ = rig.deliver();
    rig.opened();

    let quads = rig.sink.quads();
    let near = |left: f64, right: f64| (left - right).abs() < 0.01;
    let first_frame = quads
        .iter()
        .position(|quad| {
            near(quad.x, 24.0)
                && near(quad.y, 30.0)
                && near(quad.width, 16.0)
                && near(quad.height, 16.0)
        })
        .expect("first window chrome quad (the body frame's top-left tile)");
    let second_frame = quads
        .iter()
        .position(|quad| {
            near(quad.x, 150.0)
                && near(quad.y, 30.0)
                && near(quad.width, 16.0)
                && near(quad.height, 16.0)
        })
        .expect("second window chrome quad (the body frame's top-left tile)");
    assert!(
        first_frame > second_frame,
        "raising the overlapping lower window moves its chrome above the other"
    );

    let origin_x = 24.0 + 6.0;
    let origin_y = 30.0 + 30.0 + 6.0;
    let point = (origin_x + 5.0, origin_y + 5.0);
    assert!(
        rig.key_at(point.0, point.1)
            .is_some_and(|key| key.starts_with("button_")),
        "the content button is published at its window-relative origin"
    );
    rig.feed(&[down(point.0, point.1), up(point.0, point.1)]);
    let summary = rig.deliver();
    assert_eq!(
        clicks(&summary),
        1,
        "the owned content button receives the click"
    );
}

#[test]
fn window_geometry_updates_and_clamps_match_the_p2_contract() {
    let script = r#"
local windows = require("lib.window")
local panel = require("lib.panel")
windows.update_viewport(800, 600)
w = windows.new{title = "A", content_width = 120, content_height = 60, x = 100, y = 100}
panel.new{x = 0, y = 0, width = 20, height = 20, group = w.content}
window.on_opened(function()
  local width, height = w:size()
  assert(width == 132 and height == 106, "P2 short-title outer size is literal")
  local x, y = w:content_origin()
  assert(x == 106 and y == 136, "content origin includes the title and padding")

  w:move_to(-999, 9999)
  x, y = w:position()
  assert(x == -100 and y == 570, "left and bottom clamp")
  w:move_to(9999, -999)
  x, y = w:position()
  assert(x == 768 and y == 0, "right and top clamp")

  windows.update_viewport(20, 10)
  x, y = w:position()
  assert(x == -12 and y == 0, "the small viewport uses non-inverted bounds")
  windows.update_viewport(1, 1)
  x, y = w:position()
  assert(x == -32 and y == 0, "the one-point viewport remains finite")
  windows.update_viewport(800, 600)
  x, y = w:position()
  assert(x == -32 and y == 0, "the window returns within the ordinary clamp")

  w:move_to(100, 100)
  w:set_title("Long title")
  width, height = w:size()
  x, y = w:position()
  assert(width == 150 and height == 106 and x == 100 and y == 100,
    "long title widens without moving the top-left")
  w:set_content_size(50, 40)
  width, height = w:size()
  x, y = w:position()
  assert(width == 150 and height == 86 and x == 100 and y == 100,
    "content resize updates outer size and preserves the position")
end)
"#;
    let mut rig = Rig::new(script);
    rig.opened();
    let content = rig
        .sink
        .quads()
        .into_iter()
        .find(|quad| quad.clip.is_some())
        .expect("the resized content group has a clipped quad");
    let clip = content.clip.expect("content clip");
    assert_eq!(
        (clip.x, clip.y, clip.width, clip.height),
        (106.0, 136.0, 50.0, 40.0)
    );
    let regions = rig
        .harness
        .bridge
        .hit_regions()
        .expect("updated hit regions");
    let rect = |key: &str| {
        regions
            .regions()
            .iter()
            .find(|region| region.key() == key)
            .expect("updated window key")
            .rect()
    };
    assert_eq!(
        rect("window_frame_1"),
        HitRect::from_points(100.0, 100.0, 150.0, 86.0).unwrap()
    );
    assert_eq!(
        rect("window_title_2"),
        HitRect::from_points(100.0, 100.0, 128.0, 30.0).unwrap()
    );
    assert_eq!(
        rect("button_3"),
        HitRect::from_points(228.0, 100.0, 20.0, 30.0).unwrap()
    );
}
