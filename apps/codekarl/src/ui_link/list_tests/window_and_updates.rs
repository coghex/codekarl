//! List window attach seam, layering, hiding, destruction, raise seam, and item updates.

use super::*;

// ---------------------------------------------------------------------------------------------------------------------
// The attach seam
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn the_window_lays_an_attached_item_out_at_attach_and_in_the_callback_of_every_change() {
    let script = format!(
        r#"{HEADER}
w = windows.new{{title = "T", x = 100, y = 50, content_width = 200, content_height = 100}}
calls = {{}}
local function layout(_, ox, oy, clip)
  calls[#calls + 1] = string.format("%g,%g clip %g,%g,%g,%g", ox, oy, clip.x, clip.y, clip.width, clip.height)
end
stub = {{groups = {{}}, layout = layout, destroy = function() calls[#calls + 1] = "destroy" end}}
local function report(name)
  note(name .. "=" .. table.concat(calls, " | "))
  calls = {{}}
end
w:attach(stub)
report("attach")
local steps = {{
  function()
    dispatch({{ev("down", w.title_key, 110, 60)}})
    dispatch({{ev("move", w.title_key, 150, 90)}})
    dispatch({{ev("up", w.title_key, 150, 90)}})
    report("drag")
  end,
  function() w:move_to(300, 200); report("move") end,
  function() w:set_content_size(300, 150); report("size") end,
  function() windows.update_viewport(200, 150); report("clamp") end,
  function() w:close(); report("close") end,
}}
local n = 0
window.on_opened(function() n = n + 1; steps[n]() end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    // At attach (during start-up): the content origin (106, 86) and the content rectangle, both absolute.
    assert_eq!(note_of(&rig, "attach"), "106,86 clip 106,86,200,100");
    let step = |rig: &mut Rig, name: &str| {
        let published = rig.sink.count();
        rig.opened();
        (note_of(rig, name), rig.sink.count() - published)
    };
    // A drag: the move and the release each lay the item out at the window's new place (150 - 110 = 40 right, 90 - 60 = 30 down),
    // all in the callback that gave the events, and so in one published frame.
    assert_eq!(
        step(&mut rig, "drag"),
        (
            "146,116 clip 146,116,200,100 | 146,116 clip 146,116,200,100".to_owned(),
            1
        )
    );
    assert_eq!(
        step(&mut rig, "move"),
        ("306,236 clip 306,236,200,100".to_owned(), 1)
    );
    assert_eq!(
        step(&mut rig, "size"),
        ("306,236 clip 306,236,300,150".to_owned(), 1)
    );
    // The viewport shrinks to 200 by 150: the window is clamped back to (168, 120), which moves its content origin.
    assert_eq!(
        step(&mut rig, "clamp"),
        ("174,156 clip 174,156,300,150".to_owned(), 1)
    );
    // Closing the window destroys the item first.
    assert_eq!(step(&mut rig, "close").0, "destroy");
}

#[test]
fn a_list_is_drawn_above_the_content_which_is_above_the_chrome() {
    let script = format!(
        r#"{HEADER}
local label = require("lib.label")
w = windows.new{{title = "Places", x = 100, y = 50, content_width = 200, content_height = 200}}
label.new{{x = 0, y = 150, text = "M", group = w.content, owner = w}}
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 5, items = names(8)}}
other = windows.new{{title = "Other", x = 300, y = 300, content_width = 40, content_height = 40}}
"#
    );
    let rig = Rig::new_fixture_body(&script);
    let quads = rig.sink.quads();
    let content = (106.0, 86.0, 200.0, 200.0);
    let rows = (106.0, 86.0, 100.0, 130.0);
    let clip_of = |quad: &ck_render_2d::FrameQuad| {
        quad.clip
            .map(|clip| (clip.x, clip.y, clip.width, clip.height))
    };
    let first = |wanted: Option<Rect>| quads.iter().position(|quad| clip_of(quad) == wanted);
    let last = |wanted: Option<Rect>| quads.iter().rposition(|quad| clip_of(quad) == wanted);
    // The first window's chrome (no clip), then its content, then its list: chrome, content, rows. The second window was created
    // after, so its whole stack is above all of these.
    let chrome_first = first(None).expect("chrome quads");
    let content_first = first(Some(content)).expect("content quads");
    let rows_first = first(Some(rows)).expect("the list's quads");
    let content_last = last(Some(content)).expect("content quads");
    assert!(chrome_first < content_first, "chrome below content");
    assert!(content_last < rows_first, "content below the rows");
    // The other window's chrome has no clip and comes after the first window's rows.
    let other_chrome = quads
        .iter()
        .rposition(|quad| clip_of(quad).is_none())
        .expect("the other window");
    assert!(
        other_chrome > rows_first,
        "a window created later is above the earlier window's stack"
    );
}

#[test]
fn a_list_wholly_outside_the_content_area_hides_its_rows_and_shows_them_again_when_it_returns() {
    let script = format!(
        r#"{HEADER}
w = windows.new{{title = "Places", x = 100, y = 50, content_width = 200, content_height = 100}}
-- 150 points below the content origin: wholly below the 100-point content area.
lst = lists.new{{window = w, x = 0, y = 150, width = 100, rows = 5, items = names(8), on_select = function() end}}
local steps = {{
  function() w:set_content_size(200, 400) end,
  function() w:set_content_size(200, 100) end,
}}
local n = 0
window.on_opened(function() n = n + 1; steps[n]() end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    let rows_visible = |rig: &Rig| {
        rig.sink.quads().iter().any(|quad| {
            quad.clip
                .is_some_and(|clip| (clip.y - 236.0).abs() < f64::EPSILON)
        })
    };
    assert!(
        !rows_visible(&rig),
        "outside the content area: the rows group is hidden"
    );
    // Its row keys publish nothing either.
    let regions = rig.harness.bridge.hit_regions().expect("regions");
    assert!(
        !regions
            .regions()
            .iter()
            .any(|region| region.key().contains("_row_"))
    );
    // The content grows to contain the list: the rows come back, with their keys.
    rig.opened();
    assert!(rows_visible(&rig), "inside again: shown");
    assert!(
        rig.harness
            .bridge
            .hit_regions()
            .expect("regions")
            .regions()
            .iter()
            .any(|region| region.key().contains("_row_"))
    );
    // And out again: hidden again.
    rig.opened();
    assert!(!rows_visible(&rig));
}

#[test]
fn closing_the_window_destroys_the_list_so_no_group_key_or_registration_remains() {
    let script = format!(
        r#"{HEADER}
w = windows.new{{title = "Places", x = 100, y = 50, content_width = 200, content_height = 200}}
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 5, items = names(20), on_select = function() end}}
base = lst.base
rows_group = lst.rows_group
area = lst.area_key
row_key = lst.row_keys[2]
window.on_opened(function()
  w:close()
  note("closed=" .. tostring(lst.closed))
  -- The rows group is gone: using its token is an error.
  local ok, err = pcall(render.set_group_visible, rows_group, true)
  note("group=" .. tostring(ok) .. " " .. (tostring(err):match("no longer live") or tostring(err)))
  -- The registrations are gone: events for the old keys reach nobody.
  dispatch({{ev("scroll", area, 150, 100)}})
  dispatch({{{{kind = "scroll", key = row_key, x = 150, y = 120, amount = -3, unit = "lines", inside = true}}}})
  note("pos=" .. lst.pos)
end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    let quads_before = rig.sink.quads().len();
    assert!(quads_before > 0);
    rig.opened();
    let lines = notes(&rig);
    assert!(lines.contains(&"closed=true".to_owned()), "{lines:?}");
    assert!(
        lines.contains(&"group=false no longer live".to_owned()),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"pos=0".to_owned()),
        "no event reached the closed list: {lines:?}"
    );
    assert!(
        rig.sink.quads().is_empty(),
        "no quad of the window or the list remains"
    );
    assert!(
        rig.harness
            .bridge
            .hit_regions()
            .expect("regions")
            .regions()
            .is_empty(),
        "nothing of the window or the list remains in the regions"
    );
}

#[test]
fn a_press_on_a_row_raises_its_window_through_the_owner_seam() {
    let script = format!(
        r#"{HEADER}
back = windows.new{{title = "Back", x = 20, y = 20, content_width = 200, content_height = 200}}
lst = lists.new{{window = back, x = 0, y = 0, width = 100, rows = 5, items = names(8), on_select = function() end}}
front = windows.new{{title = "Front", x = 300, y = 200, content_width = 60, content_height = 60}}
window.on_opened(function()
  note("before=" .. (windows.top() == front and "front" or "back"))
  dispatch({{ev("down", lst.row_keys[2], 60, 100)}})
  note("after=" .. (windows.top() == back and "back" or "front"))
  dispatch({{ev("up", lst.row_keys[2], 60, 100)}})
end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    rig.opened();
    assert_eq!(note_of(&rig, "before"), "front");
    assert_eq!(note_of(&rig, "after"), "back");
}

// ---------------------------------------------------------------------------------------------------------------------
// Methods
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn set_items_clamps_the_scroll_and_reuses_unchanged_rows_and_scroll_to_moves_the_least() {
    let script = format!(
        r#"{HEADER}
w = windows.new{{title = "Places", x = 100, y = 50, content_width = 200, content_height = 200}}
lst = lists.new{{window = w, x = 0, y = 0, width = 100, rows = 5, items = names(20), on_select = function() end}}
local function state(name)
  local n = 0
  for _ in pairs(lst.row_keys) do n = n + 1 end
  note(string.format("%s=pos=%g s=%g max=%g keys=%d", name, lst.pos, lst.s, lst.max_s, n))
end
local steps = {{
  function() lst:set_pos(lst.max_s); state("end") end,
  -- fewer items: the scroll is clamped to the new end (3 rows past the top)
  function() lst:set_items(names(8)); state("short") end,
  -- the same items again: nothing to draw
  function() lst:set_items(names(8)); state("same") end,
  -- one text changed
  function() local t = names(8); t[5] = "Fifth"; lst:set_items(t); state("changed") end,
  function() lst:set_items(names(20)); lst:set_pos(0); state("top") end,
  function() lst:scroll_to(10); state("to10") end,
  function() lst:scroll_to(1); state("to1") end,
  function() lst:scroll_to(7); state("to7") end,
  function() lst:scroll_to(7); state("to7again") end,
  function()
    note("bad0=" .. tostring(pcall(lst.scroll_to, lst, 0)))
    note("bad21=" .. tostring(pcall(lst.scroll_to, lst, 21)))
    note("badset=" .. tostring(pcall(lst.set_items, lst, {{1}})))
    lst:set_items({{}})
    state("empty")
  end,
}}
local n = 0
window.on_opened(function() n = n + 1; steps[n]() end)
"#
    );
    let mut rig = Rig::new_fixture_body(&script);
    let step = |rig: &mut Rig, name: &str| {
        let published = rig.sink.count();
        rig.opened();
        (note_of(rig, name), rig.sink.count() - published)
    };
    assert_eq!(step(&mut rig, "end").0, "pos=390 s=390 max=390 keys=5");
    // The 20 rows shrink to 8: max_s = 3 * 26 = 78 and the scroll is clamped to it; rows 4 to 8 are in view.
    assert_eq!(
        step(&mut rig, "short"),
        ("pos=78 s=78 max=78 keys=5".to_owned(), 1)
    );
    assert_eq!(
        step(&mut rig, "same"),
        ("pos=78 s=78 max=78 keys=5".to_owned(), 0),
        "no scene call for unchanged text"
    );
    assert_eq!(
        step(&mut rig, "changed"),
        ("pos=78 s=78 max=78 keys=5".to_owned(), 1)
    );
    assert_eq!(step(&mut rig, "top").0, "pos=0 s=0 max=390 keys=5");
    // scroll_to: row 10 is below the view: the least move puts its bottom edge at the view's (pos = 10 * 26 - 130).
    assert_eq!(step(&mut rig, "to10").0, "pos=130 s=130 max=390 keys=5");
    // Row 1 is above: its top edge at the view's.
    assert_eq!(step(&mut rig, "to1").0, "pos=0 s=0 max=390 keys=5");
    // Row 7 from the top: its bottom (182) is 52 below the view's: two whole rows, so rows 3 to 7 are in view.
    assert_eq!(step(&mut rig, "to7").0, "pos=52 s=52 max=390 keys=5");
    // Already wholly visible: no change and no scene call.
    assert_eq!(
        step(&mut rig, "to7again"),
        ("pos=52 s=52 max=390 keys=5".to_owned(), 0)
    );
    rig.opened();
    assert_eq!(note_of(&rig, "bad0"), "false");
    assert_eq!(note_of(&rig, "bad21"), "false");
    assert_eq!(note_of(&rig, "badset"), "false");
    assert_eq!(note_of(&rig, "empty"), "pos=0 s=0 max=0 keys=0");
}

// The ledger lifecycle and rows are covered by `location_tests`; this module keeps the windowed places-list witness.
