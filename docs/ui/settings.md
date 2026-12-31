# UI subsystems: settings file and settings window

Extracted verbatim from [docs/ui-design.md](../ui-design.md) (§3.17 and §3.18) to keep the UI design index compact.

### 3.17 The settings file (accepted, CK-298)

CK-427 adds `[ui.colours]` overrides `general`, `location`, `social` and `expedition`. Each is an opaque `#rrggbb` string;
malformed entries are named and ignored independently. The values override the theme's base colours (§3.7). The UI sets them
with `settings.set("ui.colours.general", "#rrggbb")` (and the corresponding other keys), writes them at once, and removes all
four overrides with `settings.reset("colours")` without resetting other settings.

The player's settings are kept in `settings.toml`, a file apart from the configuration file. The owner chose "Own settings
file" and "At once" (`owner-direction-settings-designer-r1.md` in `.pipeline/coordination/ui-polish-design/`): a change acts
straight away and is kept. This is the first slice of the settings window (UI polish item 3). The window itself came with
CK-301 (§3.18): its general and map tabs are what sets and resets a setting in the shipped UI. Since CK-310 its input tab
sets and resets the player's keys, and since CK-308 its graphics tab the graphics settings. Since CK-326 the fullscreen
key sets the window mode as well (below).

- **Where:** in the parent directory of the saves directory (`[game] saves`). For `config/game.toml` that is the top of the
  copy, beside `saves/`; with no `[game]` table it is beside the configuration file. A run with no `--config` has no settings
  file. `/settings.toml` is in `.ignore`.
- **What it holds:** keys under the configuration file's own tables. The first six, of CK-298:
  - `[ui.tooltips]`: `delay`, `lock` and `lock_timer` (§3.13);
  - `[map]`: `pan_pixels_per_frame` (1 to 32), `zoom_steps_per_second` (1 to 60) and `scroll_points_per_step` (1 to 256).
  - **Since CK-307,** the four graphics settings: `[ui] scale`, `[ui] list_look`, `[window] width` and `[window] height`.
    Since CK-313 and CK-312 there are six, with `[frame] fps_limit` and `[window] mode`, and since CK-344 seven, with
    `[frame] vsync`.
  - **Since CK-309,** `[input.bindings]`: the player's key bindings. Both are below.
  - **Since CK-335,** `[debug]`: `level` and `rate`, the debug layer's two settings (the last part of this section).
- **Read at start,** after the configuration file (`apps/codekarl/src/config.rs`, `load_settings`). A key in it overrides the
  configuration's value; a key it does not have keeps the configuration's value, or the default. A missing file is not
  reported.
- **A bad entry is named and ignored.** An unknown table or key, or a value the configuration's own rule refuses, gives one
  `warn` record in the category `config` that names the file and the entry. The file's other entries apply and the game
  starts. A file that cannot be read or is not TOML is reported once and ignored whole. The configuration file itself is as
  strict as before.
- **The calls** are on the UI VM's `settings` table (`apps/codekarl/src/settings.rs`); the gameplay VM has none.
  - `settings.tooltips()` returns `{delay, lock, lock_timer}`, and `settings.map()` returns `{pan_pixels_per_frame,
    zoom_steps_per_second, scroll_points_per_step}`, as they are in force when called.
  - `settings.set(name, value)` sets one setting: `"ui.tooltips.delay"`, `"ui.tooltips.lock"`, `"ui.tooltips.lock_timer"`,
    `"map.pan_pixels_per_frame"`, `"map.zoom_steps_per_second"` or `"map.scroll_points_per_step"`. A refused value, a wrong
    type or an unknown name is a Lua error that names it, and nothing changes.
  - `settings.reset("tooltips")` and `settings.reset("map")` remove that tab's keys from the file and put back the
    configuration's values, or the defaults.
  - `settings.bindings()` returns the key bindings in force: an array of `{name, bindings}`, each binding a string of the
    `[input.bindings]` grammar such as `"Control+KeyP"`. The settings window's input tab shows them (§3.18). Since CK-309
    it lists only the player's actions, each with `default` and `fixed` too, and `settings.set_bindings` sets them (below).
- **A change acts at once.** The running map controller takes a new map value straight away. The tooltip module reads the
  tooltip values again when a new target comes under the pointer (§3.13).
- **And it is written at once.** Every accepted set and every reset writes the whole file through a temporary file and a
  rename, as a save is written. The file then holds exactly the overrides in force. A write that fails gives one `warn` record
  in `config`, and the change still holds for the run.

**Since CK-307: the graphics settings.** Four keys, a call that resizes the window, and a UI scale limit that acts at once. It
is the engine's side of the settings window's graphics tab. **Since CK-308 that tab and `main.lua` use it** (§3.18): the tab
reads, sets and resets these settings, and the game's script opens its window at the resolution kept. CK-313, CK-312 and
CK-344 each added a key (below).
The owner asked for a resolution to type: "it should be 'resolution' with two values available to input, here the player
can input whatever numbers they want, and it will clamp to minimums and maximums". For its range the owner chose
"Min 1280x800, max screen" (`owner-direction-settings-designer-r3.md` and `-r4.md`). The spec is
`runtime-m55/ck307-spec-r3.md` (sha256 `7a814cea…`).

- **The keys:**

  | Key | Values | Without it |
  |---|---|---|
  | `[ui] scale` | 1, 1.5 or 2 | no limit |
  | `[ui] list_look` | `"cards"` or `"rows"` | `"cards"` |
  | `[window] width` | a whole number of screen pixels, 1280 to 16,384 | 1280 |
  | `[window] height` | a whole number of screen pixels, 800 to 16,384 | 800 |
  | `[window] mode` (CK-312) | `"windowed"`, `"windowed_fullscreen"` or `"fullscreen"` | `"windowed"` |
  | `[frame] fps_limit` (CK-313) | a whole number, 30 to 240, or `"none"` | `"none"` |
  | `[frame] vsync` (CK-344) | `true` or `false` | `true` |

  - The configuration file takes all seven (`[ui] scale` is older, §3.3) and refuses a bad value as it refuses any other. The
    settings file takes all seven too, and names and ignores a bad one. Of `[frame]` the settings file takes only `fps_limit`
    and `vsync`.
  - **`[window] width` and `height` are the resolution kept:** what the player asked for, brought into the range. **Since
    CK-308 `main.lua` opens the game's window at it:** `window.open` gets `settings.graphics()`'s `width` and `height`, in
    screen pixels, and a least size of 1280 by 800. Before CK-308 it opened at 1280 by 800, written in the script.
  - **Since CK-308 `[ui] list_look` is the look in force** of the location panel's pops and buildings tabs. A panel starts
    on it, and its two look buttons set it (`scripts/ui/lib/list_look.lua`, §3.18). Before CK-308 it was only kept and read.
- **`settings.graphics()`** returns `{list_look, width, height, mode, vsync}` in force, `scale` (1, 1.5 or 2) when a limit is
  set, and `fps_limit`, a number, when a frame-rate limit is on. `mode` came with CK-312, `fps_limit` with CK-313 and
  `vsync`, which is always `true` or `false`, with CK-344.
  `width` and `height` are the resolution kept, never the window's size, which the updates report.
- **`settings.set("ui.scale", value)`** takes 1, 1.5 or 2, and **`settings.set("ui.list_look", value)`** takes `"cards"` or
  `"rows"`. Both are written like any set. `settings.set("frame.fps_limit", value)`, `settings.set("frame.vsync", value)`
  and `settings.set("window.mode", value)` are below.
- **`settings.resize(width, height)`** resizes the window. It takes two whole numbers of screen pixels that are not negative;
  anything else is a Lua error that names the argument.
  - **The resolution kept** is each number lowered to the screen's size and then brought into its key's range. It becomes
    `[window] width` and `height` in force and is written, in one write.
  - **The size used** is the resolution kept, lowered to the screen. On a screen smaller than 1280 by 800 it is the screen's
    size, while the pair kept and written stays 1280 by 800. So the file never holds a pair the next start refuses.
  - **The screen** is the main screen's visible size, in pixels, as the main thread read it at start
    (`apps/codekarl/src/window_api.rs`, `ResizeSession`). A headless run has no screen, and nothing limits a size there but
    16,384. **Since CK-312, in fullscreen mode it is the whole screen,** the menu bar's and the Dock's areas included.
  - **It returns the size used,** width and height, at once. It asks the main thread for that content size through the
    window's request slot, in points (the pixels divided by the screen's pixels per point, rounded up), and never waits.
    Of two requests not yet taken, the later wins.
  - **Without an open resizable window** the call is a Lua error, and nothing is kept or written.
  - **The new size arrives as any size change does:** one `SizeChanged`, and then the update's `width`, `height`,
    `pixel_width` and `pixel_height` (`docs/window-design.md` §8).
  - **On Cocoa** the window keeps its top-left corner. A window in macOS's own full screen, or on its way in or out of it,
    is not resized; the resolution is kept all the same. The GLFW backend does not resize: the Vulkan path is compile-only.
  - **Since CK-312 what the request does depends on the window mode** (below): in windowed mode it resizes the window, in
    windowed fullscreen it changes nothing that is seen, and in fullscreen it changes the drawable and not the window.
  - **Headless,** the call is checked, clamped, kept and counted like the other window calls, and nothing is resized.
- **`settings.reset("graphics")`** removes the graphics keys, seven since CK-344, and puts back the configuration's
  values, or the defaults.
  - It first asks the window for the size used for the resolution then in force (the configuration's, or 1280 by 800), by
    the same request. It writes no pair.
  - **Since CK-312** it then asks for the mode then in force (the configuration's, or windowed), and **since CK-313** it
    gives the presenter the frame-rate limit then in force. **Since CK-344** it gives it the vsync value then in force
    too.
  - Without an open resizable window it is a Lua error, and nothing is reset.
- **The UI scale limit acts at once** (`crates/render-2d/src/bridge/scene_bridge.rs`, `set_ui_scale_limit`). A set or a reset of
  `[ui] scale` gives the scene bridge the new limit, and the scale in use is the lower of the limit and what the drawable
  allows (§3.3).
  - **When the scale in use changes,** the bridge sets its metrics again, with the same points and pixels and the new scale,
    and drops the hit regions that were laid out at the old scale. The update route is woken though no size changed.
  - **The next update** gives the script `width` and `height` in its units at the new scale, for the same `pixel_width` and
    `pixel_height`, and the game's script lays out again as it does after a resize.
  - **A gesture under way ends.** The first input tick at the new scale is marked as a focus loss is (§3.5): a UI capture
    gets `cancel` and a map drag ends. That tick's pointer events reach nobody.
  - **Until the UI has published hit regions at the new scale,** pointer events reach nobody: not the old layout, and not
    the map.
  - **A limit the drawable cannot reach changes nothing that is seen:** the metrics and the hit regions stay as they are.
- **Tests,** none with the GPU: `apps/codekarl/src/settings.rs` and `window_api.rs` (the calls, the clamps, the file, headless),
  `config.rs` (the keys in both files), `crates/window/tests/window/` (the request through the loop), `crates/render-2d` and
  `ui_link/input_tick_tests.rs` (the live limit), and one case with a real window in `crates/window-cocoa/tests/resize/`.

**Since CK-313: the frame-rate limit.** One key and its set, which limit how often a frame is drawn. The owner asked for it
("we also need, graphics options for fps, another unimplemented engine feature"), chose "Typed limit", and settled the range:
"30 to 240 is fine, but dont test the higher framerates on my lower screen, we shouldnt test these more than at 30 and 60"
(`owner-direction-settings-designer-r3.md` to `-r5.md`). The spec is `runtime-m55/ck313-spec.md` (sha256 `8d228f80…`).

- **`[frame] fps_limit`** is a whole number from 30 to 240, or the text `"none"`; without it, `"none"`. The configuration
  file refuses anything else, a fraction such as `60.0` included. The settings file names and ignores it.
- **`settings.set("frame.fps_limit", value)`** takes a whole number from 30 to 240, or `"none"`. Anything else is a Lua
  error that names the setting and the range, and nothing changes. An accepted set is written like any set: a kept
  `"none"` is written as `fps_limit = "none"`.
- **`settings.graphics().fps_limit`** is the limit in force. It is absent while there is none.
- **What the limit does.** With a limit of N, the Metal presenter's render thread starts no frame sooner than one N-th of a
  second after it started the frame before. A frame wanted sooner waits until then and is drawn once.
  - **No frame is added.** Nothing is drawn that nothing wanted, and wants coalesce as before.
  - **With `"none"`** a wanted frame may always start at once, as before CK-313.
  - **Only drawing is limited.** `[frame] updates_per_second` and `max_delta_seconds` are as they were: the script's
    updates, the input and the game's clock keep their rates.
  - **A stop and pending texture work do not wait** for the interval's end. The frame stays wanted meanwhile.
  - **Since CK-334** the presenter can be asked to want a frame at every display refresh, for the debug layer's frame
    rate (`docs/scene-design.md` §9). The limit decides for those frames as for any wanted frame. Since CK-335 the
    debug layer asks for it while its line shows the frame rate (§3.24). While it is off no frame is added, as above.
- **The limit is one decision** (`crates/gpu-metal/src/frame_limit.rs`, `decide`): given when the last frame started, the
  time now and the limit, a frame may start now, or at a stated time. The interval is a whole number of nanoseconds,
  rounded down. The render thread reads the clock, asks, and waits until the stated time on the signal it already waits
  on (`presenter.rs`, `hold_for_limit`), so a newly set limit decides at once.
- **A set acts at once, from the next frame.** `settings.set` and `settings.reset("graphics")` give the limit to
  `WakeRelay::set_frame_limit` in `ck-render-2d`, which keeps it and gives it to the presenter's setter
  (`MetalPresenter::frame_limit_setter`). A presenter connected later starts with the limit kept, and the application
  gives the relay the configured limit before any presenter exists (`apps/codekarl/src/lib.rs`).
  - **Deliveries are ordered:** one thread delivers at a time and reads the limit again until it is current, so the
    presenter always ends with the latest limit.
- **On Metal only.** The Vulkan path connects no setter and limits nothing: it is compile-only.
- **Tests,** with no window and no GPU. Every limit that is run is 30 or 60, as the owner asked: `frame_limit.rs` (the
  decision with given times and no sleep), `presenter.rs` (the limit kept in the slot the render thread reads),
  `crates/render-2d/src/tests/resident.rs` (the relay's delivery and its order), `config.rs` (the key in both files; 29,
  241, a fraction and another text refused; the update rate and the largest delta unchanged) and `settings.rs` (the set,
  the file and the reset).

**Since CK-344: vsync.** One key and its set, which say whether a frame's showing waits for the display's refresh. The owner
asked for it once the debug line worked (CK-343, §3.24) and read 120 with no limit set: "one thing is that it start at 120
even without a limit. so im thinking that vsync is being forced on. this needs to be a setting in the graphics that we can
turn off optionally" (`owner-direction-vsync-manager-r1.md`, sha256 `f70c865b…`). The spec is `runtime-m55/ck344-spec.md`
(sha256 `37e21e16…`). That it is on by default, the key's name, and the row's label, choices and place are ck-manager's:
the spec marks them as defaults the owner may change.

- **`[frame] vsync`** is `true` or `false`; without it, `true`. The configuration file refuses anything else, `1`, `0.0`
  and `"off"` included, and names the key. The settings file names and ignores it.
- **`settings.set("frame.vsync", value)`** takes `true` or `false`. Anything else is a Lua error that names the setting,
  and nothing changes. An accepted set is written like any set, as `vsync = true` or `vsync = false`, in the one `[frame]`
  table it shares with the limit's key.
- **`settings.graphics().vsync`** is the value in force. It is always there.
- **What it does.** Before CK-344 the Metal presenter never set its layer's `displaySyncEnabled`, which is on unless it
  is set: every present waited for the display's refresh. So on the owner's 120 Hz display the debug line read 120 with
  no limit. Since CK-344 the presenter sets that property to the value in force.
  - **With vsync on** nothing changed.
  - **With vsync off** a frame's showing does not wait for the refresh. No frame is added: one is still drawn only when
    one is wanted.
  - **While the debug layer asks for a frame at every refresh** (§3.24) and vsync is off, the display no longer paces
    those frames. They come as fast as the work and the frame-rate limit allow.
  - **The frame-rate limit still decides** when a frame may start, with vsync on or off.
- **A set acts at once.** `settings.set` and `settings.reset("graphics")` give the value to `WakeRelay::set_vsync` in
  `ck-render-2d`, which keeps it and gives it to the presenter's setter (`MetalPresenter::vsync_setter`), in order, as it
  does the limit. The presenter's render thread sets the layer's property itself, before it takes its next frame
  (`crates/gpu-metal/src/presenter.rs`, `apply_display_sync`; `docs/scene-design.md` §9).
  - **At start** the settings give the relay the value in force, the configuration's or the settings file's, before
    the script can open a window (`settings.rs`, `Runtime::new_live`). A presenter started later starts with the value
    kept, and sets the layer before its first frame.
- **On Metal only.** The Vulkan path connects no setter and ignores the key: it is compile-only. A headless run keeps
  and writes the value, and no presenter takes it.
- **Not seen yet.** No test measures a rate. That the debug line reads above the display's rate with vsync off, that
  the limit still holds there, and that the choice is kept over a restart are the owner's checks by hand (the
  checklist's items `vsync-off`, `vsync-limit` and `vsync-keep`), not yet marked on 2026-11-16.
- **Tests:** `config.rs` (the key in both files; the default; `1`, `'off'` and `0.0` refused); `settings.rs` (a saved
  `false` reaches the relay at start; the set, the errors, one `[frame]` table with both keys, the reset);
  `crates/render-2d/src/tests/resident.rs` (the relay keeps the value and gives it to a setter connected then or later);
  `ui_link/settings_graphics_tests.rs` (the row, §3.18); and one case with a real window in
  `crates/gpu-metal/tests/presenter_scene/cases.rs`, which reads the layer's property back after the start and after
  each set (`docs/scene-design.md` §9).

**Since CK-312: window modes.** One key and its set. The owner asked for three modes ("then seperately will be the window
mode buttons 'windowed', 'windowed fullscreen', and 'fullscreen'. we will have to implement these"). For a fullscreen
resolution of another shape than the screen the owner chose "Keep shape, bars": the question and the option's words are
ck-manager's (`owner-direction-settings-designer-r3.md` and `-r4.md`; `owner-direction-game-menu-manager-r9.md`, question 1).
The spec is `runtime-m55/ck312-spec-r3.md` (sha256 `b37e2b62…`). What the window does in each mode is in
`docs/window-design.md` §8.

- **`[window] mode`** is `"windowed"`, `"windowed_fullscreen"` or `"fullscreen"`; without it, `"windowed"`. The
  configuration file refuses another value, and the settings file names and ignores it.
- **`settings.set("window.mode", value)`** takes one of the three. Another value is a Lua error that names it, with no
  request and no write. An accepted one is asked of the main thread through the window's request slot, kept, and written
  like any set. It never waits.
  - Without an open resizable window it is a Lua error, and nothing is kept or written.
  - **Headless,** it takes the same path as the resize: checked, kept and counted.
- **`settings.graphics().mode`** is the mode in force.
- **A change of mode writes the mode and never the resolution.** `[window] width` and `height` stay as they were, and each
  mode works out its drawable from that pair (`WindowMode::layout`, `crates/window/src/mode.rs`):

  | Mode | The window | The drawable, in pixels |
  |---|---|---|
  | windowed | titled, at the size used | the resolution kept, lowered to the screen's visible size |
  | windowed fullscreen | no title bar, covering the whole screen | the screen's own pixels, each lowered to 16,384 |
  | fullscreen | no title bar, covering the whole screen | the resolution kept, lowered to the screen's own pixels |

- **`settings.resize` in each mode** (`ResizeSession::resize`, with the mode in force):
  - **windowed:** as before CK-312;
  - **fullscreen:** the screen that limits the pair is the whole screen. The resolution kept is written, the pair
    returned is the drawable's new size, and the window does not change size;
  - **windowed fullscreen:** the resolution is kept and written, and nothing that is seen changes. The pair returned is
    the one windowed mode would use, not the drawable's. The graphics tab's fields are inactive there (§3.18), so the
    shipped UI makes no such call.
- **The settings read** gives the resolution kept in every mode: never the screen's size and never a drawable's.
- **At start** `main.lua` opens its window and then, when the mode in force is not windowed, calls
  `settings.set("window.mode", …)` with it. The window is made as a windowed one, and the main loop applies the mode
  once the presenter has started.
- **Disclosed:** the settings calls work out their pairs from the main screen as it was read at start, while the Cocoa
  backend reads the window's own screen again at each change of mode. With the window on another screen of another
  size, the pair a call returns can differ from the drawable, which the next update reports.
- **Tests,** none with a real window: `crates/window/src/mode.rs` (the geometry), `crates/window/tests/window/` (the slot,
  a mode asked with the open, and the bars' report through a fake backend), `settings.rs` (the call, the file, the reset,
  and screens below 1280 by 800 and above 16,384), `config.rs` (the key in both files), and `ui_link.rs` and `map_app.rs`
  (the pointer on the bars, §3.5).

**Since CK-325: the requests reach the window.** A fault fixed, with no new call. The owner, running the game on
2026-11-15: "im changing around between fullscree, windowed, and windowed fullscreen in the settings page, and its not
doing anything", and, asked whether the lit button moved, "Highlight moves"
(`owner-direction-window-modes-dead-manager-r1.md`). The spec is `runtime-m55/ck325-spec.md` (sha256 `7fbde15e…`).

- **The cause.** Every windowed run of the application gives the window loop a wrapper, `Lazy`
  (`apps/codekarl/src/windowed.rs`), which makes the real backend when the window is created and passes the loop's calls
  on to it. Four calls it did not pass on: `set_mode`, `resize_window`, `resize_window_pixels` and `set_text_input`. The
  backend interface gives each a default body, so the loop's call ended in the wrapper and did nothing.
- **What that did in the game,** until CK-325. The settings calls checked, kept, wrote and returned as this section
  says, and the window got nothing:
  - a mode chosen on the graphics tab lit its button and left the window as it was. The owner saw this. A mode kept
    for the start was not applied either: read in the code, not seen;
  - an applied resolution, and the graphics tab's "defaults", resized nothing. Read in the code, not seen;
  - text input was never turned on at the Cocoa window, so no field got a typed entry (§3.19). Read in the code, not
    seen.
- **Now the wrapper passes on every call of the interface,** all twelve, each with its arguments unchanged. One made
  before the backend exists does nothing, and the loop makes none of these four before it has created the window.
- **So the change of mode and the resize by a script first acted on the game's window with CK-325.** No automated test
  switches a real window's mode (`docs/window-design.md` §8): the switch is still the owner's to check by hand.
- **The test,** with no window, is in `apps/codekarl/src/windowed/tests.rs`: a recording backend inside the wrapper gets
  a mode, a resize in points, a resize with exact pixels, and text input on and off, in that order and unchanged.

**Since CK-309: the player's key bindings, and key capture.** A script can change the keys of the player's actions while the
game runs, and can ask for the next key the player presses. It is the engine's side of key rebinding. **Since CK-310 the
settings window's input tab uses it** (§3.18), and is its one shipped caller: it calls `settings.bindings`, `set_bindings`,
`capture_key` (through `typing.capture`), `cancel_capture` (through `typing.cancel_capture` since CK-321) and
`settings.reset("bindings")`. For
the menu key the owner chose "Fixed": it cannot be changed. The records are `owner-direction-keys-designer-r1.md` and `-r2.md`,
and the spec is `runtime-m55/ck309-spec-r2.md` (sha256 `e85d479f…`).

- **The player's actions** are the ones that can be rebound, in a run that has them, and `close`. CK-309 made sixteen so:
  `time_pause`, `time_speed_1` to `time_speed_5`, `time_faster`, `time_slower`, `game_quicksave`, `game_quickload`,
  `map_pan_left`, `map_pan_right`, `map_pan_up`, `map_pan_down`, `map_zoom_in` and `map_zoom_out` (`REBINDABLE_ACTIONS`,
  `apps/codekarl/src/config.rs`). **Since CK-326 there are seventeen:** `window_fullscreen`, the fullscreen key (below),
  is in that list after `game_quickload`. **Since CK-335 there are eighteen:** `debug_layer`, the debug layer's key
  (§3.24), is the last of the list. **Since CK-674 there are nineteen:** `game_find`, the find key, is in that list after
  `game_quickload`. Any other action, the demo's included, is not listed, set or reset by these
  calls and keeps the configuration's keys.
- **`close` is fixed.** Its keys are the configuration file's, or Escape. No call and no entry of the settings file changes
  them.
- **`[input.bindings]` in `settings.toml`** holds an entry for an action the player changed: a list of at most two bindings in
  the configuration's grammar. An empty list unbinds the action.
  - **The keys in force** of a player's action are the settings file's entry, else the configuration file's, else the
    built-in default.
  - **A bad entry is named and ignored,** like the file's other entries: one for `close`, for an action that is not a
    player's or that this run does not have, one that is not a list of strings, one with more than two bindings, and one
    the binding rules refuse. The other entries apply.
- **`settings.bindings()`** now returns one table for `close` and for each rebindable action the run has:
  `{name, bindings, default, fixed}`.
  - `bindings` is every key in force, in order. A configuration file can give an action more than two.
  - `default` is what the action has with no settings-file entry, and `fixed` is `true` for `close` only.
- **`settings.set_bindings(changes)`** sets the keys of one or more actions at once. `changes` is one table from an action's
  name to its whole new list: none, one or two binding strings.
  - **It is checked whole first.** An empty table, an action that cannot be rebound in this run, an action whose keys in
    force number more than two, a list that is too long or holds something that is not a string, and a binding the rules
    refuse are each a Lua error that names it, and nothing changes.
  - **The new set is in force when the call returns:** `settings.bindings()` then shows all of it.
  - **It reaches the keys as one replacement.** The whole set goes to the main thread through the window's request slot,
    and the loop gives it to the mapper in one step (`docs/scene-design.md` §10.1). No input tick sees some of the actions
    changed and others not.
  - **It is written in one write.** An action whose new list equals its default has its entry taken out of the file. A
    write that fails gives one `warn` record in `config`, and the change still holds for the run.
- **`settings.reset("bindings")`** removes every `[input.bindings]` entry, in one write, and puts back the configuration's
  keys, or the defaults. `"defaults"` is accepted as the same name.
- **`settings.capture_key(id)`** asks for the next key press. `id` is a string of 1 to 64 bytes, which comes back with the
  result. **`settings.cancel_capture()`** cancels a capture that waits. Both write the request slot and never wait.
  - One capture waits at a time. A new one replaces it, and the old one ends as cancelled.
  - **A cancel ends the request that waits, never the hold on a key** (CK-321). A request that still waits for its key
    ends with its one `cancelled` result, and one that already has its result gets no second one. A captured key that is
    still down stays swallowed until it is let go, whether this request captured it or an earlier one did
    (`docs/scene-design.md` §10.1). Before CK-321 a cancel let go of that key, and its next repeat could fire the action
    bound to it.
  - **What is captured** is the first key-down of a key that was up and is not a modifier. Escape and Backspace are captured
    like any other key, so an Escape pressed while a capture waits closes nothing. `docs/scene-design.md` §10.1 says what a
    capture swallows.
  - **The result comes in an update,** once, as the field `capture`: `{id, kind = "binding", value = "Shift+F5"}`, or
    `{id, kind = "cancelled", value = reason}` with the reason `"replaced"`, `"requested"` or `"focus"`. An update with no
    result has no `capture` field.
  - **Disclosed:** one result waits at a time, so a later result replaces one that no update has carried yet.
  - **Arming a capture turns text input off** (§3.19). It stays off while the capture waits and while the captured key is
    still held. **Since CK-321 a call for on made in that time is kept,** and applied when the key is let go (§3.19).
- **A script arms a capture through `typing.capture(id, settings.capture_key)`** (§3.19), so that a widget that is editing is
  applied first and none starts while the capture waits.
- **Tests,** with no window and no GPU: `crates/input/src/tests.rs` (the capture and the replacement in the mapper),
  `crates/window/tests/window/` (the slot and the loop, with a fake backend), `apps/codekarl/src/settings.rs` and `config.rs`
  (the calls and the file), and `ui_link/typing_tests.rs` and `numberfield_tests.rs` (capture against an editing widget).
  CK-321 added to the first two: a cancel with the captured key still held, also after a second capture was armed, a
  cancel before any key, and a resync that lifts the key; and a withheld call for text input applied once the key is let
  go, or dropped by a call for off.

**Since CK-326: a key for fullscreen.** The owner asked for a key that switches fullscreen now, with no menu bar: "ok just
use F11, we will deal with the fullscreen shortcut when i implement a menubar"
(`owner-direction-window-modes-dead-manager-r1.md`). The owner chose the key. The rest is ck-manager's, as plain defaults
that the owner may change. The spec is `runtime-m55/ck326-spec.md` (sha256 `2903c179…`).

- **The action** is `window_fullscreen`, bound to `F11` by default in a run with a scenario (`GAME_BINDINGS`,
  `apps/codekarl/src/config.rs`). It is one of the player's actions (above): `settings.bindings()` lists it,
  `settings.set_bindings` and an `[input.bindings]` entry change or empty it, and `settings.reset("bindings")` puts F11
  back. The input tab shows it (§3.18).
- **One module,** `scripts/ui/lib/fullscreen_key.lua`, acts on it. `main.lua` calls `fullscreen_key.update(update)` in
  every update, after the typing's and the pointer's dispatch, the settings window's update and the list bars'.
- **A press switches the mode** (`fullscreen_key.next_mode`): from windowed to fullscreen, and from fullscreen or
  windowed fullscreen to windowed.
  - The module reads `settings.graphics().mode` and calls `settings.set("window.mode", …)`, the call the graphics tab's
    buttons make (above). So the mode is asked of the window, kept and written the same way, `settings.graphics().mode`
    reports it at once, and the graphics tab shows it when it is next made.
  - `update` returns the mode it asked for, or nil. In a run without the `settings` table it asks for nothing.
- **It is not a game control.** The simulation and the map do nothing with the action, and `game.control` has no name
  for it. It is the one action the game's UI script reads from an update's `actions`.
- **A press is ignored while something else has the keyboard.** `fullscreen_key.blocked()` says so: the pause menu is
  open, with any window it opened; a widget is being edited (`typing.editing()`); or a key capture waits
  (`typing.capturing()`).
  - **The pause menu's key block does not do this** (§3.15): the action is not on its list, and the script still gets
    it. The module holds the press back.
  - **A press is ignored in an update** when the module is blocked then, when it was blocked at the end of the update
    before, or when a block began since that update: the menu opened (`menu.opens()` moved on) or the keyboard changed
    hands (`typing.changes()` moved on).
  - **Why the last two.** The module runs after the update's typing and pointer events, which can end the block the key
    was pressed under: an Enter that applies a field, a click on the menu's "return". And a block can begin between two
    updates, where no update sees it begin: Escape opens the menu in the close-request callback.
  - **An ignored press is dropped,** not kept for later. A new press acts once an update has ended with nothing blocked
    and nothing changed.
  - **A key that a capture takes** never arrives as an action (above). So F11 pressed for a waiting key slot switches
    nothing.
  - **Disclosed,** read in the code: when a block ends between two updates, as when Escape closes the menu, a press
    that arrives in the next update is dropped too, even one made after the block ended. The module cannot tell it
    from a press made under the block.
- **For the module, two libraries count their changes.** `menu.opens()` is in §3.15. `typing.changes()` returns how many
  times what holds the keyboard has changed, and `typing.capturing()` whether a capture waits (§3.19).
- **Not there:** a menu bar and Command-F. macOS's own full screen (the green button, or Control-Command-F in windowed
  mode) is as it was, and is none of the three modes (`docs/window-design.md` §8).
- **Tests,** with no window; none switches a real window's mode:
  - `apps/codekarl/src/ui_link/fullscreen_tests.rs` runs the shipped module in the UI rig over the real mapper and the
    real settings calls, with a private settings file, and reads the mode asked for from the window's request slot.
    It has eleven tests. Five: the three directions, with the mode written and read at a restart; F11 as the default;
    a rebinding and "defaults"; and the menu, an editing and a capture each blocking. Six on the order of things: a
    block that the press's own update ends, a block that began between two updates, and a capture taking F11.
  - `ui_link/menu_tests.rs` has the input tab's row (§3.18). `config.rs` has the default, a rebinding and an emptying
    in the configuration, and `settings.rs` counts the action among those `settings.bindings()` lists.

**Since CK-335: the debug layer's two settings.** The settings file keeps the debug layer's level and which rate its
line shows, and the layer's key is one more of the player's actions. The layer itself is §3.24. The owner: "we can keep
the setting in the same settings file" (`owner-direction-designer-r2.md` in
`.pipeline/coordination/debug-shell-design/`). The spec is `runtime-m55/ck335-spec-r2.md` (sha256 `12505eb3…`).

- **The keys** are in a table of their own, `[debug]`:

  | Key | Values | Without it |
  |---|---|---|
  | `[debug] level` | the whole number 0 or 1 | 0, which is off |
  | `[debug] rate` | `"frames"` or `"updates"` | `"frames"` |

  - The configuration file takes both. It refuses any other value, a fraction included, and any other key of the
    table, and names it. The settings file takes both too: it names and ignores a bad entry, and the other applies.
- **`settings.debug()`** returns `{level, rate}` in force.
- **`settings.set("debug.level", value)`** takes 0 or 1, and **`settings.set("debug.rate", value)`** takes `"frames"`
  or `"updates"`. Anything else is a Lua error that names the setting and what it takes, and nothing changes. An
  accepted set acts at once and is written like any set.
- **`settings.reset("debug")`** removes the file's two entries and puts back the configuration's values. Those are 0
  and `"frames"` only when the configuration has no `[debug]` of its own. The reset's name is ck-designer-6's.
- **The key's press is a set too.** The application steps `debug.level` itself and writes it, with no script (§3.24).
- **Each set, step and reset also says** whether a frame is to be drawn at every display refresh (§3.24).
- **Since CK-336 the settings window's development tab calls them** (§3.18): it reads `settings.debug()`, sets the
  two settings and resets them. Before CK-336 no shipped script did.
- **The key,** `debug_layer`, is the last of the player's nineteen actions (above).
- **Tests:** in §3.24.

### 3.18 The settings window (accepted, CK-301, CK-310 and CK-308)

CK-427 adds the colours tab after graphics. Each of its general, locations, social and expeditions rows shows the active colour,
a palette picker and a hex field. Choosing an opaque palette entry applies it on release; the field accepts `#rrggbb`, applies
on Enter, Tab or an outside press and cancels on Escape. A press on a palette opener or inside its picker cancels a typed draft
before the picker receives the press. Defaults clears the four overrides, returning to the theme file's colours.

The pause menu's "settings" button opens the **settings window**: a tabbed window above the menu, where a change acts at once
and is written to the settings file (§3.17). It is the second slice of the settings (UI polish item 3). The owner: "i think i
want a tabbed window". Since CK-310 its input tab changes the keys. Since CK-308 it has a graphics tab, to which CK-313 and
CK-312 each added a row. Since CK-326 the input tab has a row for the fullscreen key. Since CK-336 the window has a
development tab, for the debug layer's two settings, and the input tab a row for the debug layer's key.

- **The records** are `owner-direction-settings-designer-r1.md` to `-r4.md` and `owner-direction-settings-manager-r7.md` in
  `.pipeline/coordination/ui-polish-design/`.
  - The owner chose the look "S3: side column" and named the tabs: "i was thinking the tabs would be categories, general,
    graphics, gameplay, input".
  - The owner chose "At once", "Hidden for now" for the gameplay tab, "Show keys now, rebind later", "Over the menu, x + Esc"
    and the order "general, graphics, gameplay, map, input".
  - For a row of buttons wider than its room the owner chose "Wrap, no justify".
  - On a slider's fill, the owner: "i answered that to the designer, its the cream".
  - The look is `mockups/settings-r4.html` (the general tab) and `mockups/settings-r2.html` (the map and input tabs) there,
    and it uses no new art (`settings-provenance-r1.md`). The spec is `runtime-m55/ck301-spec.md` (sha256 `1baf6fd2…`).
  - **For the keys (CK-310)** the records are `owner-direction-keys-designer-r1.md` and `-r2.md` and
    `owner-direction-game-menu-manager-r9.md` and `-r10.md`. The look is K1 of `mockups/keys-r1.html` and the two prompts
    of `mockups/keys-r2.html`, with no new art (`keys-provenance-r1.md`). The spec is `runtime-m55/ck310-spec-r4.md` (sha256
    `03594c5a…`).
  - **For the graphics tab (CK-308, CK-313 and CK-312)** the records are `owner-direction-settings-designer-r1.md` and
    `-r3.md` to `-r5.md`, and `owner-direction-game-menu-manager-r8.md` and `-r9.md`. The look is the graphics picture and
    the windowed fullscreen picture of `mockups/settings-r4.html`. The specs are `runtime-m55/ck308-spec-r2.md` (sha256
    `8f3154d0…`), `ck313-spec.md` (`8d228f80…`) and `ck312-spec-r3.md` (`b37e2b62…`).
  - **For the development tab and the debug layer's row (CK-336)** the records are the debug layer's:
    `owner-direction-designer-r2.md` to `-r4.md` in `.pipeline/coordination/debug-shell-design/` (§3.24). There is no
    mock-up and no new art: the page is built from the pieces of the general and graphics tabs. The spec is
    `runtime-m55/ck336-spec-r2.md` (sha256 `d8fe6ddd…`), slice 4 of the debug layer's design.
- **One module,** `scripts/ui/lib/settings_window.lua`, is the window, its tab column, its tabs and the slider. Since
  CK-310 it is the key slots and the "Key in use" prompt too.
  - `settings_window.open(view)` opens it, or raises it when it is open, and returns the window. There is one at most.
  - `settings_window.close()` closes it, `settings_window.relayout(view)` centres it again, and `settings_window.current()`
    gives a test its parts.
  - **The menu** (`lib/menu.lua`) **opens and closes it:** the "settings" button opens it, `menu.relayout()` passes on a
    change of the view's size, and the menu's `on_close` closes it.
  - **Since CK-310 `main.lua` calls `settings_window.update(update)` in every update,** after the pointer's dispatch. It
    reads the update's key capture result and ends a slot's wait (below). Since CK-308 it also takes the update's
    `pixel_width` and `pixel_height`, for the graphics tab (below). With no settings window open it does nothing else.
    Since CK-336, while the development tab shows, it also reads `settings.debug()` and lights the choices in force
    (below).

Lengths below are in UI pixels.

- **The window** is a library window of kind `window`, titled "Settings", with the close "x". It is not draggable. It is
  centred in the view when it opens and again when the view's size changes.
  - Its content is 168 tall, and 226 wide plus the tab column's width.
  - It is made with `modal = true` (below), so it is above the menu and the backdrop.
  - It is larger than the menu and both are centred, so it covers the menu's buttons while it is open.
- **The tab column** is down the left side: six rows since CK-427, 13 tall, in the order general,
  graphics, map, input, development, colours. The window opens on general.
  - A row is a text button of kind `window`, with its text 3 in and 1 down. Pressing it shows its tab. The chosen row keeps
    the selected look, filled with the kind's `hot`.
  - The column is as wide as the widest tab label plus 12. A row's fill stops 3 short of the column's right edge.
  - **Since CK-336 "development" is counted too, and it is the widest:** 63 against the 46 of "graphics". So the
    column and the window are 17 wider than they were. The window still lies wholly inside the smallest view the game
    has, 320 by 200 (a 1280 by 800 window at UI scale 1), and is centred in it.
  - A 1-pixel line in the kind's `outline` stands at the column's right edge. It stops 6 short of the content's bottom.
  - A tab's content starts 6 right of the column's right edge and is 220 wide. It is one group attached to the window and
    clipped to the window's content. It is destroyed and made again whenever a tab is shown. Since CK-310 a second group
    and a scroll bar go with it, for the input tab's rows.
  - There is no gameplay tab. The graphics tab came with CK-308, the development tab with CK-336, and the colours tab with CK-427 (below).
- **A tab's rows** have their label at the content's left and their control 84 right of it. Every label is cut to its room on
  whole characters, with `..`. The development tab has its own column, so that its labels are whole (below).
- **The slider** is drawn from the theme's white texture: a track 80 wide and 2 tall in `track`, filled from its left to the
  knob in `text` (`#ece3cb`, the owner's "the cream"), and a knob 3 wide and 7 tall in `text`. Its value is written beside
  it, 86 right of the control's left.
  - **A press on it, or a drag,** sets the value from the pointer's place along the track, snapped to the slider's step and
    kept inside its range. The release sets it once more and ends the drag. A `cancel` or a pointer overflow (§3.5) ends the
    drag and sets nothing.
  - **A new value is set at once** with `settings.set` (§3.17), which also writes the file. A move that snaps to the value in
    force makes no call. So a drag across the range makes one call, and one write, for each value it snaps to.
  - **The slider updates itself in place during a drag:** it moves its knob, resizes its fill and rewrites its value's text.
    The tab is not made again, so the widget that holds the pointer's capture lives through the whole drag.
  - **Its hit region** is 84 wide and 7 tall, the knob's height: the track's length and 2 more at each end.
  - **A greyed slider** has its track, fill and knob in `dim`. It takes no press and is not functional (§3.13).
  - **Its place in a row:** in a row whose top is at y, the knob's top is at y + 4 and the track's at y + 7, with the label
    and the value at y + 2, as the mock-up's script draws them (`make_settings_r1.py`, `slider_row`). CK-318 put them
    there: CK-301 had drawn the knob 3 lower and the track 2 lower.
- **Rows of buttons wrap.** `button.flow{x, y, room, items, selected, kind, group, owner, on_choose}` in `lib/button.lua` is
  the shared layout. It makes one text button for each item, left to right from `x`, with 3 between two buttons.
  - A button that would pass `x + room` starts the next line at `x`, 18 lower. The first button of a line never wraps, and a
    row that fits is one line.
  - The item equal to `selected` is drawn selected, and a press on a button calls `on_choose(item)`.
  - It returns the buttons and the height used: 18 for each line, less 3.
  - The settings window's lock row was its one caller. Since CK-308 and CK-312 the graphics tab's scale, list look and mode
    rows call it too. No row that existed before was changed.
- **The general tab** has a "tooltips" heading in `dim` and three rows.
  - **"show delay":** a slider from 0 to 2 s in steps of 0.1 s for `ui.tooltips.delay`, 14 below the heading. Its value reads
    like `0.3 s`. Its label is drawn as the other rows' labels are since CK-318; CK-301 had left it out.
  - **"lock":** three choice buttons, "disabled", "middle mouse" and "timer", for the values `disabled`, `middle_mouse` and
    `timer` of `ui.tooltips.lock`, 20 below the first row. The one in force is drawn selected. Their room is 136 wide and
    they wrap: "timer" is on the second line. A press sets the value, and the tab is made again when the pointer's dispatch
    ends.
  - **"lock timer":** a slider from 0.3 to 3 s in steps of 0.1 s for `ui.tooltips.lock_timer`, 5 below the lock row's last
    line. Unless the lock is "timer" it is greyed, and its label and value are in `dim` too.
  - What a change does to the tooltips is in §3.13 and §3.17.
- **The map tab** has three sliders, 20 apart, each stepping by 1: "pan speed" from 1 to 32 (`map.pan_pixels_per_frame`),
  "zoom speed" from 1 to 60 (`map.zoom_steps_per_second`) and "scroll step" from 1 to 256 (`map.scroll_points_per_step`).
  A value reads as its number, and the scroll step's as `24 points`.
- **"defaults"** is a button at the bottom left of each tab's content. It calls `settings.reset("tooltips")`,
  `settings.reset("map")` or, on the input tab since CK-310, `settings.reset("bindings")`, which resets that tab's settings
  only. On the graphics tab, since CK-308, it calls `settings.reset("graphics")` (below), and on the development
  tab, since CK-336, `settings.reset("debug")`.
  The tab is then made again, when the pointer's dispatch ends, with the values in force. Its row in the tab column
  stays the chosen one (CK-323: after "defaults" on the input tab no row was marked).
- **The graphics tab** (CK-308, with a row each from CK-312, CK-313 and CK-344) has six rows and "defaults". From the
  top: resolution, window mode, UI scale up to, frame rate, vsync, list look. Each row is 20 below the one before, but for
  the scale row, which is 5 below the last line of the mode's buttons.
  - **It reads `settings.graphics()`** (§3.17) each time it is made, and the drawable's size from the updates:
    `settings_window.update` keeps the last `pixel_width` and `pixel_height` it was given, also while the window is
    closed. Before the first update the size counts as 1280 by 800.
  - **"resolution"** is two number fields (§3.21) of five digits, with a range of 0 to 99999: the width's 84 right of
    the label, an `x` in `dim` 4 right of it, and the height's 4 right of that. Five digits take every size the engine
    accepts, up to 16,384.
    - **They show the drawable's size in pixels.** An update that reports another size sets both, unless one of the two
      is being edited: then both keep what they show.
    - **Applying either field** calls `settings.resize` (§3.17) with the number applied and the other field's number.
      Both fields show the pair returned, the size used, at once. The resize call is the one authority on the range: a
      typed 99999 comes back clamped.
    - **Until the new size is reported,** an update that still carries the size from before the apply changes nothing.
      After that the fields follow the updates again, a resize by hand included.
    - **A resize by hand** makes no call and writes nothing: only an applied resolution is kept.
  - **"window mode"** (CK-312) is three choice buttons laid out by `button.flow`, "windowed", "windowed fullscreen" and
    "fullscreen", in a room 136 wide, where they wrap. The one of the mode in force is lit.
    - **A press** calls `settings.set("window.mode", …)` with `windowed`, `windowed_fullscreen` or `fullscreen` (§3.17)
      and lights its button.
    - **Since CK-326 F11 sets the mode too** (§3.17), though never while this window is open: the pause menu is open
      under it. The tab reads the mode again each time it is made.
    - **In windowed fullscreen the resolution's fields are inactive** (§3.21) and the label "resolution" is in `dim`.
      They show the screen's size once an update reports it. In the other two modes they are live.
  - **"UI scale up to"** is three choice buttons, "1", "1.5" and "2", for `[ui] scale`.
    - **A scale the size shown cannot hold is inactive,** the greyed button of §3.15: 1.5 under 1920 by 1200, and 2 under
      2560 by 1600. 1 is never greyed. The owner: "stick with the recommended greyed out values".
    - **The lit button** is the limit in force, or the largest scale the size shown holds when that is lower. With no
      limit set, the limit counts as 2. Showing this sets nothing.
    - **A press** on a live button calls `settings.set("ui.scale", …)`. The limit acts at once (§3.17), and the tab is
      made again when the pointer's dispatch ends.
    - **The drop.** When the pair an applied resolution returns cannot hold the limit in force, the tab sets `[ui] scale`
      to the largest scale that pair holds. The owner: "clamps, the 2 becomes a 1.5 right after the user sets the text
      in the textbox". A larger resolution applied later does not raise it again. Since no limit counts as 2, applying
      a resolution under 2560 by 1600 with none set writes one.
    - **A size that was not applied** (a resize by hand, a change of mode) greys and lights the buttons by the new
      pixels, also in an update whose `width` and `height` did not change, and sets nothing.
  - **"frame rate"** (CK-313) is a number field of three digits with a range of 30 to 240, 84 right of the label;
    `fps` in `dim`, 4 right of the field; and a "none" button, 6 right of that.
    - **With a limit on,** the field shows it, and applying a number calls `settings.set("frame.fps_limit", …)` with
      the number brought into 30 to 240: a typed 20 gives 30.
    - **"none"** calls `settings.set("frame.fps_limit", "none")`, is lit, and greys the field (§3.21), which keeps its
      number. The owner chose "Greyed, keeps number".
    - **A press on the greyed field** sets the limit to the number it shows, puts "none" out and starts the field's
      editing.
    - **The number kept** is the last limit of the run. It is held in the module, not in the file, so a game that starts
      with `"none"` shows 60.
  - **"vsync"** (CK-344) is two choice buttons laid out by `button.flow`, "on" and "off", 84 right of the label. The one
    of the value in force, `settings.graphics().vsync`, is lit.
    - **A press** calls `settings.set("frame.vsync", …)`, with `true` for "on" and `false` for "off" (§3.17), and lights
      its button.
    - **It moved "list look" 20 down.** Read in the code and not seen: the mode's three buttons take three lines, so
      the list look's row is at 136 and its buttons end at 151, while "defaults" is at 150, at the left, close under
      the row's label. The two do not overlap: the row's buttons start 84 from the left, and "defaults" is narrower.
  - **"list look"** is two choice buttons, "cards" and "rows". The one of the look in force is lit.
    - **One module holds the choice,** `scripts/ui/lib/list_look.lua`: `list_look.get()`, `list_look.set(value)`,
      `list_look.refresh()`, and `list_look.subscribe(fn)`, which returns a function that ends the subscription.
    - **`set`** with a look that is not the one in force calls `settings.set("ui.list_look", …)`, tells every
      subscriber, and then calls `game.mark_unsaved()` in a run that has a game (§3.6).
    - **The location panel uses it** (`lib/location.lua`): a panel starts on the look in force, its two look buttons
      call `list_look.set`, and it subscribes. So a look set in either place shows in the other, and an open panel
      draws its pops or buildings in the new look at once.
  - **"defaults"** calls `settings.reset("graphics")` (§3.17) and then `list_look.refresh()`, which reads the look again
    and tells the subscribers when it changed. The tab is made again with the values in force. Its resolution fields
    show the resolution then in force until an update reports a new size.
    - **Since CK-345 a look it changes counts as an unsaved change.** `refresh` returns whether the look changed. When
      it did, "defaults" calls `game.mark_unsaved()` once, in a run that has a game (§3.6). A "defaults" that leaves
      the look as it was makes no call, and the other graphics settings mark nothing, as before.
    - **Until CK-345** it made no call. After a save, "defaults" could put rows back to cards while the game still
      read as saved, and a guarded load then asked nothing. The guide's review found it (GUIDE-1 of
      `docs/guide/20261116t171708z-d86dc82f.md`). ck-manager filed it under the owner's word: "if you think guide-1
      and 2 are worth fixing, then do so" (`owner-direction-guide-full-coverage-manager-r1.md`, sha256 `63ea6307…`).
      The spec is `runtime-m55/ck345-spec.md` (sha256 `e7c1e344…`).
  - **Tab between the fields** (CK-329; §3.22). The tab's fields are the width, the height and the frame rate, in that
    order, and the order goes round. Tab applies the field that edits, as a press elsewhere does, and starts the
    next. Shift+Tab goes the other way.
    - **With "none" lit** the frame rate's field is greyed and passed over: Tab goes between the width and the height,
      and no limit is turned on.
    - **In windowed fullscreen** the two resolution fields are inactive and passed over. With a limit, the frame
      rate's field is the only open one, and Tab leaves it editing with nothing applied. With "none" lit there is
      no open field: Tab starts none and changes nothing.
    - **A width applied by Tab** sets both fields to the pair returned while the height's field already edits. That
      field goes on editing, with its caret and outline, and it is the only one that does.
  - **Until CK-325 the game's window got none of this** (§3.17). A press on a mode's button, and "defaults", changed
    the settings and not the window, and the number fields got no typed entry. The owner saw the mode's press do
    nothing. The rest is read in the code, not seen.
  - **Disclosed:** a UI scale chosen with the settings window open lays the whole UI out again under it.
- **The input tab** (CK-310) shows the keys in force, from `settings.bindings()` (§3.17), and changes them. Before CK-310 it
  was a read-only list of eight rows, with "changing keys comes later" under them.
  - **Groups and rows.** There are three groups, each under its name in `dim`: **time** (pause, speed 1 to speed 5, faster,
    slower), **game** (quicksave, quickload, find, fullscreen, debug layer, menu) and **map** (pan left, pan right, pan up,
    pan down, zoom in, zoom out). A heading and a row are each 15 tall. Only the actions the run has are listed, and a group with none
    of its actions is left out. The menu's row, for `close`, is always there.
    - **"fullscreen"** (CK-326) is the row of `window_fullscreen` (§3.17), with `F11` in its first slot by default. It is
      a row like the others: its slots are set, emptied and reset the same way, and the "Key in use" prompt names it
      "fullscreen".
    - **"debug layer"** (CK-336) is the row of `debug_layer`, the debug layer's key (§3.24). It is after "fullscreen"
      and before the menu's row, with `F3` in its first slot by default. The owner, of the key: "and it should be
      rebindable." (`owner-direction-designer-r4.md` in `.pipeline/coordination/debug-shell-design/`); the row's
      label and place are ck-designer-6's. It is a row like the others: its slots are set, emptied and reset the same
      way, and the "Key in use" prompt names it "debug layer".
      - **Between CK-335 and CK-336** the action had no row. Read in the code: the tab already counted it as the
        owner of its key, and a prompt named it by its raw name, `debug_layer`.
  - **A row** has the action's name, 4 in, and **two key slots:** the first 70 right of the rows' left edge and the second
    3 right of the first. They show the action's first and second keys in force.
  - **A slot** is a cut-3 frame, 13 tall and as wide as `font.layout("press a key")` plus 8, filled `body` and outlined in
    the window kind's `outline`. The key's shown name is centred in it, in `text`. An empty slot shows `-` in `dim`.
  - **The rows scroll.** Their view is the content less a footer 22 tall, so 146 tall, with the scroll bar (§3.16) at the
    content's right edge. The footer has "defaults".
    - **The wheel scrolls them from anywhere over that view** (CK-323): over a name, a gap, a key slot and the menu's
      row alike, from the tab's first showing. Before CK-323 it did so only over the scroll bar until the window was
      placed again, and never over a slot.
    - **The position is kept exact** (CK-346): `page.scroll`, clamped to the rows' range. Only its uses are rounded
      to the pixel grid, with `ui.snap`: the rows' place, and so their hit regions, and what the scroll bar is given.
      So small wheel steps add up in both directions, fractions included, and a change of a key keeps the exact
      position.
      - **Until CK-346** the rounded position was kept, and the next step started from it. With `ui.P` at 2, two
        steps of one point up from 20 left 20, and two down gave 24. The guide's review found it (GUIDE-2 of
        `docs/guide/20261116t171708z-d86dc82f.md`; spec `runtime-m55/ck346-spec.md`, sha256 `2a841ab2…`). CK-266
        mended the same fault in the cards.
  - **Shown names.** `KeyA` reads `A` and `Digit1` reads `1`. The arrows read `Left`, `Right`, `Up` and `Down`. Punctuation
    reads as its character: `Equal` is `=`, `Minus` is `-`, `BracketLeft` is `[`, `BracketRight` is `]`, and likewise the
    semicolon, quote, backslash, comma, period, slash and backquote. Every other key reads as its `[input.bindings]` name,
    such as `Space`, `Escape`, `Enter`, `Tab` and `F5`.
    - Modifiers come before the key, as the binding's string has them: `Control` reads `Ctrl`, `Alt` reads `Option`, `Meta`
      reads `Cmd`, and `Shift` is itself. So `Shift+Equal` reads `Shift+=`.
    - A name too wide for its slot is cut on whole characters, with `..`.
    - **Disclosed:** a name is a physical key position. On a keyboard layout that is not the US one, `A` may not be the
      letter printed on that key.
  - **The menu's row is greyed:** its name and its slots' text are in `dim` and its slots' outlines in `track`. A click or
    a right-click on it does nothing. The owner chose "Fixed" for the menu key.
  - **An action with more than two keys in force** is shown the same way: greyed, its first two keys in its slots, and
    `+N` in `dim` after them for the N more. Only a hand-written configuration can give one (§3.17). Nothing changes it
    here, so no key that is not shown is dropped. This is the spec's own rule, marked a proposal there.
- **The development tab** (CK-336) has the debug layer's two settings (§3.17) and "defaults". The owner asked for
  the page by its name, with "options for 'debug layer level', just off and level 1 for now", and of the rate:
  "perhaps we give the option of which one to choose in the new settings panel" (`owner-direction-designer-r2.md` in
  `.pipeline/coordination/debug-shell-design/`). The label column, the rate row's label, that it is never greyed, and
  the rows' places are ck-designer-6's.
  - **"debug layer level"** is a row with two choices, `off` and `1`, built as the general tab's "lock" row is. The
    lit one is the level in force, and level 0 is `off`. A press on `off` calls `settings.set("debug.level", 0)`,
    and a press on `1` calls it with 1.
  - **"rate shown"** is 20 below it, with the choices `frames` and `updates`. The lit one is the rate in force, and
    a press calls `settings.set("debug.rate", …)` with the choice. The row is the same whatever the level is: it is
    not greyed at `off`.
  - **Both labels are shown whole.** On this tab the controls start right of the wider label plus 6, not at 84.
  - **What is lit is read from the host.** After each press the tab reads `settings.debug()` again and lights what
    is in force, not what was pressed.
  - **The page follows the key.** While the tab shows, `settings_window.update` reads `settings.debug()` in every
    update and lights the choices in force. So a level stepped with F3 (§3.24) shows on the page by the next update,
    with no click. Only the look of the two rows changes: nothing is made again and nothing is set.
  - **"defaults"** calls `settings.reset("debug")`, and the tab is made again with what the reset restored: `off`
    and `frames`, unless the configuration has a `[debug]` of its own.
  - **Not there:** hiding the page (the owner: "we can keep this hidden if we want to later"), per-item choices and
    a level above 1.
- **Setting a key** (CK-310). A click on a slot that is not greyed makes it **wait:** it is filled and outlined in the
  kind's `hot`, it reads `press a key` in the kind's `pressed_text`, and "Escape cancels" shows in `dim` right of
  "defaults".
  - **The click** is the left button's release over the slot. It arms a key capture with
    `typing.capture(id, settings.capture_key)`, under an id from `ui.key("settings_capture")` (§3.17, §3.19).
  - **One slot waits at a time.** A click on another slot abandons the first wait and starts the second.
  - **The wait is abandoned,** and its capture cancelled, by a left press anywhere but on the waiting slot, by a tab
    being shown, and by the settings window closing, as it does when the pause menu closes. A capture result of kind
    `cancelled`, which a loss of focus gives, ends the wait too. The slot is then as it was.
    - **The cancel** is `typing.cancel_capture(settings.cancel_capture)` since CK-321, in both places that make it
      (§3.19). Before that it was `settings.cancel_capture()` alone, which left the typing function's guard set when a
      wait began and ended inside one update.
  - **The capture's result** comes in an update's `capture` field (§3.17), which `settings_window.update` reads:
    - `Escape` cancels: the slot is as it was, and nothing is closed;
    - `Backspace` empties the slot, so Backspace cannot be set as a key;
    - any other key K is set by the next rule.
- **Is the key free?** An action **holds** K when one of its keys in force is exactly K: the same key with the same
  modifiers, so `F5` and `Shift+F5` are two keys (§2.6). The tab compares the binding strings. K's **owners** are the
  other actions that `settings.bindings()` lists and that hold K, in the tab's order. The demo's actions are not listed,
  so a key that only they have is free. The first case that applies decides:
  - **The action already holds K,** in either of its slots: nothing changes. No call is made and no prompt opens.
  - **No owner:** K is set in the slot at once.
  - **An owner cannot be changed:** it is `close`, or an action greyed for its more than two keys, alone or among several
    owners. The prompt names every owner and offers only "cancel". This is the spec's own rule, marked a proposal there.
  - **One owner:** the prompt offers "replace", "clear" and "cancel", and "swap" too when the slot had a key of its own.
  - **Several owners,** which only a configuration can make: the prompt names them all and offers "replace", "clear" and
    "cancel". The owner chose "Name all, no swap".
- **The prompt "Key in use"** (CK-310) is a library window of kind `window` with that title. It is `fixed`, so it has no
  "x", it is not draggable, and it is modal. It is centred in the view, and `settings_window.relayout` centres it again.
  The owner approved the first two prompts below as drawn ("Yes, as drawn") and then added "clear": "it should have a
  fourth button, clear".
  - **It has a backdrop of its own:** one quad over the whole view, tinted with `body` at alpha one half, in a group of
    its own, and a hit region over the whole view under a key from `ui.key("key_prompt_backdrop")`. Its widget does
    nothing with what it takes. The window library keeps that group just under the prompt and above the settings window
    (below). So nothing behind the prompt responds, the settings window included.
  - **Its lines** are in `text`, 15 apart. Below, X is K's shown name, A the row being set, B the owner's row and Y the
    key the slot had.
    - **One owner, the slot was empty:** `X is B's key.`, then `Use it for A instead?`, then `B's slot will be empty.` The
      buttons are "replace", "clear" and "cancel".
    - **One owner, the slot had Y:** `X is B's key.`, then `Use it for A instead?`, then `swap: B gets Y.`, then
      `replace: B's slot will be empty.` The buttons are "swap", "replace", "clear" and "cancel".
    - **One owner that already holds Y:** the lines and buttons of the empty slot, with no "swap". B cannot hold Y twice,
      so a swap could give only what "replace" gives. This is the spec's own rule, marked a proposal there.
    - **Several owners:** `X is B's and C's key.`, or `X is B's, C's and D's key.` for more, then `Use it for A instead?`,
      then `Their slots will be empty.` The buttons are "replace", "clear" and "cancel".
    - **An owner that cannot be changed:** `X is B's key.`, or the line for several, then `It cannot be changed here.`
      The one button is "cancel". `close` is named "the menu", so the line reads `X is the menu's key.`
  - **Its size:** as wide as its widest line plus 10, or as its row of buttons plus 8 when that is more. It is as tall as
    its lines, 15 each, plus 7 and a button's height. The buttons are one row at the bottom right, 3 apart, in the order
    given above.
  - **"replace"** puts K in A's slot and takes K from every owner. **"swap"** puts K in A's slot and Y in K's place in B's
    list. **"clear"** empties A's slot, and the owners keep K. **"cancel"** changes nothing. Each closes the prompt.
- **Every change is one `settings.set_bindings` call** (§3.17), which holds each action it changes with its whole new
  list: the one action for a free key, a "clear" or an emptied slot; A and B for a "replace" or a "swap"; A and every
  owner for a "replace" with several owners. It never holds `close` or a greyed action.
  - **The tab is then made again** from `settings.bindings()`, so it shows what is in force. **The rows keep their
    scroll** (CK-323), cut to the list's new length. "defaults", and showing the tab again from the tab column, start at
    the top.
  - **An emptied slot** leaves the action's other key first in its list: `[F5, Space]` with its F5 slot emptied is
    `[Space]`, shown `Space` and `-`.
  - **Emptying a slot that is already empty changes nothing** (CK-322): no call is made and the tab is as it was. That
    holds for a right-click, for Backspace while the slot waits and for the prompt's "clear".
  - **An action's keys are a list without holes** (CK-322). A key set in the second slot of an action with no keys is
    its first key, and shows in its first slot when the tab is made again. That holds for a free key and for "replace".
  - **Before CK-322,** on the second slot of an action with no keys, emptying ended in a Lua error and a key set there
    was lost.
  - **A refused call,** a Lua error, changes nothing. The tab stays as it was and the error is logged, at `info`.
- **A right-click** on a slot that is not greyed empties it at once, and abandons a wait.
- **Stacking: only the windows the menu opens are above its backdrop.** The window library (`lib/window.lua`) now knows the
  backdrop's group and which windows are modal.
  - `window.new{…, modal = true}` makes a modal window. The menu's window, the settings window and, since CK-300, the
    glossary reader (§3.20) are three. Since CK-310 the "Key in use" prompt is the fourth. Since CK-305 the save/load
    screen and its questions are modal too (§3.23).
  - `window.set_modal_backdrop(group)` names the backdrop's group and `window.clear_modal_backdrop(group)` forgets it. The
    menu calls the first when it opens and the second when it closes.
  - **While a backdrop is named,** the library orders its windows' groups again at every change (a window made, raised or
    closed, an item attached): the windows that are not modal first, in their own order, then the backdrop, then the modal
    windows in their own order. The tooltip overlay stays above them all.
  - **Since CK-310 a modal window can have a layer of its own.** `window.set_modal_overlay(owner, group)` names a group
    that is kept just under the window `owner`, above the modal windows before it in the windows' order.
    `window.clear_modal_overlay(owner, group)` forgets it. Both order the groups again. The prompt's backdrop was the
    first such layer. Since CK-305 the backdrop of a save/load question is one too (§3.23).
  - **So a window made or raised while the menu is open is under the backdrop** and under its hit region: a press, drag,
    scroll or hover over it reaches nothing. The location panel answering a click that was still on its way when Escape
    opened the menu is such a window.
  - `window.top()`, the window Escape closes, is then the top modal window.
  - **Since CK-305 a window can keep itself open against Escape:** `window.new{…, keep_open = fn}`. When that window is
    the top one and `fn()` returns true, `window.close_request` closes nothing for that press and declines. Its "x" and
    `window:close()` do not ask `fn`. The save/load screen is the one caller (§3.23).
  - When the menu closes, every window is ordinary again, in the windows' own order.
  - Only library windows are ordered this way.
- **Leaving.** The "x", or Escape with no tooltip or picker to close first, closes the settings window.
  - **Since CK-310:** while a slot waits, Escape is the captured key and only ends the wait. While the prompt is open,
    Escape closes the prompt alone, which is "cancel", and the next Escape closes the settings window.
  - Closing the settings window, with its "x" or with the menu, closes an open prompt as "cancel" and cancels a capture
    that waits.
  - The menu is as it was: still open, the game still paused, its keys still blocked. Closing the settings window sends no
    control and makes no `game.set_modal` call.
  - A further Escape closes the menu.
  - Closing the menu closes the settings window with it.
- **Not there:** a gameplay tab; tooltips on the window's own controls;
  a mouse button or the wheel as a key; more than two keys for an action; rebinding the demo's actions.
- **Tests,** through the shipped scripts in the UI rig, with no window: forty-five tests in
  `apps/codekarl/src/ui_link/menu_tests.rs`, and eighteen for the graphics tab in `ui_link/settings_graphics_tests.rs`.
  Since CK-336 there are ten more, in `ui_link/settings_development_tests.rs`.
  - **The ten of CK-336** are the development tab's and the "debug layer" row's:
    - the fifth tab, and the window inside the smallest view and centred;
    - `off` and `frames` lit, both labels whole, and every row inside the content;
    - each press, its call and the choice lit;
    - a level and a rate changed from outside, lit after one update with no set made;
    - "defaults" with no `[debug]` in the configuration, and with one;
    - the rig's settings double refusing what the host refuses;
    - the row's place, a capture on its slot, and "debug layer" on both sides of a "Key in use" prompt;
    - the input tab's "defaults" with the extra row;
    - and every hit key that the page and the row make, inside the host's rule.

    CK-336 also changed two older tests' count of tabs and one's widest tab. No test opens a window: seeing the page,
    and the line come and go behind it, is the owner's by hand.
  - **Twelve** cover opening and the window; the general tab's sliders, choices and "defaults"; a slider's drag across
    several updates, on the general and on the map tab; `button.flow`; the map tab; the "x"; closing the menu; and the
    stacking of a window made late and of an older window raised. The two of CK-318 among them cover the "show delay"
    label and the sliders' places on the general and on the map tab.
  - **Thirty-three are the input tab's,** with the settings calls doubled.
    - **Eight are CK-346's:** two steps of a point up from 20, and two down; three half-point steps, with the bar, the
      hit regions and the thumb where the rounded position puts them; equal steps both ways; each end, with nothing
      kept past it; a shorter list; and a change of a key keeping a fractional position. The first seven feed wheel
      events through the real pointer dispatch. CK-346 also made CK-323's wheel test run its last check, which had
      been queued and never run.
    - **Six are CK-322's:** on the second slot of an action with no keys, a right-click, Backspace and "clear" each
      change nothing; a free key becomes the action's first key; and "replace" gives the action the key. A "swap" with a
      filled first slot is as before.
    - **Three are CK-323's:** a wheel event over a name, a slot and the menu's row of a tab just shown; "defaults"
      keeping the tab marked; and a change keeping the scroll, with "defaults" back at the top.
    - **One is CK-321's:** a change of tab while a slot waits lifts the typing function's guard.
    - **One is CK-326's:** the "fullscreen" row is in the game group, after quickload and before the menu's row and the
      map group, with `F11` in its first slot.
  - **Fourteen are CK-310's:** the slots, their names and the greyed menu
    row; a run with no game actions; a slot waiting; "swap", with the prompt blocking the settings window; "replace" with
    several owners in one call; no "swap" when the owner holds the old key; a key the action already holds, and a
    modifier's variant being free; owners that cannot be changed; the lists after a "replace" and a "swap"; Backspace,
    a right-click and the ways a wait is abandoned; "clear" and Escape at the prompt; closing the settings window; and
    closing the menu.
  - **One of the fourteen runs the real calls:** the shipped scripts over a real `Mapper`, the real settings calls and
    a private settings file. A captured key is in force at the mapper and in the file, a "swap" reaches the mapper as
    one whole set with both actions in the file, and "replace", "cancel", Escape and "defaults" follow.
  - **The graphics tab's eighteen:** nine of CK-308 and CK-312 (the tab column and the rows; the mode's buttons and the
    inactive fields; five digits, the clamp and an old size ignored; the height applied with the width shown; a screen
    below the least size; the scale buttons by the pair returned, and by new pixels; the list look, "defaults" and its
    one resize; a look chosen in a run with no game), five of CK-313 (the row's place; a press on the greyed field;
    a typed limit clamped; "none"; "defaults") and four of CK-329, which type Tab and Shift+Tab into the real tab.
    Since CK-345 the list look's test has "defaults" mark a changed look once and a second "defaults" mark nothing,
    and the no-game test presses "defaults" too. One test of the core ties a save, that mark and a guarded load's
    refusal, in that order (`apps/codekarl/src/game/tests/storage.rs`).
    Since CK-344 the first of the nine has the "vsync" row too: its label, "on" lit at first, and a press on "off" that
    calls `settings.set("frame.vsync", false)` and lights "off". The test of the frame rate row's place has the list
    look 40 below it.
    - **With a limit:** from the width to the height to the frame rate and round to the width, each field applied as
      it is left, and Shift+Tab from the height back to the width.
    - **With no limit:** the width, the height and the width again. The greyed field never edits, and nothing writes
      `frame.fps_limit`.
    - **In windowed fullscreen with a limit:** the frame rate's field is left editing by both keys, and neither
      resolution field edits.
    - **In windowed fullscreen with no limit:** both keys leave every field as it was, and nothing is written.

