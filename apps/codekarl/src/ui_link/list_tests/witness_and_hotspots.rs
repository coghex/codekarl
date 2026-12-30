//! Places-list and time-bar offline witness contracts, ledger docking, and hotspot z-order tests.

use super::*;

// ---------------------------------------------------------------------------------------------------------------------
// The places-list window witness, offline
// ---------------------------------------------------------------------------------------------------------------------

/// The log a successful run leaves (the driver's sidecar after the app's lines), with a scroll of `scroll` points that put the
/// place at the click on `index`-th name.
fn captured(scroll: u32, title: &str, expected: &str) -> String {
    let list_row = (45 + scroll) / 26 + 1;
    format!(
        "INFO  lua.ui: places window opened\nINFO  lua.ui: places list opened 95 items 12 rows\nINFO  lua.ui: places list geometry y=0 row_height=26 click_y=45\nINFO  lua.ui: places list s={scroll}\nINFO  lua.ui: places list click row {list_row} visible 2\nINFO  lua.ui: place window expected {expected}\nINFO  lua.ui: place window opened {title}\nINFO  lua.ui: location tab people: 1280\nINFO  lua.ui: place window closed\nINFO  lua.ui: places title clicked\nINFO  lua.ui: places window closed\nINFO  lua.ui: close requested by key\nINFO  window: window closed\ncamera 0 1 1\nbefore-list-scroll\nafter-list-scroll\n"
    )
}

#[test]
fn the_judgment_accepts_a_good_run_and_refuses_each_way_a_run_can_be_wrong() {
    assert_eq!(
        places_list::validate(&captured(16, "Cluain Mhic Nóis", "Cluain Mhic Nóis")),
        Ok(())
    );
    assert_eq!(
        places_list::validate(&captured(260, "Daimhliag", "Daimhliag")),
        Ok(())
    );
    for (wrong, why) in [
        (captured(0, "A", "A"), "scrolled by 0"),
        (
            captured(15, "A", "A"),
            "positive even whole number of UI pixels",
        ),
        (captured(16, "A", "B"), "the click opened another place"),
        (
            captured(16, "A", "A").replace(
                "before-list-scroll\nafter-list-scroll\n",
                "after-list-scroll\nbefore-list-scroll\n",
            ),
            "markers out of order",
        ),
        (
            captured(16, "A", "A")
                .replace("before-list-scroll\n", "before-list-scroll\ncamera 0 2 2\n"),
            "wheel over the list changed the map camera",
        ),
        (
            captured(16, "A", "A").replace("INFO  lua.ui: places window closed\n", ""),
            "is missing or out of order",
        ),
        (
            captured(16, "A", "A")
                .replace("INFO  lua.ui: places list opened 95 items 12 rows\n", ""),
            "places list opened",
        ),
        (
            captured(16, "A", "A").replace("INFO  lua.ui: location tab people: 1280\n", ""),
            "Location tab's people line has no count",
        ),
        (
            captured(16, "A", "A").replace("people: 1280", "people: many"),
            "the people line has no count",
        ),
        (
            captured(16, "A", "A").replace("95 items 12 rows", "12 items 12 rows"),
            "a list no longer than its visible rows cannot scroll",
        ),
    ] {
        assert!(places_list::validate(&wrong).is_err(), "{why}");
    }
}

/// The fixture's geometry, through the real code path: production `main.lua` over 94 places publishes its docked ledger, and the fixture
/// follows the resulting row and close-button coordinates through the real pointer router.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the window witness exercises the published marker protocol as one ordered interaction"
)]
fn the_witness_fixture_reaches_each_marker_at_the_drivers_coordinates() {
    let markers = crate::testing::Dir::new();
    let script = format!(
        r#"MARKER_DIR = [==[{markers}]==]
callbacks = {{}}
places_data = {{}}
for i = 1, 94 do
  places_data[i] = {{id = "p" .. i, name = "Place " .. i, kind = "town", size = 2}}
end
game = {{
  on_time = function(callback) callbacks.time = callback end,
  on_select = function(callback) callbacks.select = callback end,
  on_hover = function(callback) callbacks.hover = callback end,
  control = function() end,
  places = function() return places_data end,
}}
{witness}
callbacks.time({{day = 1, month = 1, year = 768, hour = 0, paused = false, speed = 1}})
local top = require("lib.window")
window.on_opened(function()
  local current = top.top()
  window.record("top=" .. (current and current.title or "none"))
  window.record("place-tab=" .. (current and current.title_items[1].items[1].labels[1] or "none"))
end)
"#,
        markers = markers.0.display(),
        witness = places_list::script(),
    );
    let mut rig = Rig::new_fixture_body(&script);
    let marker = |name: &str| markers.0.join(name).exists();
    // The markers wait one frame after the callback that made them.
    assert!(!marker("places-button-ready"));
    rig.deliver_fixture_frame_at(400, 320, 2);
    assert!(!marker("places-button-ready"));
    rig.deliver_fixture_frame();
    assert!(marker("places-button-ready"));
    // The icon is first created against the requested 800x600 view, then the first frame re-anchors it to 400x320.
    // The native driver must not use that creation-time point.
    let created = std::fs::read_to_string(markers.0.join("places-button-created-center"))
        .expect("the locations icon's creation center");
    let mut created = created
        .split_whitespace()
        .map(|value| value.parse::<f64>().unwrap());
    let (created_x, created_y) = (created.next().unwrap(), created.next().unwrap());
    assert!(
        rig.key_at(created_x, created_y).is_none(),
        "creation-time point ({created_x}, {created_y}) unexpectedly hits the resized view"
    );
    // The final center is captured after the app's first-frame relayout and scene publication.
    let center = std::fs::read_to_string(markers.0.join("places-button-center"))
        .expect("the locations icon center marker");
    let mut center = center
        .split_whitespace()
        .map(|value| value.parse::<f64>().unwrap());
    let (x, y) = (center.next().unwrap(), center.next().unwrap());
    let bar_key = rig.key_at(x, y).unwrap_or_else(|| {
        panic!(
            "the locations button center ({x}, {y}) misses all published regions: {:?}",
            rig.harness
                .bridge
                .hit_regions()
                .unwrap()
                .regions()
                .iter()
                .map(ck_render_2d::HitRegion::key)
                .collect::<Vec<_>>()
        )
    });
    rig.feed(&[
        PointerEvent::Down(points(x, y)),
        PointerEvent::Up(points(x, y)),
    ]);
    rig.deliver_fixture_frame();
    assert!(!marker("places-ready"), "queued for the next frame");
    rig.deliver_fixture_frame();
    assert!(marker("places-ready"));
    assert!(
        !rig.harness
            .bridge
            .hit_regions()
            .unwrap()
            .regions()
            .iter()
            .any(|region| region.key() == bar_key),
        "the locations icon is hidden while the ledger is open"
    );
    let geometry = std::fs::read_to_string(markers.0.join("places-window-geometry"))
        .expect("the dropdown geometry marker");
    let geometry: Vec<f64> = geometry
        .split_whitespace()
        .map(|value| value.parse().unwrap())
        .collect();
    let row_x = geometry[0] + 26.0;
    let row_y = geometry[1] + geometry[4] + 45.0;
    let key = rig.key_at(row_x, row_y).unwrap_or_else(|| {
        panic!("no row at derived point ({row_x}, {row_y}) from geometry {geometry:?}")
    });
    assert!(key.contains("_row_2"), "{key}");
    assert!(
        rig.key_at(row_x, row_y - 45.0)
            .is_none_or(|key| !key.contains("_row_"))
    );
    // The driver's wheel (the Cocoa delta, 15 points toward later items) scrolls the list by 16 points.
    rig.feed(&[scroll_points(row_x, row_y, -15)]);
    rig.deliver_fixture_frame();
    rig.deliver_fixture_frame();
    assert!(marker("list-scrolled"));
    // The driver's click on the same point is now on the second row: it opens that place's window.
    rig.feed(&[
        PointerEvent::Down(points(row_x, row_y)),
        PointerEvent::Up(points(row_x, row_y)),
    ]);
    rig.deliver_fixture_frame();
    rig.deliver_fixture_frame();
    assert!(marker("place-ready"));
    rig.opened();
    assert_eq!(note_of(&rig, "top"), "");
    assert_eq!(note_of(&rig, "place-tab"), "Place 2");
    let title = std::fs::read_to_string(markers.0.join("places-title-center"))
        .expect("the ledger close-button center marker");
    let mut title = title.split_whitespace();
    let close_key = title.next().unwrap();
    let x: f64 = title.next().unwrap().parse().unwrap();
    let y: f64 = title.next().unwrap().parse().unwrap();
    assert_eq!(rig.key_at(x, y).as_deref(), Some(close_key));
    rig.feed(&[
        PointerEvent::Down(points(x, y)),
        PointerEvent::Up(points(x, y)),
    ]);
    rig.deliver_fixture_frame();
    rig.deliver_fixture_frame();
    assert!(marker("places-title-clicked"));
    assert!(marker("places-closed"));
}

/// A pixel-open UI publishes marker coordinates in UI units, while the native window driver injects window points. The witness carries
/// the frame's UI extent so the driver can scale each target by the live content-view extent instead of assuming a backing scale.
fn places_witness_fixture_script(markers: &crate::testing::Dir) -> String {
    format!(
        r#"MARKER_DIR = [==[{markers}]==]
callbacks = {{}}
places_data = {{}}
for i = 1, 94 do
  places_data[i] = {{id = "p" .. i, name = "Place " .. i, kind = "town", size = 2}}
end
game = {{
  on_time = function(callback) callbacks.time = callback end,
  on_select = function(callback) callbacks.select = callback end,
  on_hover = function(callback) callbacks.hover = callback end,
  control = function() end,
  places = function() return places_data end,
}}
{witness}
callbacks.time({{day = 1, month = 1, year = 768, hour = 0, paused = false, speed = 1}})
"#,
        markers = markers.0.display(),
        witness = places_list::script(),
    )
}

/// The time-bar driver's coordinates against the shipped pixel-open app, with the real UI VM's current extent.
fn time_bar_witness_fixture_script() -> String {
    format!(
        r#"callbacks = {{}}
places_data = {{}}
for i = 1, 94 do
  places_data[i] = {{id = "p" .. i, name = "Place " .. i, kind = "town", size = 2}}
end
game = {{
  on_time = function(callback) callbacks.time = callback end,
  on_select = function(callback) callbacks.select = callback end,
  on_hover = function(callback) callbacks.hover = callback end,
  control = function() end,
  places = function() return places_data end,
}}
{}
callbacks.time({{day = 1, month = 1, year = 768, hour = 0, paused = false, speed = 3}})
"#,
        time_bar::script()
    )
}

#[test]
fn pixel_open_time_bar_driver_units_convert_to_live_window_points() {
    let script = time_bar_witness_fixture_script();
    let mut rig = Rig::new_fixture_body_in_pixels(&script);
    rig.deliver_fixture_frame_at(400, 320, 2);
    rig.deliver_fixture_frame();

    let extent = notes(&rig)
        .into_iter()
        .find_map(|line| line.strip_prefix("time-bar UI extent ").map(str::to_owned))
        .expect("the real frame callback publishes its live UI extent");
    let dimensions: Vec<f64> = extent
        .split_whitespace()
        .map(|value| value.parse().expect("numeric UI extent"))
        .collect();
    assert_eq!(dimensions, [800.0, 640.0]);

    // The native fixture coordinates name UI units: the fast-forward button, speed box 5, and speed box 3 drag start.
    let fast_forward = rig.key_at(83.0, 27.0).expect("fast-forward hit region");
    assert!(fast_forward.starts_with("button_"), "{fast_forward}");
    assert_eq!(rig.key_at(174.0, 27.0).as_deref(), Some("speed_5"));
    assert_eq!(rig.key_at(142.0, 27.0).as_deref(), Some("speed_3"));
    assert_eq!(rig.key_at(147.0, 27.0).as_deref(), Some("speed_3"));

    // The 400x320-point content view is 800x640 UI units at this scale. The same conversion as the native driver maps the target
    // to window points; mapping those points back through the live extents lands on the same published hit region.
    let point = (83.0 * 400.0 / dimensions[0], 27.0 * 320.0 / dimensions[1]);
    assert_eq!(point, (41.5, 13.5));
    assert_eq!(
        rig.key_at(
            point.0 * dimensions[0] / 400.0,
            point.1 * dimensions[1] / 320.0,
        )
        .as_deref(),
        Some(fast_forward.as_str())
    );
    // Feeding the same numeric pair as points (the old bug) addresses UI y=54, below the time bar, and misses the control.
    assert_ne!(
        rig.key_at(83.0 * dimensions[0] / 400.0, 27.0 * dimensions[1] / 320.0)
            .as_deref(),
        Some(fast_forward.as_str())
    );
}

#[test]
fn the_witness_pixel_coordinates_convert_to_window_points_for_each_places_target() {
    let markers = crate::testing::Dir::new();
    let script = places_witness_fixture_script(&markers);
    let mut rig = Rig::new_fixture_body_in_pixels(&script);
    let marker = |name: &str| markers.0.join(name).exists();
    rig.deliver_fixture_frame_at(400, 320, 2);
    rig.deliver_fixture_frame();

    // The harness attaches a 400x320 point window to an 800x640 drawable. At scale 1, the UI sees 800x640 units.
    let to_window_points = |x: f64, y: f64, ui_width: f64, ui_height: f64| {
        (x * 400.0 / ui_width, y * 320.0 / ui_height)
    };
    let click = |rig: &mut Rig, x: f64, y: f64, ui_width: f64, ui_height: f64| {
        let (x, y) = to_window_points(x, y, ui_width, ui_height);
        rig.feed(&[
            PointerEvent::Down(points(x, y)),
            PointerEvent::Up(points(x, y)),
        ]);
    };

    let center = std::fs::read_to_string(markers.0.join("places-button-center"))
        .expect("the published locations icon center");
    let center: Vec<f64> = center
        .split_whitespace()
        .map(|value| value.parse().unwrap())
        .collect();
    assert_eq!(&center[2..], &[800.0, 640.0]);
    let (button_x, button_y) = to_window_points(center[0], center[1], center[2], center[3]);
    let button_key = rig
        .key_at(center[0], center[1])
        .expect("the published icon hit");
    assert_eq!(
        rig.key_at(button_x * center[2] / 400.0, button_y * center[3] / 320.0)
            .as_deref(),
        Some(button_key.as_str()),
        "the converted window point maps back to the published UI hit"
    );
    click(&mut rig, center[0], center[1], center[2], center[3]);
    rig.deliver_fixture_frame();
    rig.deliver_fixture_frame();
    assert!(marker("places-ready"));

    let geometry = std::fs::read_to_string(markers.0.join("places-window-geometry"))
        .expect("the ledger geometry and its UI extent");
    let geometry: Vec<f64> = geometry
        .split_whitespace()
        .map(|value| value.parse().unwrap())
        .collect();
    let row_x = geometry[0] + 26.0;
    let row_y = geometry[1] + geometry[4] + 45.0;
    let (scroll_x, scroll_y) = to_window_points(row_x, row_y, geometry[5], geometry[6]);
    rig.feed(&[scroll_points(scroll_x, scroll_y, -15)]);
    rig.deliver_fixture_frame();
    rig.deliver_fixture_frame();
    assert!(marker("list-scrolled"));
    click(&mut rig, row_x, row_y, geometry[5], geometry[6]);
    rig.deliver_fixture_frame();
    rig.deliver_fixture_frame();
    assert!(marker("place-ready"));
    let records = notes(&rig);
    let clicked = records
        .iter()
        .position(|line| line.starts_with("places list click row "))
        .expect("the click callback records its row");
    let expected = records
        .iter()
        .position(|line| line.starts_with("place window expected "))
        .expect("the click callback records its expected place");
    let opened = records
        .iter()
        .position(|line| line.starts_with("place window opened "))
        .expect("the witness records the opened place panel");
    assert!(clicked < expected && expected < opened, "{records:?}");
    assert_eq!(
        records[expected].strip_prefix("place window expected "),
        records[opened].strip_prefix("place window opened ")
    );

    assert!(rig.escape());
    rig.deliver_fixture_frame();
    assert!(marker("place-closed"));
    let title = std::fs::read_to_string(markers.0.join("places-title-center"))
        .expect("the title close-button center and its UI extent");
    let mut title = title.split_whitespace();
    let _close_key = title.next().unwrap();
    let x: f64 = title.next().unwrap().parse().unwrap();
    let y: f64 = title.next().unwrap().parse().unwrap();
    let ui_width: f64 = title.next().unwrap().parse().unwrap();
    let ui_height: f64 = title.next().unwrap().parse().unwrap();
    click(&mut rig, x, y, ui_width, ui_height);
    rig.deliver_fixture_frame();
    assert!(marker("places-closed"));
}

#[test]
fn the_open_ledger_docks_and_reanchors_at_both_scales() {
    let main_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ui/main.lua");
    let main = std::fs::read_to_string(main_path).expect("the production UI script");
    {
        let scale = 2_i64;
        let script = format!(
            r#"
callbacks = {{}}
places_data = {{{{id="one", name="One", kind="town", size=1}}}}
game = {{
  on_time = function(callback) callbacks.time = callback end,
  on_select = function(callback) callbacks.select = callback end,
  on_hover = function(callback) callbacks.hover = callback end,
  control = function() end,
  places = function() return places_data end,
}}
function note(text) window.record(text) end
local button_library = require("lib.button")
local real_button_new = button_library.new
local location_button
button_library.new = function(spec)
  local created = real_button_new(spec)
  if spec.icon == "location" then location_button = created end
  return created
end
local windows = require("lib.window")
local real_new = windows.new
windows.new = function(spec)
  local created = real_new(spec)
  if spec.title == "ledger" then
    local real_move_to = created.move_to
    function created:move_to(x, y)
      real_move_to(self, x, y)
      local left, top = self:position()
      local width, height = self:size()
      note(string.format("places-geometry %g %g %g %g", left, top, width, height))
    end
  end
  return created
end
local real_on_update = frame.on_update
frame.on_update = function(callback)
  real_on_update(function(update)
    callback(update)
    -- The production layout first uses window.open's resolved size, then this frame's viewport. Observe after its relayout.
    if location_button ~= nil then
      local width, height = location_button:size()
      note(string.format("location-button %s %g %g", location_button.key,
        location_button.x + width / 2, location_button.y + height / 2))
    end
  end)
end
{main}
callbacks.time({{day=1, month=1, year=768, hour=0, paused=false, speed=1}})
"#
        );
        let mut rig = Rig::new_fixture_body(&script);
        rig.deliver_fixture_frame_at(800, 600, u32::try_from(scale).unwrap());
        let line = notes(&rig)
            .into_iter()
            .find(|line| line.starts_with("location-button "))
            .expect("the locations icon coordinates");
        let mut fields = line.split_whitespace();
        let _ = fields.next();
        let key = fields.next().unwrap();
        let x: f64 = fields.next().unwrap().parse().unwrap();
        let y: f64 = fields.next().unwrap().parse().unwrap();
        assert_eq!(rig.key_at(x, y).as_deref(), Some(key));
        rig.feed(&[
            PointerEvent::Down(points(x, y)),
            PointerEvent::Up(points(x, y)),
        ]);
        rig.deliver_fixture_frame_at(800, 600, u32::try_from(scale).unwrap());
        let geometry = |line: &str| -> Vec<i64> {
            line.split_whitespace()
                .skip(1)
                .map(|part| part.parse().unwrap())
                .collect()
        };
        let records = notes(&rig);
        let opened = records
            .iter()
            .find(|line| line.starts_with("places-geometry "))
            .expect("the ledger is positioned after opening");
        let opened = geometry(opened);
        let margin = 8;
        let snap = |value: i64| ((value + scale / 2) / scale) * scale;
        assert_eq!((opened[0] + opened[2], opened[1]), (snap(800), margin));

        rig.deliver_fixture_frame_at(1200, 700, u32::try_from(scale).unwrap());
        let moved = notes(&rig)
            .into_iter()
            .rev()
            .find(|line| line.starts_with("places-geometry "))
            .expect("the ledger is repositioned after resize");
        let moved = geometry(&moved);
        assert_eq!((moved[0] + moved[2], moved[1]), (snap(1200), margin));
    }
}

fn hotspot_z_order_script() -> String {
    format!(
        r##"{HEADER}
local theme = require("lib.theme")
local tints = {{}}
local real_set_tint = render.set_tint
render.set_tint = function(quad, tint)
  tints[quad] = tint
  return real_set_tint(quad, tint)
end
local clicked, selected_count, frame_n = 0, 0, 0
local function make_item(label, tag)
  return {{
    cells = {{{{text = label, x = 1, align = "left"}}}},
    tooltip = function() return {{title = label}} end,
    hotspots = {{{{
      x = 80,
      icon = "graph",
      id = "place:people",
      tooltip = "graph " .. tag,
      on_click = function()
        clicked = clicked + 1
        note("clicked=" .. clicked .. ":" .. tag)
      end,
    }}}},
  }}
end
w = windows.new{{title = "Places", x = 100, y = 50, content_width = 200, content_height = 130}}
lst = lists.new{{
  window = w,
  x = 0,
  y = 0,
  width = 200,
  rows = 5,
  tooltips = true,
  selectable = true,
  on_select = function(index)
    selected_count = selected_count + 1
    note("selected=" .. selected_count .. ":" .. index)
  end,
  items = {{make_item("412 people", "initial"), "plain"}},
}}
window.on_opened(function()
  note("row_key=" .. lst.row_keys[1])
  note("spot_key=" .. lst.lines[1].hot[1].key)
end)
frame.on_update(function(f)
  frame_n = frame_n + 1
  pointer.dispatch(f.pointer)
  if frame_n == 2 then
    -- Refresh with a brand-new hotspots table and 12 items so the scrollbar appears and `refresh_bar` updates row hit rects.
    local refreshed = {{make_item("413 people", "refreshed")}}
    for i = 2, 12 do refreshed[i] = "Item " .. i end
    lst:set_items(refreshed)
    note("spot_key_after=" .. lst.lines[1].hot[1].key)
  elseif frame_n == 5 then
    -- Scroll row 1 completely out of view and back in, then change a palette base so `theme.refresh()` actually notifies watchers.
    lst:set_pos(200)
    lst:set_pos(0)
    local before_hot = lst.colours.hot
    local target = theme.bases().general == "#cc6622" and "#2266cc" or "#cc6622"
    settings.colours = function() return {{general = target}} end
    theme.refresh()
    local spot = lst.lines[1].hot[1]
    assert(lst.colours.hot ~= before_hot, "theme.refresh must change kind hot colour")
    assert(tints[spot.square] == lst.colours.hot, "retheme must tint hotspot square to new hot colour")
    note("spot_key_recreated=" .. spot.key)
  end
end)
"##
    )
}

/// Row hotspots sit above their row's full-width hit region in the published scene (`GroupHits` Z-order) both on initial render and
/// across live `set_items` refreshes, including when a scrollbar appears and `refresh_bar` updates row hit rects.
#[test]
fn list_row_hotspots_sit_above_row_hits_on_initial_render_and_after_refresh() {
    let mut rig = Rig::new_fixture_body(&hotspot_z_order_script());
    rig.opened();
    let row_key = note_of(&rig, "row_key");
    let spot_key = note_of(&rig, "spot_key");
    // Content origin is (106, 86). Row 1 is y = 86..112. Hotspot x = 80 UI px -> local (78..91)*2 = 156..182 -> screen 262..288.
    assert_eq!(
        rig.key_at(270.0, 96.0).as_deref(),
        Some(spot_key.as_str()),
        "hotspot must beat row hit on initial render"
    );
    assert_eq!(
        rig.key_at(120.0, 96.0).as_deref(),
        Some(row_key.as_str()),
        "non-hotspot area of the row still hits the row"
    );
    // Frame 1: real click on the hotspot opens the graph without selecting the row.
    rig.feed(&[
        PointerEvent::Down(points(270.0, 96.0)),
        PointerEvent::Up(points(270.0, 96.0)),
    ]);
    rig.deliver_fixture_frame();
    assert_eq!(note_of(&rig, "clicked"), "1:initial");
    assert!(!notes(&rig).iter().any(|line| line.starts_with("selected=")));

    // Frame 2: press down on the hotspot, then `set_items` refreshes rows + adds a scrollbar while held.
    rig.feed(&[PointerEvent::Down(points(270.0, 96.0))]);
    rig.deliver_fixture_frame();
    assert_eq!(
        note_of(&rig, "spot_key_after"),
        spot_key,
        "set_items must keep the hotspot key in place"
    );
    assert_eq!(
        rig.key_at(270.0, 96.0).as_deref(),
        Some(spot_key.as_str()),
        "hotspot must still beat row hit after set_items and scrollbar resize"
    );

    // Frame 3: release completes the click using the refreshed callback, still without selecting the row.
    rig.feed(&[PointerEvent::Up(points(270.0, 96.0))]);
    rig.deliver_fixture_frame();
    assert_eq!(note_of(&rig, "clicked"), "2:refreshed");
    assert!(!notes(&rig).iter().any(|line| line.starts_with("selected=")));

    // Frame 4: clicking outside the hotspot on row 1 still selects the row.
    rig.feed(&[
        PointerEvent::Down(points(120.0, 96.0)),
        PointerEvent::Up(points(120.0, 96.0)),
    ]);
    rig.deliver_fixture_frame();
    assert_eq!(note_of(&rig, "selected"), "1:1");
    assert_eq!(note_of(&rig, "clicked"), "2:refreshed");

    // Frame 5: scroll out and back + theme refresh recreate row 1 with hotspot still on top.
    rig.deliver_fixture_frame();
    let recreated_key = note_of(&rig, "spot_key_recreated");
    assert_ne!(recreated_key, spot_key);
    assert_eq!(
        rig.key_at(270.0, 96.0).as_deref(),
        Some(recreated_key.as_str()),
        "hotspot must beat row hit after scrolling out/back and retheming"
    );
    rig.feed(&[
        PointerEvent::Down(points(270.0, 96.0)),
        PointerEvent::Up(points(270.0, 96.0)),
    ]);
    rig.deliver_fixture_frame();
    assert_eq!(note_of(&rig, "clicked"), "3:refreshed");
    assert_eq!(note_of(&rig, "selected"), "1:1");
}

/// The witness's configuration is one the application accepts, for either backend (the window targets write it to their scratch
/// directory and start the shipped binary on it), and its scenario has the shipped places and no economy to open.
#[test]
fn the_witness_configuration_loads_for_each_backend() {
    let scratch = crate::testing::Dir::new();
    let assets = scratch.0.join("assets");
    let scenario = places_list::scenario(&assets);
    let loaded = ck_map::load_scenario(&scenario).expect("the witness scenario loads");
    assert_eq!(loaded.locations.len(), 125, "every shipped place");
    assert!(!assets.join("game/economy.toml").exists());
    for backend in ["native-metal", "glfw-vulkan"] {
        let text = places_list::config_text(backend, &scenario, &scratch.0.join("saves"));
        let _ = crate::config::load_text_for_test(&text);
    }
}
