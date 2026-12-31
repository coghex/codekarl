//! Going to things on the map (CK-381) in a real UI VM: the ledger's right-click, the location window's title-bar go-to button and the
//! function that goes and opens, over the stub `game` of the location tests whose `game.go_to` records its calls.
//!
//! A script step runs in the VM when the test posts `Opened`; the tests read what the steps `note`d. Nothing sleeps.

use super::characters::{CHARACTERS, card_point};
use super::*;
use ck_window::PointerButton;

/// The Lua after the characters' prelude: the calls of `game.go_to` as one note, the words of every label tooltip by key, and the
/// geometry of a location window's title bar.
const GO_PRELUDE: &str = r##"
-- Later revisions show what revision 2 does: the tests that refresh the ledger many times need views for them.
setmetatable(VIEWS, {__index = function() return rawget(VIEWS, 2) end})
function announce_go()
  local parts = {}
  for index, call in ipairs(go_to_calls) do
    local id = call.id
    if type(id) == "table" then id = id.place .. "#" .. tostring(id.slot) end
    parts[index] = string.format("%s:%s:%s:%s", call.kind, tostring(id), tostring(call.zoom), tostring(call.revision))
  end
  note("go " .. table.concat(parts, ";"))
end
label_words = {}
do
  local tooltip_library = require("lib.tooltip")
  local real_label = tooltip_library.label
  tooltip_library.label = function(key, words)
    label_words[key] = words
    return real_label(key, words)
  end
end
-- Whether the window opened for `name` (a place's name) is open.
function announce_open(name)
  local window = window_objects[name]
  note("open " .. name .. " " .. tostring(window ~= nil and not window.closed))
end
-- The title bar of the location window of `name`: the go-to button's rectangle and tooltip, and where the tabs and the close button lie.
function announce_title(name)
  local window = window_objects[name]
  local x, y = window:position()
  local go = go_buttons[#go_buttons]
  local go_width, go_height = go:size()
  local tabs_object = tabs_by_title[name]
  local last = tabs_object.buttons[#tabs_object.buttons]
  local first = tabs_object.buttons[1]
  local close = window.close_button
  note(string.format("title %g %g %g %g tip=%s tabs=%g..%g go=%g..%g close=%g..%g width=%g tab_text=%s", x + go.x, y + go.y, go_width, go_height,
    tostring(label_words[go.key]), first.x, last.x + last:size(), go.x, go.x + go_width, close.x, close.x + close.width, window.outer_width,
    tostring(tabs_object.items[1].labels[tabs_object.tier])))
end
"##;

fn go_rig(steps: &[&str], width: u32, height: u32) -> Rig {
    rig_with_prelude_at(
        &format!("{CHARACTERS}\n{GO_PRELUDE}"),
        steps,
        width,
        height,
        2,
    )
}

fn right_click(rig: &mut Rig, point: (f64, f64)) {
    right_click_unseen(rig, point);
    rig.deliver_fixture_frame_at(1800, 900, 2);
}

/// A right-click routed by the input link but not yet delivered to the UI (no `frame_update` has carried it).
fn right_click_unseen(rig: &mut Rig, (x, y): (f64, f64)) {
    for button_event in [
        PointerEvent::ButtonDown {
            button: PointerButton::Right,
            position: points(x, y),
        },
        PointerEvent::ButtonUp {
            button: PointerButton::Right,
            position: points(x, y),
        },
    ] {
        rig.feed(&[button_event]);
    }
}

/// The last `go ...` note: the calls of `game.go_to` so far.
fn go_calls(rig: &Rig) -> String {
    notes(rig)
        .into_iter()
        .rev()
        .find_map(|line| line.strip_prefix("go ").map(str::to_owned))
        .expect("a go note")
}

fn open_state(rig: &Rig, name: &str) -> bool {
    let wanted = format!("open {name} ");
    notes(rig)
        .into_iter()
        .rev()
        .find_map(|line| line.strip_prefix(&wanted).map(|state| state == "true"))
        .unwrap_or_else(|| panic!("no open note for {name}"))
}

/// The point at the left of the `n`th (1-based, the header counted) row of the ledger's list.
fn ledger_row_point(rig: &Rig, row: usize) -> (f64, f64) {
    let (x, y) = ledger_origin(rig);
    let row = f64::from(u32::try_from(row).expect("fixture rows fit in u32"));
    (x + 20.0, y + (row - 0.5) * 13.0 * 2.0)
}

/// The 1-based number, among the last rows noted, of the row that starts with `prefix`.
fn row_number(rig: &Rig, prefix: &str) -> usize {
    let last = rows(rig).last().expect("rows").clone();
    last.split('|')
        .position(|row| row.starts_with(prefix))
        .unwrap_or_else(|| panic!("no row starting {prefix}: {last}"))
        + 1
}

/// The text of the last note that starts with `prefix`, without it.
fn note_after(rig: &Rig, prefix: &str) -> String {
    notes(rig)
        .into_iter()
        .rev()
        .find_map(|line| line.strip_prefix(prefix).map(str::to_owned))
        .unwrap_or_else(|| panic!("no {prefix} note"))
}

mod clicks_and_openers;
mod queued_and_refreshes;
mod tags_and_close;
