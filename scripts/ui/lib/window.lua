-- Draggable, clipped UI windows. Geometry and the public API use window points;
-- the renderer applies each group's offset to the window-local contents.
local ui = require("lib.ui")
local frame = require("lib.frame")
local label = require("lib.label")
local button = require("lib.button")
local theme = require("lib.theme")
local pointer = require("lib.pointer")

local P = ui.P
local PAD = 3 * P
local BOTTOM = 5 * P -- the bottom padding: the content rectangle lies wholly inside the bottom-right cut of 7
local CUT = 7
local TITLE_X = (CUT + 1) * P -- the title starts inside the cut title bar
local windows = {}
local open_observers = {}
local viewport = {width = 800, height = 600}
local counter = 0
local modal_backdrop
local modal_overlays = {}
local overlay_groups_fn = nil

local window = {}
local Window = {}
Window.__index = Window

local function floor_grid(value)
  return math.floor(value / P) * P
end

local function clamp(value, low, high)
  return math.max(low, math.min(value, high))
end

-- The content size, in points, that makes a window `outer_width` by `outer_height` points whatever its title says: every title is one
-- font height tall, and the content sits inside the padding, under the title bar and above the bottom padding.
local function content_of(outer_width, outer_height)
  local title_height = (font.layout("").height + 4) * P
  return outer_width - 2 * PAD, outer_height - title_height - PAD - BOTTOM
end

-- The groups of a window in drawing order: chrome, content, then each attached item's groups in attach order.
local function stack(self)
  local groups = {self.chrome, self.content}
  for _, item in ipairs(self.attached) do
    for _, group in ipairs(item.groups) do
      groups[#groups + 1] = group
    end
  end
  return groups
end

-- Keep every library window on the same side of the pause-menu backdrop as its modal owner. Ordinary windows are listed first,
-- followed by the backdrop and the modal windows in window order. The tooltip overlay remains the UI library's top group.
local function restack()
  local groups = {}
  for _, candidate in ipairs(windows) do
    if not candidate.modal then
      for _, group in ipairs(stack(candidate)) do groups[#groups + 1] = group end
    end
  end
  if overlay_groups_fn ~= nil then
    for _, group in ipairs(overlay_groups_fn()) do groups[#groups + 1] = group end
  end
  if modal_backdrop ~= nil then groups[#groups + 1] = modal_backdrop end
  for _, candidate in ipairs(windows) do
    if candidate.modal then
      local overlay = modal_overlays[candidate]
      if overlay ~= nil then groups[#groups + 1] = overlay end
      for _, group in ipairs(stack(candidate)) do groups[#groups + 1] = group end
    end
  end
  if #groups > 0 then ui.raise_groups(groups) end
end

-- Lays the attached items out for the window's current position and content rectangle, in the callback that changed them.
local function layout_items(self, only)
  local origin_x, origin_y = self.x + PAD, self.y + self.title_height + PAD
  local content_clip = {x = origin_x, y = origin_y, width = self.content_width, height = self.content_height}
  if only ~= nil then
    only:layout(origin_x, origin_y, content_clip)
    return
  end
  for _, item in ipairs(self.attached) do
    item:layout(origin_x, origin_y, content_clip)
  end
end

local function limits(self)
  local visible = math.min(16 * P, self.outer_width)
  local low_x = visible - self.outer_width
  local high_x = floor_grid(viewport.width - visible)
  if high_x < low_x then
    high_x = low_x
  end
  local high_y = math.max(0, floor_grid(viewport.height - self.title_height))
  return low_x, high_x, high_y
end

local function clamp_position(self, x, y)
  local low_x, high_x, high_y = limits(self)
  return clamp(ui.snap(x), low_x, high_x), clamp(ui.snap(y), 0, high_y)
end

-- The title to show when the window keeps its given width (`clip_title`): the whole title if it fits in the room the tabs and the close
-- button leave, else its longest start that does, cut between characters, with two dots, else nothing. `window.title` always keeps the whole title.
local function clipped_title(self)
  local reserved = 0
  for _, item in ipairs(self.title_items) do
    if item.reserved_width ~= nil then
      reserved = reserved + item:reserved_width()
    end
  end
  local room = self.outer_width - TITLE_X - 4 * P - reserved
  if self.close_width > 0 then
    room = room - self.close_width - P
  end
  room = room - self.title_button_room
  if font.layout(self.title).width * P <= room then
    return self.title
  end
  local count = utf8.len(self.title) or 0
  while count > 0 do
    local text = self.title:sub(1, utf8.offset(self.title, count + 1) - 1) .. ".."
    if font.layout(text).width * P <= room then
      return text
    end
    count = count - 1
  end
  -- Not even the two dots fit: no title.
  return ""
end

local function dimensions(self)
  local title = font.layout(self.title)
  self.title_height = (title.height + 4) * P
  local close_width = 0
  if not self.fixed then
    close_width = select(1, button.measure("x"))
  end
  self.close_width = close_width
  if self.clip_title then
    -- The width is the one asked for, whatever the title: the title is clipped to fit instead.
    self.outer_width = math.max(self.content_width + 2 * PAD, self.fixed and 17 * P or 0)
    self.shown_title = clipped_title(self)
  else
    self.shown_title = self.title
    local title_width = TITLE_X + title.width * P + 4 * P
    if not self.fixed then
      title_width = title_width + close_width + P
    end
    self.outer_width = math.max(
      self.content_width + 2 * PAD,
      title_width,
      self.fixed and 17 * P or 0
    )
  end
  local shown = font.layout(self.shown_title)
  self.title_text_width = shown.width * P
  self.title_text_height = shown.height * P
  self.outer_height = self.title_height + PAD + self.content_height + BOTTOM
end

local function publish_chrome(self)
  self.frame:set_rect(0, 0, self.outer_width, self.outer_height)
  self.title_bar:set_rect(0, 0, self.outer_width, self.title_height)
  if self.divider ~= nil then
    render.set_rect(self.divider, P, self.title_height, self.outer_width - 2 * P, P)
  end
  local title_hit_width = self.fixed and self.outer_width or self.outer_width - self.close_width - P
  if self.title_line_text ~= self.shown_title then
    self.title_line_text = self.shown_title
    self.title_line:set_text(self.shown_title)
  end
  self.title_line:move(TITLE_X, (self.title_height - self.title_text_height) / 2)
  render.set_hit(self.frame_key, {
    {x = 0, y = 0, width = self.outer_width, height = self.outer_height},
  }, self.chrome)
  render.set_hit(self.title_key, {
    {x = 0, y = 0, width = title_hit_width, height = self.title_height},
  }, self.chrome)
  if self.close_button ~= nil then
    self.close_button:move(self.outer_width - self.close_width - P, 0)
  end
  local right = self.outer_width - self.close_width - 2 * P
  for _, control in ipairs(self.title_buttons) do
    local width = control:size()
    control:move(right - width, 0)
    right = right - width - P
  end
  for _, item in ipairs(self.title_items) do
    item:place_in_title(self)
  end
  render.set_group_clip(self.content, {
    x = self.x + PAD,
    y = self.y + self.title_height + PAD,
    width = self.content_width,
    height = self.content_height,
  })
end

local function set_position(self, x, y)
  self.x, self.y = clamp_position(self, x, y)
  render.set_group_offset(self.chrome, self.x, self.y)
  render.set_group_offset(self.content, self.x + PAD, self.y + self.title_height + PAD)
  -- Keep the content clip in the same published UI callback as both offsets.
  render.set_group_clip(self.content, {
    x = self.x + PAD,
    y = self.y + self.title_height + PAD,
    width = self.content_width,
    height = self.content_height,
  })
  layout_items(self)
end

local function raise(self)
  if self.closed then
    return
  end
  for index, candidate in ipairs(windows) do
    if candidate == self then
      table.remove(windows, index)
      break
    end
  end
  windows[#windows + 1] = self
  restack()
end

function window.new(spec)
  spec = spec or {}
  counter = counter + 1
  if spec.outer_width ~= nil then
    -- The window's whole size is given (a panel that fills part of the screen): its content is what is left.
    spec.content_width, spec.content_height = content_of(spec.outer_width, spec.outer_height)
  end
  local self = setmetatable({
    id = counter,
    title = spec.title or "",
    content_width = ui.snap_size(spec.content_width or P),
    content_height = ui.snap_size(spec.content_height or P),
    x = spec.x,
    y = spec.y,
    kind = spec.kind or "window",
    fixed = spec.fixed == true,
    modal = spec.modal == true,
    draggable = spec.draggable ~= false,
    clip_title = spec.clip_title == true,
    on_close = spec.on_close,
    keep_open = spec.keep_open,
    on_title_click = spec.on_title_click,
    closed = false,
    attached = {},
    title_items = {},
    title_buttons = {},
    title_button_room = 0,
    _pointer_children = {},
  }, Window)
  dimensions(self)
  if self.x == nil then
    self.x = (viewport.width - self.outer_width) / 2
  end
  if self.y == nil then
    self.y = (viewport.height - self.outer_height) / 2
  end
  self.x, self.y = clamp_position(self, self.x, self.y)
  self.chrome = ui.create_group()
  self.content = ui.create_group()
  local colours = theme.kind(self.kind)
  self.colours = colours
  self.frame = frame.new{
    x = 0,
    y = 0,
    width = self.outer_width,
    height = self.outer_height,
    cut = CUT,
    corners = "tl_br",
    fill = colours.fill,
    line = colours.outline,
    group = self.chrome,
  }
  self.title_bar = frame.new{
    x = 0,
    y = 0,
    width = self.outer_width,
    height = self.title_height,
    cut = CUT,
    corners = "tl",
    fill = colours.outline,
    line = colours.outline,
    group = self.chrome,
  }
  if colours.divider ~= nil then
    self.divider = render.create_quad{
      texture = ui.texture("ui/theme/white.png"),
      x = P,
      y = self.title_height,
      width = self.outer_width - 2 * P,
      height = P,
      group = self.chrome,
      tint = colours.divider,
    }
  end
  self.title_line_text = self.shown_title
  self.title_line = label.new{x = TITLE_X, y = 0, text = self.shown_title, group = self.chrome, colour = colours.title_text}
  self.frame_key = ui.key("window_frame")
  self.title_key = ui.key("window_title")
  render.set_hit(self.frame_key, {{x = 0, y = 0, width = self.outer_width, height = self.outer_height}}, self.chrome)
  pointer.register(self.frame_key, self, self)
  render.set_hit(self.title_key, {{x = 0, y = 0, width = self.outer_width, height = self.title_height}}, self.chrome)
  pointer.register(self.title_key, self, self)
  if not self.fixed then
    self.close_button = button.new{
      x = self.outer_width - self.close_width - P,
      y = 0,
      text = "x",
      kind = self.kind,
      style = "title",
      group = self.chrome,
      owner = self,
      on_click = function() self:close() end,
    }
  end
  theme.watch(self, function(window)
    local c = window.colours
    window.frame:set_colours(c.fill, c.outline)
    window.title_bar:set_colours(c.outline, c.outline)
    window.title_line:set_colour(c.title_text)
  end)
  publish_chrome(self)
  render.set_group_offset(self.chrome, self.x, self.y)
  render.set_group_offset(self.content, self.x + PAD, self.y + self.title_height + PAD)
  ui.raise_groups{self.chrome, self.content}
  windows[#windows + 1] = self
  restack()
  for _, observer in ipairs(open_observers) do observer(self, spec) end
  return self
end

function window.observe_open(observer) open_observers[#open_observers + 1] = observer end

function Window:on_child_down()
  raise(self)
end

function Window:on_event(event, eligible)
  if self.closed then
    return
  end
  if eligible == false then
    return
  end
  if event.kind == "down" and event.key == self.title_key then
    if self.fixed then
      self.title_pressed = true
    elseif self.draggable then
      self.drag = {x = event.x, y = event.y, left = self.x, top = self.y}
    end
    if self.fixed or self.draggable then pointer.pressed(self.title_key, true) end
  elseif event.kind == "up" and self.fixed and event.key == self.title_key then
    local clicked = self.title_pressed and event.inside == true
    self.title_pressed = false
    pointer.pressed(self.title_key, false)
    if clicked and self.on_title_click ~= nil then
      self.on_title_click(self)
    end
  elseif (event.kind == "move" or event.kind == "up") and self.drag ~= nil then
    set_position(self, self.drag.left + event.x - self.drag.x, self.drag.top + event.y - self.drag.y)
    if event.kind == "up" then
      self.drag = nil
      pointer.pressed(self.title_key, false)
    end
  elseif event.kind == "cancel" then
    self.drag = nil
    self.title_pressed = false
    pointer.pressed(self.title_key, false)
  end
end

function Window:functional(key)
  if key == self.frame_key then return false end
  if key ~= self.title_key then return false end
  if self.fixed then return self.on_title_click ~= nil end
  return self.draggable == true
end

function Window:on_hover() end
function Window:on_overflow()
  self.drag = nil
  self.title_pressed = false
  pointer.pressed(self.title_key, false)
end

function Window:raise()
  raise(self)
end

-- Attaches an item (`groups`, `layout(origin_x, origin_y, content_clip)`, `destroy()`): it is laid out now and after every change of
-- the window's position or content rectangle, its groups are drawn above the content in attach order, and it is destroyed when the
-- window closes. Windows keep their own order: every window's stack is raised again, bottom first.
function Window:attach(item)
  if self.closed then
    error("window:attach: the window is closed", 2)
  end
  self.attached[#self.attached + 1] = item
  layout_items(self, item)
  restack()
end

-- Removes an item that destroyed itself.
function Window:detach(item)
  for index, candidate in ipairs(self.attached) do
    if candidate == item then
      table.remove(self.attached, index)
      return
    end
  end
end

function Window:move_to(x, y)
  if not self.closed then
    set_position(self, x, y)
  end
end

function Window:position()
  return self.x, self.y
end

function Window:size()
  return self.outer_width, self.outer_height
end

function Window:content_origin()
  return self.x + PAD, self.y + self.title_height + PAD
end

function Window:set_title(title)
  if self.closed then return end
  self.title = title
  dimensions(self)
  publish_chrome(self)
  set_position(self, self.x, self.y)
end

-- The room the title bar leaves for items of its own (tabs): from the end of the title text to the close button (or the edge), in
-- points from the window's left edge.
function Window:title_bounds()
  local right = self.outer_width - P
  if self.close_button ~= nil then
    right = self.outer_width - self.close_width - 2 * P
  end
  return TITLE_X + self.title_text_width + 3 * P, right - self.title_button_room
end

-- The room, in points, a title bar gives an icon button of its own (CK-381): the button and a gap before it. It sits at the right, next
-- to the close button, and the room is taken from what `title_bounds` gives the title's items.
function window.title_button_room(icon)
  return (button.measure_icon(icon)) + P
end

-- Adds an icon button at the right of the title bar, before the close button: `spec.icon` (an icon `lib.button` knows), `spec.tooltip` and
-- `spec.on_click`. A window has at most one; it takes its room from the title's items (tabs, the clipped title) and never from the
-- close button, and `window.min_outer_width` counts it when it is given its room.
function Window:add_title_button(spec)
  if self.closed then
    error("window:add_title_button: the window is closed", 2)
  end
  local control = button.new{
    x = 0,
    y = 0,
    icons = {spec.icon},
    icon = spec.icon,
    kind = self.kind,
    style = "title",
    group = self.chrome,
    owner = self,
    tooltip = spec.tooltip,
    on_click = spec.on_click,
  }
  self.title_buttons[#self.title_buttons + 1] = control
  self.title_button_room = self.title_button_room + window.title_button_room(spec.icon)
  dimensions(self)
  publish_chrome(self)
  set_position(self, self.x, self.y)
  return control
end

-- Adds an item to the title bar: `place_in_title(window)` is called now and whenever the title bar changes, and the item's quads
-- belong to the window's `chrome` group, which the window destroys.
function Window:add_title_item(item)
  if self.closed then
    error("window:add_title_item: the window is closed", 2)
  end
  self.title_items[#self.title_items + 1] = item
  -- A window that clips its title gives the item room first.
  dimensions(self)
  publish_chrome(self)
  set_position(self, self.x, self.y)
end

-- Gives the window a whole size, outer width by outer height, as its content size does.
function Window:set_outer_size(width, height)
  local content_width, content_height = content_of(width, height)
  self:set_content_size(content_width, content_height)
end

function Window:set_content_size(width, height)
  if self.closed then return end
  self.content_width = ui.snap_size(width)
  self.content_height = ui.snap_size(height)
  dimensions(self)
  publish_chrome(self)
  set_position(self, self.x, self.y)
end

function Window:close()
  if self.closed then return end
  self.closed = true
  theme.unwatch(self)
  self.drag = nil
  self.title_pressed = false
  pointer.unregister(self.frame_key)
  pointer.unregister(self.title_key)
  pointer.unregister_owner(self)
  render.set_hit(self.frame_key, nil, self.chrome)
  render.set_hit(self.title_key, nil, self.chrome)
  -- The items go before the window's own groups: each removes its group, its keys and its registrations.
  local attached = self.attached
  self.attached = {}
  for _, item in ipairs(attached) do
    item:destroy()
  end
  local chrome, content = self.chrome, self.content
  self.chrome, self.content = nil, nil
  render.destroy_group(chrome)
  render.destroy_group(content)
  for index, candidate in ipairs(windows) do
    if candidate == self then
      table.remove(windows, index)
      break
    end
  end
  restack()
  if self.on_close ~= nil then
    self.on_close(self)
  end
end

-- The least outer width, in points, of a window whose title bar holds `reserved` points of items of its own (tabs) beside its close
-- button (unless `fixed`) and the `button_room` of a title button (`window.title_button_room`), when it has one: the title start, the items, the close button and a gap each side, and at least the frame's 17 UI pixels.
function window.min_outer_width(reserved, fixed, button_room)
  local close = 0
  if not fixed then
    close = (button.measure("x")) + P
  end
  return math.max(17 * P, TITLE_X + reserved + (button_room or 0) + close + 2 * P)
end

function window.top()
  if modal_backdrop ~= nil then
    for index = #windows, 1, -1 do
      if windows[index].modal then return windows[index] end
    end
    return nil
  end
  return windows[#windows]
end

function window.set_modal_backdrop(group)
  modal_backdrop = group
  restack()
end

function window.clear_modal_backdrop(group)
  if modal_backdrop == group then
    modal_backdrop = nil
    restack()
  end
end

-- Places a modal layer over earlier modal windows but under its own window, so nested prompts block their parents too.
function window.set_modal_overlay(owner, group)
  modal_overlays[owner] = group
  restack()
end

function window.clear_modal_overlay(owner, group)
  if modal_overlays[owner] == group then
    modal_overlays[owner] = nil
    restack()
  end
end

function window.close_request(source)
  if source == "key" then
    -- A number field that is being edited comes first: that press puts its old number back and does nothing more.
    if require("lib.numberfield").cancel() then return false end
    local ok, tooltip = pcall(require, "lib.tooltip")
    if ok and tooltip.close_top() then return false end
    -- An open list-bar picker closes before any window does. The module is loaded at the first Escape, not at load, so that this file
    -- does not depend on a library that its callers use.
    if require("lib.listbar").close_open() then return false end
  end
  if source == "key" and window.top() ~= nil then
    -- A window may keep itself open (`keep_open`, CK-305: the save screen while a load is unanswered): Escape then does nothing at all.
    local top = window.top()
    if top.keep_open ~= nil and top.keep_open() then return false end
    top:close()
    return false
  end
  return true
end

function window.set_overlay_groups(fn)
  overlay_groups_fn = fn
  restack()
end

function window.restack()
  restack()
end

function window.update_viewport(width, height)
  viewport.width = width
  viewport.height = height
  for _, current in ipairs(windows) do
    set_position(current, current.x, current.y)
  end
end

return window
