//! The list bar (CK-295, slice L2): `scripts/ui/lib/listbar.lua` in a real UI VM, in the script test rig, with no window.
//!
//! The shipped library runs over the real `render` API; a Lua shadow of the scene (the prelude's `scene`, `lines`) records every
//! quad, group offset, clip, hit region and text line the library makes, so a test reads what was drawn and where. Pointer cases
//! drive the real input path: Rust feeds the events, the script's frame hook dispatches them and calls `listbar.update` as
//! `main.lua` does. Nothing sleeps.

use ck_lua::ConfigValue;
use ck_window::{PointerEvent, ScrollUnit};
use std::fmt::Write;

use super::group_tests::Rig;
use super::widget_witness_tests::points;

/// The Lua every test starts with: the scene shadow, the text and tooltip observers, the frame hook of `main.lua` (dispatcher,
/// `listbar.update`, tooltips), the Escape callback, and small helpers. The window is 800 by 600 points.
pub(super) const PRELUDE: &str = r#"
local ui = require("lib.ui")
local pointer = require("lib.pointer")
local text = require("lib.text")
local theme = require("lib.theme")
P = ui.P
windows = require("lib.window")
lb = require("lib.listbar")
tooltip = require("lib.tooltip")
button = require("lib.button")
lists = require("lib.list")
pointer_lib = pointer
theme_lib = theme

function note(s) window.record(s) end
function expect(ok, message) if not ok then error(message or "expectation failed", 2) end end
function eq(actual, wanted, label)
  if actual ~= wanted then error((label or "value") .. ": got " .. tostring(actual) .. ", wanted " .. tostring(wanted), 2) end
end

-- The scene shadow.
scene = {quads = {}, groups = {}, hits = {}, seq = 0}
texture_names = {}
local real_texture = ui.texture
ui.texture = function(name)
  local token = real_texture(name)
  texture_names[token] = name
  return token
end
local real = {}
for _, name in ipairs({"create_group", "destroy_group", "set_group_offset", "set_group_clip", "create_quad", "destroy_quad",
    "set_rect", "set_position", "set_tint", "set_hit"}) do
  real[name] = render[name]
end
render.create_group = function()
  local group = real.create_group()
  scene.groups[group] = {x = 0, y = 0}
  return group
end
render.set_group_offset = function(group, x, y)
  real.set_group_offset(group, x, y)
  scene.groups[group].x, scene.groups[group].y = x, y
end
render.set_group_clip = function(group, clip)
  real.set_group_clip(group, clip)
  scene.groups[group].clip = clip
end
render.create_quad = function(spec)
  local quad = real.create_quad(spec)
  scene.seq = scene.seq + 1
  scene.quads[quad] = {id = quad, seq = scene.seq, texture = texture_names[spec.texture], x = spec.x, y = spec.y,
    w = spec.width, h = spec.height, tint = spec.tint, group = spec.group}
  return quad
end
render.set_rect = function(quad, x, y, w, h)
  real.set_rect(quad, x, y, w, h)
  local kept = scene.quads[quad]
  kept.x, kept.y, kept.w, kept.h = x, y, w, h
end
render.set_position = function(quad, x, y)
  real.set_position(quad, x, y)
  local kept = scene.quads[quad]
  kept.x, kept.y = x, y
end
render.set_tint = function(quad, tint)
  real.set_tint(quad, tint)
  scene.quads[quad].tint = tint
end
render.destroy_quad = function(quad)
  real.destroy_quad(quad)
  scene.quads[quad] = nil
end
render.set_hit = function(key, rects, group)
  real.set_hit(key, rects, group)
  scene.hits[key] = rects ~= nil and {rects = rects, group = group} or nil
end
render.destroy_group = function(group)
  real.destroy_group(group)
  scene.groups[group] = nil
  for id, kept in pairs(scene.quads) do if kept.group == group then scene.quads[id] = nil end end
  for key, kept in pairs(scene.hits) do if kept.group == group then scene.hits[key] = nil end end
end

-- The text lines.
lines = {}
local real_line, real_set, real_segments = text.line, text.set, text.set_segments
local real_colour, real_destroy = text.set_colour, text.destroy
text.line = function(x, y, group, colour, font_name)
  local line = real_line(x, y, group, colour, font_name)
  line.test_runs = {}
  lines[#lines + 1] = line
  return line
end
-- CK-324: right after a set, before any move can repair it, every glyph quad is where its glyph belongs on the line.
local function expect_laid_out(line)
  for index, glyph in ipairs(line.glyphs) do
    local kept = scene.quads[glyph.quad]
    local wanted = line.x + glyph.x * P
    if kept == nil or kept.x ~= wanted then
      error("glyph " .. index .. " of a line is drawn at " .. tostring(kept and kept.x) .. ", not at " .. wanted, 3)
    end
  end
end
text.set = function(line, content)
  real_set(line, content)
  expect_laid_out(line)
  line.test_runs = {{text = content, colour = line.colour}}
end
text.set_segments = function(line, segments)
  real_segments(line, segments)
  expect_laid_out(line)
  line.test_runs = {}
  for _, segment in ipairs(segments) do line.test_runs[#line.test_runs + 1] = {text = segment.text, colour = segment.colour or line.colour} end
end
text.set_colour = function(line, colour)
  real_colour(line, colour)
  for _, run in ipairs(line.test_runs) do run.colour = colour end
end
text.destroy = function(line)
  real_destroy(line)
  line.test_dead = true
end

-- The one-line hover labels, by key.
labels = {}
local real_label = tooltip.label
tooltip.label = function(key, words)
  labels[key] = words
  return real_label(key, words)
end

function line_text(line)
  local parts = {}
  for _, run in ipairs(line.test_runs) do parts[#parts + 1] = run.text end
  return table.concat(parts)
end
-- Where a quad or a line is, in screen points: its own position and its group's offset.
function offset_of(group)
  local kept = group ~= nil and scene.groups[group] or nil
  return kept ~= nil and kept.x or 0, kept ~= nil and kept.y or 0
end
function line_at(line)
  local gx, gy = offset_of(line.group)
  return line.x + gx, line.y + gy
end
function quad_at(quad)
  local gx, gy = offset_of(quad.group)
  return quad.x + gx, quad.y + gy, quad.w, quad.h
end
-- The live text lines of a group that hold text, in creation order.
function lines_in(group)
  local found = {}
  for _, line in ipairs(lines) do
    if not line.test_dead and line.group == group and line_text(line) ~= "" then found[#found + 1] = line end
  end
  return found
end
-- The live quads of a group, in creation order, optionally of one texture.
function quads_in(group, texture)
  local found = {}
  for _, quad in pairs(scene.quads) do
    if quad.group == group and (texture == nil or quad.texture == texture) then found[#found + 1] = quad end
  end
  table.sort(found, function(a, b) return a.seq < b.seq end)
  return found
end
-- A hit region's first rectangle, in screen points.
function hit_rect(key)
  local kept = scene.hits[key]
  if kept == nil then return nil end
  local gx, gy = offset_of(kept.group)
  local rect = kept.rects[1]
  return rect.x + gx, rect.y + gy, rect.width, rect.height
end
function centre_of(x, y, w, h) return x + w / 2, y + h / 2 end
marked = {}
function mark(name, x, y)
  marked[name] = {x, y}
  note(string.format("%s %g %g", name, x, y))
end
function point_of(name) return marked[name][1], marked[name][2] end
function count_hits(prefix)
  local count = 0
  for key in pairs(scene.hits) do if key:sub(1, #prefix) == prefix then count = count + 1 end end
  return count
end

-- The frame hook of main.lua.
frame.on_update(function(update)
  pointer.dispatch(update.pointer)
  require("lib.settings_window").update(update)
  lb.update(update)
  tooltip.update(update)
  if on_frame ~= nil then on_frame(update) end
end)
window.on_close_request(function(source) return windows.close_request(source) end)

-- A window of the given content size in UI pixels, at (20, 20), of the `place` kind.
function new_window(width, height, kind)
  W = windows.new{title = "list", content_width = width * P, content_height = height * P, x = 20, y = 20, kind = kind or "place"}
  return W
end
function content_origin() return W:content_origin() end

-- A row of the fixtures.
function row(name, kind, people, extra)
  local r = {name = name, sort = {name = name, people = people}, filter = {kind = kind}}
  for key, value in pairs(extra or {}) do r[key] = value end
  return r
end
function names(rows)
  local out = {}
  for index, item in ipairs(rows) do out[index] = item.name end
  return table.concat(out, ",")
end
SORTS = {{key = "name", label = "name", first = "ascending"}, {key = "people", label = "people", first = "descending"}}
GROUPS = {{key = "kind", label = "kind"}}
function new_bar(extra)
  changes = 0
  local spec = {window = W, sorts = SORTS, groups = GROUPS, on_change = function() changes = changes + 1 end}
  for key, value in pairs(extra or {}) do spec[key] = value end
  bar = lb.new(spec)
  return bar
end
steps = {}
"#;

pub(super) fn script(body: &str, steps: &[&str]) -> String {
    let mut queued = String::new();
    for step in steps {
        writeln!(queued, "steps[#steps + 1] = function()\n{step}\nend")
            .expect("a string takes text");
    }
    format!(
        "{PRELUDE}\n{body}\n{queued}\nwindow.on_opened(function() table.remove(steps, 1)() end)\n"
    )
}

pub(super) fn rig(body: &str, steps: &[&str]) -> Rig {
    let mut rig = Rig::new_fixture_body(&script(body, steps));
    rig.deliver_fixture_frame_at(800, 600, 2);
    rig
}

pub(super) fn notes(rig: &Rig) -> Vec<String> {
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

/// The last point the script marked as `name`.
pub(super) fn point(rig: &Rig, name: &str) -> (f64, f64) {
    let prefix = format!("{name} ");
    let line = notes(rig)
        .into_iter()
        .rev()
        .find(|line| line.starts_with(&prefix))
        .unwrap_or_else(|| panic!("no mark {name}: {:?}", notes(rig)));
    let mut parts = line[prefix.len()..].split_whitespace();
    (
        parts.next().unwrap().parse().unwrap(),
        parts.next().unwrap().parse().unwrap(),
    )
}

pub(super) fn frame(rig: &mut Rig) {
    rig.deliver_fixture_frame_at(800, 600, 2);
}

pub(super) fn click_at(rig: &mut Rig, (x, y): (f64, f64)) {
    rig.feed(&[
        PointerEvent::Down(points(x, y)),
        PointerEvent::Up(points(x, y)),
    ]);
    frame(rig);
}

pub(super) fn click(rig: &mut Rig, name: &str) {
    let at = point(rig, name);
    click_at(rig, at);
}

pub(super) fn hover(rig: &mut Rig, (x, y): (f64, f64)) {
    rig.feed(&[PointerEvent::Move(points(x, y))]);
    frame(rig);
}

fn wheel(rig: &mut Rig, (x, y): (f64, f64), lines: i32) {
    rig.feed(&[PointerEvent::Scroll {
        position: points(x, y),
        amount: lines * 256,
        unit: ScrollUnit::Lines,
    }]);
    frame(rig);
}

/// The Lua that opens a picker as a press on its button does, and marks where things are for the pointer: the two buttons, the
/// open picker's rows, and a point over no key.
pub(super) const MARKS: &str = r#"
function marks()
  local ox, oy = content_origin()
  for name, b in pairs({filter = bar.filter_button, sort = bar.sort_button}) do
    local w, h = b:size()
    mark(name .. "_button", ox + b.x + w / 2, oy + b.y + h / 2)
  end
  if bar.picker ~= nil then
    local rows = bar.picker.rows
    for index, r in ipairs(rows) do
      if r.key ~= nil then
        local x, y, w, h = hit_rect(r.key)
        mark("row" .. index, x + w / 2, y + h / 2)
      end
    end
    local x, y, w, h = hit_rect(bar.picker.panel_key)
    mark("panel", x + w - 3, y + 2)
    mark("panel_corner", x + 1, y + h - 1)
  end
  mark("elsewhere", 700, 500)
end
"#;

pub(super) const PROBE: &str = r#"
-- A key outside the window with a lockable tooltip, for the tooltip cases.
render.set_hit("probe", {{x = 600, y = 400, width = 60, height = 40}})
tooltip.attach("probe", function() return {"probe"} end)
pointer_lib.register("probe", {on_event = function() end, on_hover = function() end, on_overflow = function() end})
"#;

mod filters_and_sorting;
mod layers_and_events;
mod scrollbar_and_dispatch;
mod sort_hover_and_initial_ticks;
