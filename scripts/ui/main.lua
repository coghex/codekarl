-- The ui VM: the common demo. It opens a resizable window of 1280 by 800 screen pixels (its minimum) with a solid clear colour, logs when the
-- window is open, and logs the source of a close request (Escape or the close button). The window's own close button ends the run; Escape
-- closes what is open (a tooltip, a list-bar picker, a window) and, with nothing left, opens the pause menu (`lib/menu.lua`) and declines.
-- Run headless (--headless, or no [window] backend), `window.open` is ignored with one record and the rest
-- of the script runs unchanged.
--
-- The widget library is in `lib/` (`require` loads modules from beneath this script's directory only). The date readout and the
-- hover tooltip (with `[game] scenario` only: that is when `game` exists) are built from it, and `frame.on_update` keeps their
-- layout against the window's current size and gives the pointer events to the widgets.

local ui = require("lib.ui")
local text = require("lib.text")
local panel = require("lib.panel")
local label = require("lib.label")
local pointer = require("lib.pointer")
local button = require("lib.button")
local windows = require("lib.window")
local lists = require("lib.list")
local listbar = require("lib.listbar")
local theme = require("lib.theme")
local date_text = require("lib.time")
local location = require("lib.location")
local location_detail = require("lib.location_detail")
local tooltip = require("lib.tooltip")
local classes = require("lib.classes")
local food_display = require("lib.food")
local menu = require("lib.menu")
local typing = require("lib.typing")
local fullscreen_key = require("lib.fullscreen_key")
local find_popup = require("lib.find_popup")
local cards = require("lib.cards")
local character_cards = require("lib.character_cards")
local character_screen = require("lib.character_screen")
local go_to = require("lib.go_to")
local place_names = require("lib.place_names")

local P = ui.P
local MARGIN = 8 -- UI units from the window's edges

-- The window opens at its minimum, in screen pixels (the owner: "for now at the minimum"; the size will be a setting later) and the user
-- can enlarge it. `window.open` returns the initial view in UI units for this pixel-sized window, which the first layout starts from; then
-- each update reports the window's size as it is.
local initial_graphics = settings ~= nil and settings.graphics ~= nil and settings.graphics()
  or {width = 1280, height = 800, mode = "windowed"}
local OPEN_WIDTH, OPEN_HEIGHT = window.open{
  title = "Codekarl", unit = "pixels", width = initial_graphics.width, height = initial_graphics.height,
  resizable = true, min_width = 1280, min_height = 800,
  clear = {0.10, 0.25, 0.45},
}
if settings ~= nil and settings.set ~= nil and initial_graphics.mode ~= nil and initial_graphics.mode ~= "windowed" then
  settings.set("window.mode", initial_graphics.mode)
end
local view = {width = OPEN_WIDTH, height = OPEN_HEIGHT, margin = MARGIN}
windows.update_viewport(view.width, view.height)

-- Relayouts of the anchored elements, run when the window's size changes. Each is registered by the element.
local relayouts = {}
local help_window = nil
local places_window = nil
local expedition_layer = nil
local expedition_panel = nil
local expedition_update = nil

if game ~= nil then
  if game.expeditions ~= nil then expedition_layer = require("lib.expeditions").new() end
  -- The time bar is created with the first `game_time`: fixed transport controls and speed boxes, then the changing date.
  local time_colours = theme.kind("time_bar")
  local time_group = ui.create_group()
  local readout = text.line(0, 0, time_group, time_colours.text)
  local time_panel = nil
  -- The date's slot: its left edge, its width in UI pixels, and the number of digits of the year it was measured for.
  local slot_x = nil
  local slot_width = nil
  local slot_digits = nil
  local readout_key = "date_readout"
  tooltip.attach(readout_key, function() return tooltip.explanation("date") end)
  pointer.register(readout_key, {
    on_event = function() end,
    on_hover = function() end,
    on_overflow = function() end,
  })
  local places_panel = nil
  local places_buttons = {}
  local places_group = nil
  local places_bar_visible = true
  local modes_panel = nil
  local modes_group = nil
  local mode_buttons = {}
  local shown_mode = "off"
  local layers_button, layers_picker
  local layers = {rivers = false, roads = false, expeditions = false}
  local speed_boxes = {}
  local time_controls = {}
  local event_button
  local event_log = require("lib.event_log").new{view = view, changed = function(open) if event_button then event_button:set_selected(open) end end}
  -- The history graph windows (CK-441): opened from the graph icons of the location tab and the time bar's graph button.
  local graph_button
  local graph_windows = require("lib.graph_window")
  graph_windows.init{view = view}
  require("lib.location").set_graph_handler(function(subject, graph_key) graph_windows.open{subject = subject, graph = graph_key} end)
  -- The location panel, made below the time bar; the bar's graph button reads the place it shows.
  local location_panel
  -- The time bar's graph button (CK-651): the people of the place the location panel shows, or the picker when there is none or it is an
  -- abandoned site, which has no economy. Each click opens a window of its own.
  local function open_graphs()
    local id = location_panel:shown_place()
    local place = id ~= nil and require("lib.place_names").place(id) or nil
    if place ~= nil and place.state ~= "abandoned" then
      graph_windows.open{columns = true, subject = {kind = "place", id = id}, graph = "people"}
    else
      graph_windows.open{columns = true}
    end
  end
  -- The culture windows (CK-463): opened from a culture's name on a pop card, a pop's row or detail, or the ledger.
  local culture_window = require("lib.culture_window")
  culture_window.init{view = view}
  require("lib.location").set_culture_handler(function(id) culture_window.open(id) end)
  -- The contracts window and document stack (CK-476).
  local contracts_window = require("lib.contracts_window")
  contracts_window.init{view = view}
  local contract_document = require("lib.contract_document")
  contract_document.init{view = view}
  windows.set_overlay_groups(contract_document.groups)
  local shown_speed = nil
  local shown_paused = nil
  local fill_ledger
  local ledger_revision = nil
  -- The world the newest snapshot carried (CK-375): it rises when a load replaces the simulation, and the character screen closes on it.
  local current_world = 0
  local character_panel = nil -- the character screen, made with the ledger below

  local function year_digits(year)
    return #string.format("%d", year)
  end

  local function measure_slot(year)
    slot_digits = year_digits(year)
    slot_width = date_text.widest(year)
  end

  -- The date ends at its slot's right edge, so only its day and month move when its width changes.
  local function place_date()
    text.move(readout, slot_x + (slot_width - readout.width) * P, time_panel.y + 4 * P)
  end

  -- The panel follows the date's slot, not the date: it changes only with the window's size and the year's number of digits.
  local function fit_bar()
    local width = slot_x - time_panel.x + (slot_width + 36) * P
    local height = 19 * P
    local x, y = ui.anchor("top_left", width, height, MARGIN, MARGIN, view.width, view.height)
    time_panel:set_rect(x, y, width, height)
    render.set_hit("time_bar", {{x = time_panel.x, y = time_panel.y, width = time_panel.width, height = time_panel.height}}, time_group)
    place_date()
    event_button:move(slot_x + (slot_width + 3) * P, y + 2 * P)
    graph_button:move(slot_x + (slot_width + 19) * P, y + 2 * P)
    render.set_hit(readout_key, {{x = slot_x, y = y + 4 * P, width = slot_width * P, height = readout.height * P}}, time_group)
  end

  -- Defined below, with the Places window.
  local open_ledger

  local function help_button(x, y)
    local help_width, help_height = button.measure("?")
    return button.new{
      x = x,
      y = y,
      text = "?",
      group = time_group,
      kind = "time_bar",
      on_click = function()
        if help_window ~= nil then
          help_window:raise()
          return
        end
        local lines = {
          "drag: pan",
          "scroll: zoom",
          "click a place: details",
          "space: pause",
          "1-5: speed",
          "esc: close window",
        }
        local width_px = 0
        local height_px = 0
        for _, line in ipairs(lines) do
          local size = font.layout(line)
          width_px = math.max(width_px, size.width)
          height_px = height_px + size.height
        end
        height_px = height_px + (#lines - 1) * 2
        local created
        created = windows.new{
          title = "Help",
          content_width = width_px * P,
          content_height = height_px * P,
          on_close = function()
            if help_window == created then help_window = nil end
          end,
        }
        local y = 0
        for _, line in ipairs(lines) do
          local item = label.new{x = 0, y = y, text = line, group = created.content, owner = created}
          local item_height = select(2, item:size())
          y = y + item_height + 2 * P
        end
        help_window = created
      end,
    }
  end

  local function fit_places_bar()
    if places_panel == nil then return end
    local x, y = ui.anchor("top_right", places_panel.width, places_panel.height, -MARGIN, MARGIN, view.width, view.height)
    places_panel:set_rect(x, y, places_panel.width, places_panel.height)
    render.set_hit("places_bar", {{x = x, y = y, width = places_panel.width, height = places_panel.height}}, places_group)
    places_buttons.locations:move(x + 5 * P, y + 2 * P)
    places_buttons.pops:move(x + 5 * P + 16 * P, y + 2 * P)
    places_buttons.characters:move(x + 5 * P + 32 * P, y + 2 * P)
  end

  local function set_places_bar_visible(visible)
    if places_group ~= nil and places_bar_visible ~= visible then
      render.set_group_visible(places_group, visible)
      places_bar_visible = visible
    end
  end

  local function create_places_bar()
    local width, height = 55 * P, 19 * P
    local x, y = ui.anchor("top_right", width, height, -MARGIN, MARGIN, view.width, view.height)
    places_group = ui.create_group()
    places_panel = panel.new{
      x = x, y = y, width = width, height = height, kind = "places_bar", cut = 6, group = places_group,
    }
    -- Publish the bar capture before the button's narrower region.
    render.set_hit("places_bar", {{x = x, y = y, width = width, height = height}}, places_group)
    places_buttons.locations = button.new{
      x = x + 5 * P, y = y + 2 * P, icons = {"location"}, icon = "location",
      tooltip = "places",
      kind = "places_bar",
      group = places_group,
      on_click = function() open_ledger("locations") end,
    }
    places_buttons.pops = button.new{
      x = x + 21 * P, y = y + 2 * P, icons = {"pops"}, icon = "pops",
      tooltip = "pops",
      kind = "places_bar",
      group = places_group,
      on_click = function() open_ledger("pops") end,
    }
    places_buttons.characters = button.new{
      x = x + 37 * P, y = y + 2 * P, icons = {"characters"}, icon = "characters",
      tooltip = "characters",
      kind = "places_bar",
      group = places_group,
      on_click = function() open_ledger("characters") end,
    }
  end

  -- The map modes' bar (milestone 9, slices 8, 10b and 12a): three icon buttons, centred at the bottom of the window, choose the map mode that colours each
  -- place red to green (the goods in store against the most it holds, or the year's yield against the other places') or draws the land
  -- from black to white by its height. The button of the mode that shows is selected; pressing it turns the mode off, pressing another
  -- changes the mode.
  local MODE_BUTTON_WIDTH = 13 -- UI pixels: the 9-pixel icon and the button's padding
  local MODES_WIDTH = 5 + 5 * MODE_BUTTON_WIDTH + 4 * 3 + 5

  -- Centred at the bottom of the window, its bottom edge a margin above the window's: it does not depend on any other panel.
  local function modes_origin()
    return ui.anchor("bottom", MODES_WIDTH * P, 19 * P, 0, -MARGIN, view.width, view.height)
  end

  local function fit_modes_bar()
    if modes_panel == nil then return end
    local x, y = modes_origin()
    modes_panel:set_rect(x, y, MODES_WIDTH * P, 19 * P)
    render.set_hit("modes_bar", {{x = x, y = y, width = MODES_WIDTH * P, height = 19 * P}}, modes_group)
    layers_button:move(x + 5 * P, y + 2 * P)
    mode_buttons.stockpile:move(x + (5 + MODE_BUTTON_WIDTH + 3) * P, y + 2 * P)
    mode_buttons.yield:move(x + (5 + 2 * (MODE_BUTTON_WIDTH + 3)) * P, y + 2 * P)
    mode_buttons.elevation:move(x + (5 + 3 * (MODE_BUTTON_WIDTH + 3)) * P, y + 2 * P)
    mode_buttons.fertility:move(x + (5 + 4 * (MODE_BUTTON_WIDTH + 3)) * P, y + 2 * P)
  end

  local function select_mode(name)
    local wanted = name == shown_mode and "off" or name
    -- A mode the map lane refuses leaves the one that showed.
    if not pcall(game.set_map_mode, wanted) then
      return
    end
    game.mark_unsaved()
    shown_mode = wanted
    for key, mode_button in pairs(mode_buttons) do
      mode_button:set_selected(key == shown_mode)
    end
  end

  local function create_modes_bar()
    local x, y = modes_origin()
    modes_group = ui.create_group()
    modes_panel = panel.new{
      x = x, y = y, width = MODES_WIDTH * P, height = 19 * P, kind = "places_bar", cut = 6, group = modes_group,
    }
    -- Publish the bar capture before the buttons' narrower regions.
    render.set_hit("modes_bar", {{x = x, y = y, width = MODES_WIDTH * P, height = 19 * P}}, modes_group)
    layers_button = button.new{
      x = x + 5 * P, y = y + 2 * P, icons = {"layers"}, icon = "layers", tooltip = "map layers", kind = "places_bar", group = modes_group,
      on_click = function() layers_picker:toggle() end,
    }
    layers_picker = listbar.layers{
      opener = layers_button.key,
      position = function(width, height)
        local left, top = modes_origin()
        return left, top - height - P
      end,
      value = function(name) return layers[name] end,
      change = function(name, shown)
        layers[name] = shown
        if name == "expeditions" and not shown and expedition_layer then expedition_layer:clear() end
        game.set_map_layer(name, shown)
      end,
      on_open = function() layers_button:set_selected(true) end,
      on_close = function() layers_button:set_selected(false) end,
    }
    mode_buttons.stockpile = button.new{
      x = x + (5 + MODE_BUTTON_WIDTH + 3) * P, y = y + 2 * P, icons = {"stockpile"}, icon = "stockpile", tooltip = "stockpile map", kind = "places_bar", group = modes_group,
      on_click = function() select_mode("stockpile") end,
    }
    mode_buttons.yield = button.new{
      x = x + (5 + 2 * (MODE_BUTTON_WIDTH + 3)) * P, y = y + 2 * P, icons = {"yield"}, icon = "yield", tooltip = "yield map", kind = "places_bar",
      group = modes_group,
      on_click = function() select_mode("yield") end,
    }
    mode_buttons.elevation = button.new{
      x = x + (5 + 3 * (MODE_BUTTON_WIDTH + 3)) * P, y = y + 2 * P, icons = {"elevation"}, icon = "elevation", tooltip = "elevation map", kind = "places_bar",
      group = modes_group,
      on_click = function() select_mode("elevation") end,
    }
    mode_buttons.fertility = button.new{
      x = x + (5 + 4 * (MODE_BUTTON_WIDTH + 3)) * P, y = y + 2 * P, icons = {"fertility"}, icon = "fertility", tooltip = "fertility", kind = "places_bar",
      group = modes_group, on_click = function() select_mode("fertility") end,
    }
    tooltip.attach(mode_buttons.stockpile.key, function() return tooltip.explanation("stockpile_map") end)
    tooltip.attach(mode_buttons.yield.key, function() return tooltip.explanation("yield_map") end)
    tooltip.attach(mode_buttons.elevation.key, function() return tooltip.explanation("elevation_map") end)
    tooltip.attach(mode_buttons.fertility.key, function() return tooltip.explanation("fertility_map") end)
  end

  local function update_speed_box(box)
    local outline = time_colours.speed_box
    if box.hovered or box.pressed then outline = time_colours.hot end
    if outline ~= box.outline_tint then
      render.set_tint(box.outline, outline)
      box.outline_tint = outline
    end
    local filled = box.index <= shown_speed or box.pressed
    local inner = filled and time_colours.speed_fill or "#00000000"
    if inner ~= box.inner_tint then
      render.set_tint(box.inner, inner)
      box.inner_tint = inner
    end
  end

  local function speed_box_widget(index, key)
    local box = {index = index, key = key, hovered = false, pressed = false}
    function box:on_event(event, eligible)
      if event.kind == "down" then
        if not self.pressed then
          self.pressed = true
          pointer.pressed(self.key, true)
          update_speed_box(self)
        end
      elseif event.kind == "up" then
        if self.pressed then
          self.pressed = false
          pointer.pressed(self.key, false)
          update_speed_box(self)
          if eligible ~= false and event.inside == true then
            game.control("time_speed_" .. self.index)
          end
        end
      elseif event.kind == "cancel" then
        self.pressed = false
        pointer.pressed(self.key, false)
        update_speed_box(self)
      end
    end
    function box:functional()
      return true
    end
    function box:on_hover(hovered)
      self.hovered = hovered
      update_speed_box(self)
    end
    function box:on_overflow()
      self.pressed = false
      pointer.pressed(self.key, false)
      update_speed_box(self)
    end
    return box
  end

  local function update_speed(time)
    shown_speed = time.speed
    for index, box in ipairs(speed_boxes) do
      update_speed_box(box)
    end
  end

  theme.watch(speed_boxes, function(boxes)
    for _, box in ipairs(boxes) do update_speed_box(box) end
  end)

  local function create_bar(time, content)
    local help_width = select(1, button.measure("?"))
    local date_left = 90 + help_width / P + 4
    measure_slot(time.year)
    local width = (date_left + slot_width + 36) * P
    local height = 19 * P
    local x, y = ui.anchor("top_left", width, height, MARGIN, MARGIN, view.width, view.height)
    -- The panel and broad capture region precede all button regions.
    time_panel = panel.new{x = x, y = y, width = width, height = height, kind = "time_bar", cut = 6, group = time_group}
    render.set_hit("time_bar", {{x = x, y = y, width = width, height = height}}, time_group)
    for index = 1, 5 do
      local box_x = x + (48 + 8 * (index - 1)) * P
      local outline = render.create_quad{
        texture = ui.texture("ui/theme/speed_box.png"),
        x = box_x, y = y + 4 * P, width = 6 * P, height = 11 * P,
        tint = time_colours.speed_box, group = time_group,
      }
      local filled = index <= time.speed
      local inner_tint = filled and time_colours.speed_fill or "#00000000"
      local inner = render.create_quad{
        texture = ui.texture("ui/theme/white.png"),
        x = box_x + 2 * P, y = y + 6 * P, width = 2 * P, height = 7 * P,
        tint = inner_tint, group = time_group,
      }
      local key = "speed_" .. index
      local widget = speed_box_widget(index, key)
      tooltip.label(key, "speed " .. index)
      widget.outline, widget.outline_tint = outline, time_colours.speed_box
      widget.inner, widget.inner_tint = inner, inner_tint
      speed_boxes[index] = widget
      render.set_hit(key, {{x = x + (47 + 8 * (index - 1)) * P, y = y + 2 * P, width = 8 * P, height = 15 * P}}, time_group)
      pointer.register(key, widget)
    end

    local row_y = y + 2 * P
    button.new{x = x + 5 * P, y = row_y, icons = {"rewind"}, icon = "rewind", tooltip = "slower", kind = "time_bar", group = time_group,
      on_click = function() game.control("time_slower") end}
    time_controls.pause = button.new{x = x + 19 * P, y = row_y, icons = {"pause", "play"},
      icon = time.paused and "play" or "pause", tooltip = time.paused and "play" or "pause", kind = "time_bar", group = time_group,
      on_click = function() game.control("time_pause") end}
    button.new{x = x + 31 * P, y = row_y, icons = {"fast_forward"}, icon = "fast_forward", tooltip = "faster", kind = "time_bar", group = time_group,
      on_click = function() game.control("time_faster") end}

    shown_speed = time.speed
    shown_paused = not not time.paused

    help_button(x + 90 * P, row_y)
    slot_x = x + date_left * P
    text.set_segments(readout, text.colour_numbers(content, theme.colour("text"), theme.colour("number")))
    place_date()
    render.set_hit(readout_key, {{x = slot_x, y = y + 4 * P, width = slot_width * P, height = readout.height * P}}, time_group)
    create_places_bar()
    create_modes_bar()
    event_button = button.new{x = slot_x + (slot_width + 3) * P, y = row_y, icons = {"event_log"}, icon = "event_log",
      tooltip = "event log", kind = "time_bar", group = time_group, on_click = function() if event_log:is_open() then event_log:close() else event_log:open() end end}
    graph_button = button.new{x = slot_x + (slot_width + 19) * P, y = row_y, icons = {"graph"}, icon = "graph",
      tooltip = "graphs", kind = "time_bar", group = time_group, on_click = open_graphs}
  end

  -- The location panel: the left third of the screen below the time bar, filled from the economy view of the revision `game_time`
  -- carries (`game.place`), never from live state.
  local detail_panel
  local pop_vehicle
  local last_events_revision = 0
  location_panel = location.new{
    on_detail = function(kind, id, index, world)
      if world ~= current_world then return end
      detail_panel:open(kind, id, require("lib.place_names").name_of(id), index, location_panel:current_revision(), last_events_revision, world)
    end,
    view = view,
    -- The title bar's go-to button: the camera goes to the place and zooms in (the window is the place's own and stays).
    on_go = function(id, revision) go_to.to("location", id, revision) end,
    top = function()
      if time_panel ~= nil then
        return time_panel.y + time_panel.height + MARGIN
      end
      return 0
    end,
  }

  if expedition_layer ~= nil and game.expedition_camera ~= nil then
    local following, manual, last_tick = false, nil, nil
    local function stop_follow()
      following, manual = false, nil
      if expedition_panel then expedition_panel:set_following(false) end
    end
    windows.observe_open(function(_, spec)
      if not spec.expedition_owned then
        stop_follow()
        if expedition_panel and expedition_panel:is_open() and (spec.kind == 'place' or spec.kind == 'social') then expedition_panel:discard() end
      end
    end)
    local function go(zoom, expected)
      if not expedition_panel or not expedition_panel:is_open() then return false end
      local ok, generation = pcall(game.expedition_camera, expedition_panel.id, expedition_panel.world, zoom, expected or false)
      if not ok then stop_follow(); return false end
      manual = generation
      return true
    end
    expedition_panel = require('lib.expedition_panel').new{
      view = view, top = function() return time_panel ~= nil and time_panel.y + time_panel.height + MARGIN or 0 end,
      on_close = function()
        stop_follow()
        if expedition_layer.selected == expedition_panel.id then expedition_layer:clear() end
      end,
      on_go = function() go(true) end,
      on_follow = function()
        if following then stop_follow() elseif go(false) then following = true; expedition_panel:set_following(true) end
      end,
      on_child = stop_follow,
    }
    expedition_update = function(data)
      local selected = expedition_layer.selected
      if expedition_panel:is_open() and expedition_panel.world ~= data.world then expedition_panel:discard(); pop_vehicle = nil end
      if expedition_panel:is_vehicle() and expedition_panel.origin_pop and selected ~= nil then expedition_panel:discard(); pop_vehicle = nil end
      if expedition_panel:is_vehicle() and expedition_panel.origin_pop then
        if pop_vehicle then
          local ok, row = pcall(game.pop_trade, pop_vehicle.place, pop_vehicle.index - 1, data.world)
          if ok and row and row.tick ~= pop_vehicle.tick then
            pop_vehicle.tick = row.tick
            for _, vehicle in ipairs(row.vehicles) do
              if vehicle.number == pop_vehicle.number then expedition_panel:refresh({home = pop_vehicle.place, vehicles = {vehicle}}); break end
            end
          end
        end
        return
      end
      if expedition_panel:is_vehicle() and selected ~= nil and selected ~= expedition_panel.id then expedition_panel:discard() end
      local trip
      for _, entry in ipairs(data.trips) do if entry.id == selected then trip = entry; break end end
      if not trip or not trip.panel then
        if expedition_panel:is_vehicle() then
          if last_tick ~= data.tick or not expedition_panel.ended then
            last_tick = data.tick
            local parent = expedition_panel.data
            local ok, row = pcall(game.pop_trade, parent.home, parent.trader_slot, data.world)
            if ok and row then
              for _, vehicle in ipairs(row.vehicles) do
                if vehicle.number == expedition_panel.vehicle.number then
                  parent.vehicles = {vehicle}; expedition_panel:refresh(parent); break
                end
              end
            end
          end
          expedition_panel:trip_ended(); stop_follow(); return
        end
        if expedition_panel:is_open() then expedition_panel:close() end
        stop_follow(); last_tick = nil; return
      end
      trip.panel.icon = trip.icon
      if following then
        local ok, generation = pcall(game.expedition_camera, false)
        if not ok or generation ~= manual then stop_follow() end
      end
      if not expedition_panel:is_open() or expedition_panel.id ~= selected or expedition_panel.world ~= data.world then
        if detail_panel ~= nil then detail_panel:close() end
        if character_panel ~= nil then character_panel:close() end
        if location_panel.window ~= nil and not location_panel.window.closed then location_panel.window:close() end
        expedition_panel:open(selected, data.world, trip.panel); last_tick = data.tick
      elseif last_tick ~= data.tick then
        expedition_panel:refresh(trip.panel); last_tick = data.tick
        if following then go(false, manual) end
      end
    end
    relayouts[#relayouts + 1] = function() expedition_panel:relayout() end
  end

  -- A load replaces the world: every window, popup and tooltip over the old one closes, and only the bars stay. It runs before the
  -- panels follow the new snapshot, so none is drawn again on its way out. The menu closes its settings, glossary and save windows.
  local function close_for_load()
    tooltip.close_all()
    listbar.close_open()
    menu.close()
    find_popup.close()
    if detail_panel ~= nil then detail_panel:close() end
    if character_panel ~= nil then character_panel:close() end
    if expedition_panel ~= nil and expedition_panel:is_open() then expedition_panel:discard(); pop_vehicle = nil end
    if location_panel.window ~= nil and not location_panel.window.closed then location_panel.window:close() end
    if places_window ~= nil and not places_window.closed then places_window:close() end
    if help_window ~= nil then help_window:close() end
    event_log:close()
    graph_windows.close_all()
    culture_window.close_all()
    contracts_window.close_all()
    contract_document.close_all()
  end

  game.on_time(function(time)
    local world = time.world or 0
    if world ~= current_world then close_for_load() end
    current_world = world
    event_log:refresh(time)
    graph_windows.refresh(time)
    culture_window.refresh(time)
    contracts_window.refresh(time)
    contract_document.refresh(time.economy_revision, current_world)
    layers.rivers, layers.roads, layers.expeditions = not not time.rivers, not not time.roads, not not time.expeditions
    if layers_picker ~= nil then layers_picker:refresh() end
    require("lib.save_screen").set_time(time)
    last_events_revision = time.events_revision
    find_popup.set_revision(time.economy_revision, current_world)
    location_panel:set_revision(time.economy_revision, time.weather, time.year, time.month, time.day, time.hour, current_world)
    if detail_panel ~= nil then detail_panel:refresh(time.economy_revision, time.events_revision, current_world) end
    classes.set_revision(time.economy_revision)
    -- The character screen reads the character again under this snapshot's revision, or closes (a new world, a character no longer live).
    if character_panel ~= nil then character_panel:refresh(time.economy_revision, current_world) end
    if fill_ledger ~= nil and places_window ~= nil and not places_window.closed
      and ledger_revision ~= location_panel:current_revision() then
      fill_ledger()
    end
    local content = date_text.date(time)
    if time_panel == nil then
      create_bar(time, content)
      return
    end
    text.set_segments(readout, text.colour_numbers(content, theme.colour("text"), theme.colour("number")))
    if year_digits(time.year) ~= slot_digits then
      measure_slot(time.year)
      fit_bar()
    else
      place_date()
    end
    if time.speed ~= shown_speed then update_speed(time) end
    local paused = not not time.paused
    if paused ~= shown_paused then
      -- The second button key is stable: rewind is first and the pause/play control is second.
      -- Keep the button object rather than routing state changes through a scene-wide rebuild.
      time_controls.pause:set_icon(paused and "play" or "pause")
      time_controls.pause:set_tooltip(paused and "play" or "pause")
      shown_paused = paused
    end
    tooltip.refresh()
  end)
  relayouts[#relayouts + 1] = function()
    if time_panel ~= nil then
      fit_bar()
    end
  end
  relayouts[#relayouts + 1] = function() event_log:fit() end
  relayouts[#relayouts + 1] = function() graph_windows.fit() end
  relayouts[#relayouts + 1] = function() culture_window.fit() end
  relayouts[#relayouts + 1] = function() contracts_window.fit() end
  relayouts[#relayouts + 1] = function() contract_document.fit() end
  relayouts[#relayouts + 1] = fit_places_bar
  relayouts[#relayouts + 1] = fit_modes_bar

  -- A place's `id` and `name` (`game_select`'s fields, a map click's or a places-list row's) open the location panel, or show that
  -- place in it. The places list only selects.
  local function show_place(selection)
    if expedition_panel ~= nil then expedition_panel:discard() end
    location_panel:show(selection)
    -- An open character screen stays over the left slot until it is closed.
    if character_panel ~= nil then character_panel:raise() end
  end

  relayouts[#relayouts + 1] = function()
    location_panel:relayout()
    if detail_panel ~= nil then detail_panel:relayout() end
  end

  game.on_select(show_place)

  local ledger_list = nil
  local ledger_cards = nil -- the Characters tab's card stack (it has cards where the other tabs have a list)
  local ledger_bar = nil
  local ledger_tabs = nil
  local ledger_selections = {}
  local ledger_culture_zones = {}
  local ledger_key = "locations"
  local LEDGER_TABS = {
    {key = "locations", icon = "location", tooltip = "places"},
    {key = "pops", icon = "pops", tooltip = "pops"},
    {key = "characters", icon = "characters", tooltip = "characters"},
  }

  -- Long labels end before a following numeric column; use whole UTF-8 code points and the title's two-dot ellipsis rule.
  local function clip_column(value, width)
    if width <= 0 then return "" end
    if font.layout(value).width <= width then return value end
    if font.layout("..").width > width then return "" end
    local count = utf8.len(value) or 0
    while count > 0 do
      local boundary = utf8.offset(value, count + 1)
      local prefix = boundary ~= nil and value:sub(1, boundary - 1) or value
      local candidate = prefix .. ".."
      if font.layout(candidate).width <= width then return candidate end
      count = count - 1
    end
    return ".."
  end

  local function pop_colour(kind)
    local ok, colour = pcall(theme.colour, "pop_" .. tostring(kind))
    if ok and colour ~= nil then return colour end
    return theme.colour("text")
  end

  -- What the list bar of each tab sorts and filters by (CK-295): the labels are the ones the owner approved.
  local LEDGER_BARS = {
    locations = {
      sorts = {
        {key = "name", label = "name", first = "ascending"},
        {key = "people", label = "people", first = "descending"},
        {key = "food", label = "food", first = "descending"},
      },
      groups = {{key = "kind", label = "kind"}},
    },
    pops = {
      sorts = {
        {key = "type", label = "type", first = "ascending"},
        {key = "culture", label = "culture", first = "ascending"},
        {key = "people", label = "people", first = "descending"},
        {key = "place", label = "place", first = "ascending"},
      },
      groups = {{key = "type", label = "type"}, {key = "religion", label = "religion"}, {key = "culture", label = "culture"}},
    },
    characters = {sorts = character_cards.SORTS, groups = character_cards.GROUPS},
  }

  -- The character screen over the left slot (CK-375 §6), made when a card is clicked.
  character_panel = character_screen.new{
    view = view,
    top = function()
      if time_panel ~= nil then
        return time_panel.y + time_panel.height + MARGIN
      end
      return 0
    end,
    -- The pop tab's open-location button: the screen has closed, and the place shows in the location panel.
    open_place = function(id, name)
      location_panel:show({id = id, name = name})
    end,
  }

  detail_panel = location_detail.new{
    view = view,
    top = function() return time_panel ~= nil and time_panel.y + time_panel.height + MARGIN or 0 end,
    on_go = function(id, revision) go_to.to("location", id, revision) end,
    open_vehicle = function(vehicle, place, index, world)
      if not expedition_panel or world ~= current_world then return end
      local ok, current = pcall(game.pop_trade, place, index - 1, tostring(world))
      if not ok or not current then return end
      local live
      for _, candidate in ipairs(current.vehicles) do if candidate.number == vehicle.number then live = candidate; break end end
      if not live then return end
      local expected_kind = detail_panel.item_kind
      detail_panel:close()
      pop_vehicle = {place = place, index = index, number = vehicle.number, tick = nil}
      expedition_panel:open_from_pop(live, place, tostring(world), function()
        pop_vehicle = nil
        local still_current = pcall(game.pop_trade, place, index - 1, tostring(world))
        if world == current_world and still_current then detail_panel:return_to_pop(place, index, expected_kind,
          location_panel:current_revision(), last_events_revision, world) end
      end)
    end,
    open_character = function(id, world)
      if world == current_world then character_panel:open(id, location_panel:current_revision(), world) end
    end,
  }

  -- A click on a character's card: the screen shows that character, read at the revision the newest snapshot carried and in its world.
  local function open_character(id, world)
    local revision = location_panel:current_revision()
    if revision == nil or revision == 0 or world ~= current_world then return end
    character_panel:open(id, revision, current_world)
  end

  -- What `go_to.to` opens for a thing, in the revision it was given (CK-381): a place's window, a pop's place on the pops tab, a character's
  -- screen. A river has none.
  local function place_named(id)
    for _, place in ipairs(game.places()) do
      if place.id == id then return place end
    end
    return nil
  end
  go_to.set_openers{
    location = function(id, revision)
      local place = place_named(id)
      if place ~= nil then
        location_panel:show(place, nil, revision)
        if character_panel ~= nil then character_panel:raise() end
      end
    end,
    pop = function(id, revision)
      local place = place_named(id.place)
      if place ~= nil then
        location_panel:show(place, "pops", revision)
        if character_panel ~= nil then character_panel:raise() end
      end
    end,
    character = function(id, revision)
      if revision ~= nil and revision ~= 0 then character_panel:open(id, revision, current_world) end
    end,
  }

  -- A right-click on a ledger row or card (CK-381): the camera goes to the thing the tag of the region it was routed against names, without
  -- zooming, and nothing opens. The tag holds the thing, the revision the row was drawn from and the world, so the click keeps them however
  -- the ledger changed before it was dispatched; a tag of a world a load has replaced does nothing. (A right button press only.)
  pointer.observe_tagged(function(event, eligible)
    if eligible and event.button == "right" then go_to.camera_from_tag(event.tag, current_world) end
  end)

  -- The places tab's header row and its data rows, or the pops tab's rows (no header). Each data row carries what the list bar reads
  -- (`sort`, `filter`) and the place a click on it opens (`place`); the list is given only the cells and the rest. The cells are not
  -- laid out here: a row's `lay(width)` lays them out against the width of a row in UI pixels, once the rows that show are settled
  -- and the list has said how wide a row is (CK-299: 5 pixels less than the view while its scroll bar shows).
  local function ledger_items(key)
    local places = game.places()
    local revision = location_panel:current_revision()
    local header, rows = nil, {}
    if key == "locations" then
      header = {}
      header.lay = function(width)
        header.cells = {
          {text = "name", x = 1, align = "left", colour = theme.colour("term"), identity = true},
          {text = "people", x = width - 37, align = "right", colour = theme.colour("term"), identity = true},
          {text = "food", x = width - 3, align = "right", colour = theme.colour("term"), identity = true},
        }
      end
      header.tooltip = function(_, _, cell)
        local explanations = {[1] = "location", [2] = "population", [3] = "food_for_year"}
        local explanation = explanations[cell]
        if explanation == nil then return nil end
        return tooltip.explanation(explanation), tostring(cell)
      end
      for _, place in ipairs(places) do
        local place_view = revision ~= nil and game.place(place.id, revision) or nil
        local row = {place = place, sort = {name = place.name}, filter = {kind = place.kind}, pin = place.id,
          tag = go_to.tag("location", place.id, revision, current_world)}
        row.lay = function(width)
          local label = place.name
          if place.state == "abandoned" then label = label .. " (" .. place.kind:gsub("_", " ") .. ")" end
          row.cells = {{text = clip_column(label, width - 72), x = 1, align = "left"}}
          if place.state == "abandoned" then
            row.cells[2] = {text = "abandoned", x = width - 3, align = "right", colour = theme.colour("term"), identity = true}
          elseif place_view ~= nil and #place_view.pops > 0 then
            row.cells[2] = {text = tostring(place_view.workers + place_view.dependents), x = width - 37, align = "right"}
            row.cells[3] = {text = food_display.label(place_view.sustainability_pm), x = width - 3, align = "right"}
          end
        end
        if place_view ~= nil and #place_view.pops > 0 then
          row.sort.people = place_view.workers + place_view.dependents
          row.sort.food = type(place_view.sustainability_pm) == "number" and place_view.sustainability_pm or nil
        end
        local place_id = place.id
        row.tooltip = function(_, _, cell)
          local class, args
          if cell == 1 then class, args = "location", {place = place_id}
          elseif cell == 2 and place.state == "abandoned" then return tooltip.explanation("abandoned"), tostring(cell)
          elseif cell == 2 and place_view ~= nil then class, args = "population", {place = place_id}
          elseif cell == 3 and place_view ~= nil then class, args = "place_food", {place = place_id}
          else return nil end
          return tooltip.content(class, args), tostring(cell)
        end
        rows[#rows + 1] = row
      end
    else
      for _, place in ipairs(places) do
        local place_view = revision ~= nil and game.place(place.id, revision) or nil
        if place_view ~= nil then
          for pop_index, pop in ipairs(place_view.pops) do
            local kind = pop.kind
            local kind_culture = kind .. " " .. pop.culture
            local row = {
              place = place,
              pin = place.id .. "#" .. (pop_index - 1),
              sort = {type = kind, culture = pop.culture, people = pop.workers + pop.dependents, place = place.name},
              filter = {type = kind, religion = pop.religion, culture = pop.culture},
              stripe = pop_colour(pop.kind),
              icon = {name = "pops", colour = pop_colour(pop.kind), identity = true},
              tag = go_to.tag("pop", go_to.pop_id(place.id, pop_index - 1), revision, current_world),
            }
            row.lay = function(width)
              -- Where the culture's name lies in the first cell, for a click on it (CK-463): the clipped text may end before it does.
              local shown = clip_column(kind_culture, width - 120)
              local culture_left = 16 + font.layout(kind .. " ").width
              row.culture_zone = {id = pop.culture, left = culture_left, right = 16 + font.layout(shown).width}
              row.cells = {
                {text = shown, x = 16, align = "left", colour = pop_colour(pop.kind), identity = true},
                {text = tostring(pop.workers + pop.dependents), x = width - 70, align = "right"},
                {text = clip_column(place.name, 63), x = width - 66, align = "left"},
              }
            end
            local place_id, selected_pop_index = place.id, pop_index
            row.tooltip = function(lx, _, cell)
              -- Over the culture's name (CK-463) the culture's own explanation; over the rest of the cell the pop kind's.
              local zone = row.culture_zone
              if cell == 1 and zone ~= nil and type(lx) == "number" and lx >= zone.left * P and lx < zone.right * P then
                return tooltip.explanation(pop.culture), "culture"
              end
              if cell == "icon" or cell == 1 then
                return tooltip.explanation(kind), tostring(cell)
              elseif cell == 2 then
                return tooltip.content("pop_size", {place = place_id, pop = selected_pop_index}), tostring(cell)
              elseif cell == 3 then
                return tooltip.content("location", {place = place_id}), tostring(cell)
              end
              return nil
            end
            rows[#rows + 1] = row
          end
        end
      end
    end
    return header, rows, revision
  end

  -- The bar under the ledger's list. Its choices start again with a new bar (the ledger opens, the tab changes) and stay while the
  -- bar lives, across a refresh for a new economy revision and across a change of the game window's size.
  local function ensure_ledger_bar()
    if ledger_bar ~= nil then return end
    local spec = LEDGER_BARS[ledger_key]
    ledger_bar = listbar.new{
      window = places_window,
      sorts = spec.sorts,
      groups = spec.groups,
      on_change = function() fill_ledger(true) end,
    }
  end

  -- Shows the ledger's rows through its list bar. A change of the bar's choices starts the list from its first row (`reset_scroll`); a
  -- refresh for a new revision keeps the scroll.
  -- The Characters tab: the cards of `game.characters(revision)` in the card stack, through the same list bar.
  -- The newest card of a character for a tooltip that outlives the Characters tab (CK-423).
  character_cards.set_provider(function(id, world)
    if world ~= current_world then return false end
    local revision = location_panel:current_revision()
    if revision == nil or revision == 0 then return nil end
    local ok, list = pcall(game.characters, revision)
    if not ok then return nil end
    for _, card in ipairs(list) do
      if card.id == id then return card end
    end
    return nil
  end)

  local function fill_characters(reset_scroll)
    ensure_ledger_bar()
    local revision = location_panel:current_revision()
    local list = {}
    if revision ~= nil and revision ~= 0 then
      local ok, answer = pcall(game.characters, revision)
      if ok then list = answer end
    end
    local items = character_cards.items(ledger_bar:view(character_cards.rows(list)), open_character, current_world,
      function(id) return go_to.tag("character", id, revision, current_world) end)
    local height = math.max(P, places_window.content_height - listbar.HEIGHT)
    if ledger_cards ~= nil and not ledger_cards.closed then
      ledger_cards:set_items(items)
      if reset_scroll == true then ledger_cards:set_pos(0) end
    else
      ledger_cards = cards.new{
        window = places_window, x = 0, y = 0, width = places_window.content_width, height = height,
        gap = character_cards.GAP, items = items,
      }
    end
    ledger_revision = revision
  end

  fill_ledger = function(reset_scroll)
    if places_window == nil or places_window.closed then return end
    if ledger_key == "characters" then return fill_characters(reset_scroll) end
    ensure_ledger_bar()
    local header, data, revision = ledger_items(ledger_key)
    local rows, selections, culture_zones = {}, {}, {}
    if header ~= nil then rows[1] = header end
    for _, row in ipairs(ledger_bar:view(data)) do
      rows[#rows + 1] = row
      -- Keep the click mapping in lockstep with the rows across refreshes.
      selections[#rows] = row.place
      -- The row itself: its zone is set when the rows are laid out, after this loop (and again on a resize).
      culture_zones[#rows] = row
    end
    ledger_selections = selections
    ledger_culture_zones = culture_zones
    -- The rows that show are settled: the list says how wide a row is for that many, and the cells are laid out against it.
    local has_list = ledger_list ~= nil and not ledger_list.closed
    local visible_rows = has_list and ledger_list.rows
      or math.max(1, math.min(lists.MAX_ROWS, (places_window.content_height - listbar.HEIGHT) // lists.ROW))
    local row_width = lists.row_width(places_window.content_width, visible_rows, #rows) // P
    for _, row in ipairs(rows) do row.lay(row_width) end
    if has_list then
      ledger_list:set_items(rows)
      if reset_scroll == true then ledger_list:set_pos(0) end
    else
      ledger_list = lists.new{
        window = places_window,
        x = 0,
        y = 0,
        width = places_window.content_width,
        rows = visible_rows,
        items = rows,
        tooltips = true,
        numbers = true,
        tags = true,
        on_select = function(index, at_x, at_y)
          local selection = ledger_selections[index]
          -- A click on the culture's name in a pop's row opens that culture's window instead of the place (CK-463 section 2.1).
          local laid = ledger_culture_zones[index]
          local zone = laid ~= nil and laid.culture_zone or nil
          if zone ~= nil and at_x ~= nil and at_y ~= nil and at_y >= 1 and at_y < 12 and at_x >= zone.left and at_x < zone.right then
            culture_window.open(zone.id)
            return
          end
          if selection ~= nil then
            location_panel:show(selection, ledger_key == "pops" and "pops" or nil)
            if character_panel ~= nil then character_panel:raise() end
          end
        end,
      }
    end
    ledger_revision = revision
  end

  local function fit_ledger()
    if places_window == nil or places_window.closed then return end
    local width = math.max(ui.snap_size(view.width // 3), ui.snap_size(location.ledger_min_width()))
    local height = math.max(ui.snap_size(view.height - MARGIN), ui.snap_size(24 * P))
    places_window:set_outer_size(width, height)
    places_window:move_to(view.width - places_window.outer_width, MARGIN)
    if ledger_list ~= nil and not ledger_list.closed then
      ledger_list:destroy()
      ledger_list = nil
    end
    if ledger_cards ~= nil and not ledger_cards.closed then
      ledger_cards:destroy()
      ledger_cards = nil
    end
    fill_ledger()
  end

  local function select_ledger_tab(key)
    ledger_key = key
    if ledger_list ~= nil and not ledger_list.closed then
      ledger_list:destroy()
      ledger_list = nil
    end
    if ledger_cards ~= nil and not ledger_cards.closed then
      ledger_cards:destroy()
      ledger_cards = nil
    end
    -- The other tab has other choices, and they start again.
    if ledger_bar ~= nil then
      ledger_bar:destroy()
      ledger_bar = nil
    end
    fill_ledger()
  end

  -- The ledger replaces the former places dropdown; rows open the location panel without closing this window.
  open_ledger = function(key)
    if places_window ~= nil and not places_window.closed then
      ledger_tabs:select(key)
      places_window:raise()
      return
    end
    local created
    created = windows.new{
      title = "ledger",
      clip_title = true,
      draggable = false,
      outer_width = math.max(ui.snap_size(view.width // 3), ui.snap_size(location.ledger_min_width())),
      outer_height = math.max(ui.snap_size(view.height - MARGIN), ui.snap_size(24 * P)),
      kind = "places_bar",
      x = 0,
      y = MARGIN,
      on_close = function()
        if places_window == created then
          places_window = nil
          ledger_list = nil
          ledger_cards = nil
          ledger_bar = nil
          ledger_tabs = nil
          ledger_revision = nil
          set_places_bar_visible(true)
        end
      end,
    }
    places_window = created
    ledger_key = key
    ledger_tabs = require("lib.tabs").new{
      window = created,
      items = LEDGER_TABS,
      selected = key,
      on_select = select_ledger_tab,
    }
    created:move_to(view.width - created.outer_width, MARGIN)
    set_places_bar_visible(false)
    fill_ledger()
  end

  relayouts[#relayouts + 1] = fit_ledger
  relayouts[#relayouts + 1] = function()
    character_panel:relayout()
  end

  -- The map's place name uses the shared delayed tooltip system. T6 supplies richer location content.
  game.on_hover(function(hover)
    tooltip.map_hover(hover, hover and {class = "location", args = {place = hover.id}} or nil)
  end)

  -- A change of the place-name choice (CK-423) relabels what is open, by place id and at the revision each view holds: tooltips (the map's
  -- hover tooltip among them, after the rest), the location panel, the character screen, the event log, the find popup and the places ledger. It needs no
  -- restart, no new revision and no tick, so it works with the game paused.
  place_names.on_change(function()
    location_panel:relabel()
    if expedition_panel ~= nil then expedition_panel:relabel() end
    character_panel:relabel()
    event_log:relabel()
    graph_windows.relabel()
    culture_window.relabel()
    contracts_window.relabel()
    contract_document.relabel()
    find_popup.relabel()
    if fill_ledger ~= nil then fill_ledger() end
    -- The tooltips last, once every list they were opened over is rebuilt: a tooltip opened over a place's row or a character's card is read
    -- again for that subject (see `tooltip.refresh`), so a locked one shows the new name and never another place's.
    tooltip.refresh()
  end)
end

-- Every update gives the pointer to the dispatcher (which makes scene calls only for a change a widget shows) and, when the window's
-- size changed, relayouts the anchored elements. An update with an unchanged size and nothing for the dispatcher makes no scene call.
frame.on_update(function(update)
  -- An update's typing is handled first, all of it, and then its pointer events (lib/typing.lua).
  typing.dispatch(update)
  if expedition_layer ~= nil then expedition_layer:update(game.expeditions(expedition_layer.selected or false), update.width, update.height) end
  pointer.dispatch(update.pointer)
  if expedition_layer ~= nil then
    local data = game.expeditions(expedition_layer.selected or false)
    expedition_layer:update(data, update.width, update.height)
    if expedition_update ~= nil and data ~= nil then expedition_update(data) end
  end
  theme.refresh()
  require("lib.graph_window").poll()
  require("lib.settings_window").update(update)
  listbar.update(update)
  find_popup.update(update, view)
  fullscreen_key.update(update)
  if update.width ~= view.width or update.height ~= view.height then
    view.width = update.width
    view.height = update.height
    windows.update_viewport(view.width, view.height)
    for _, relayout in ipairs(relayouts) do
      relayout()
    end
    menu.relayout()
    find_popup.relayout()
  end
  tooltip.update(update)
end)

print("ui: loaded")
log.info("loaded")


window.on_opened(function()
  log.info("the window is open")
end)

window.on_close_request(function(source)
  log.info("close requested by " .. source)
  -- Escape closes what is open and, with nothing left, opens the pause menu; the close button ends the run.
  if source == "key" and find_popup.current() then find_popup.close(); return false end
  if source == "key" and expedition_layer and expedition_layer.selected ~= nil and (not expedition_panel or not expedition_panel:is_open()) then expedition_layer:clear(); return false end
  return menu.close_request(source, view)
end)

function startup()
  print("ui: startup")
  log.info("startup")
end

function shutdown()
  print("ui: shutdown")
  log.info("shutdown")
end
