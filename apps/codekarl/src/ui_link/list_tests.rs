//! The scroll list (`scripts/ui/lib/list.lua`, milestone 8, slice 6) in a real UI VM over the real `render` API, a real scene bridge
//! with a recording sink, `ck-input`'s `Mapper` and the real routing: geometry, validation, the scroll formulas, the stationary
//! viewport hit, row keys, clicks, the window's attach seam, and the wheel never reaching the map.
//!
//! A script writes what it saw with `window.record("name=value")`; the tests read those lines and the published scene. Nothing sleeps:
//! every callback and every update is awaited.

use ck_lua::ConfigValue;
use ck_window::{PointerEvent, ScrollUnit};

#[path = "../../tests/support/places_list.rs"]
mod places_list;

use super::group_tests::Rig;
use super::widget_witness_tests::points;
use crate::widget_tests::time_bar_witness as time_bar;

/// The header of every script: the libraries, helpers, and one `frame_update` that dispatches the pointer and records the list's
/// state. `lst` is the list under test (a global, so later callbacks reach it).
const HEADER: &str = r#"
local ui = require("lib.ui")
windows = require("lib.window")
lists = require("lib.list")
pointer = require("lib.pointer")
P = ui.P
H = lists.ROW
function names(count)
  local t = {}
  for i = 1, count do t[i] = "Item " .. i end
  return t
end
-- A routed event as the router gives it.
function ev(kind, key, x, y, inside)
  return {kind = kind, key = key, x = x, y = y, inside = inside ~= false}
end
function note(text) window.record(text) end
function dispatch(events, over, overflow)
  return pointer.dispatch({x = 0, y = 0, held = false, over = over or false, overflow = overflow or false, events = events})
end
selected = {}
frame.on_update(function(f)
  local kinds = {}
  if f.pointer ~= nil then
    for _, e in ipairs(f.pointer.events) do
      kinds[#kinds + 1] = e.kind .. ":" .. tostring(e.key) .. ":" .. tostring(e.inside)
    end
  end
  pointer.dispatch(f.pointer)
  if #kinds > 0 then
    note("events=" .. table.concat(kinds, ","))
  end
  if lst ~= nil and not lst.closed then
    note(string.format("update s=%g pos=%g", lst.s, lst.pos))
  end
end)
"#;

/// The lines the script recorded, in order.
fn notes(rig: &Rig) -> Vec<String> {
    rig.tables
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter_map(|value| match value {
            ConfigValue::String(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// The line `name=value` recorded last, as `value`.
fn note_of(rig: &Rig, name: &str) -> String {
    let prefix = format!("{name}=");
    notes(rig)
        .iter()
        .rev()
        .find_map(|line| line.strip_prefix(&prefix).map(str::to_owned))
        .unwrap_or_else(|| panic!("no note `{name}`: {:?}", notes(rig)))
}

type Rect = (f64, f64, f64, f64);

/// The quads of the published frame that carry `clip`, as (x, y, width, height): a clipped group's quads, translated by its offset.
fn quads_clipped_to(rig: &Rig, clip: Rect) -> Vec<Rect> {
    rig.sink
        .quads()
        .iter()
        .filter(|quad| {
            quad.clip.is_some_and(|c| {
                (
                    c.x.to_bits(),
                    c.y.to_bits(),
                    c.width.to_bits(),
                    c.height.to_bits(),
                ) == (
                    clip.0.to_bits(),
                    clip.1.to_bits(),
                    clip.2.to_bits(),
                    clip.3.to_bits(),
                )
            })
        })
        .map(|quad| (quad.x, quad.y, quad.width, quad.height))
        .collect()
}

/// A scroll event at (`x`, `y`) of `amount` units (lines), in the pointer's 1/256 fixed point.
fn scroll_lines(x: f64, y: f64, amount: i32) -> PointerEvent {
    PointerEvent::Scroll {
        position: points(x, y),
        amount: amount * 256,
        unit: ScrollUnit::Lines,
    }
}

fn scroll_points(x: f64, y: f64, amount: i32) -> PointerEvent {
    PointerEvent::Scroll {
        position: points(x, y),
        amount: amount * 256,
        unit: ScrollUnit::Points,
    }
}

mod geometry_and_tooltips;
mod icons_and_scrolling;
mod tints_bars_and_selection;
mod window_and_updates;
mod witness_and_hotspots;

use icons_and_scrolling::routed_script;
