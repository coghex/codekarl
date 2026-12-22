# UI subsystems: save/load screen and debug layer

Extracted verbatim from [docs/ui-design.md](../ui-design.md) (§3.23 and §3.24) to keep the UI design index compact.

### 3.23 The save/load screen (accepted, CK-305)

The pause menu's "save / load" button opens the **save/load screen**: a window above the menu where the game is saved under a
name, and a save is loaded, saved over or deleted. It is the last of the four save/load parts of UI polish item 3, after the
named saves and the unsaved changes (CK-302 and CK-311), the text field (CK-303) and the starting ticks (CK-304). The owner:
"a list of cards with each card representing a save, clicking on a card will allow for save/delete, with save giving a popup
confirmation to override the save. a seperate new save button as well, and a textbar on top that autofills with a generated
save name."

- **The records** are `owner-direction-save-load-designer-r1.md` and `-r2.md` in `.pipeline/coordination/ui-polish-design/`.
  - The owner chose "load, save, delete" for a chosen card's buttons, and "In the game, paused" for where a load ends.
  - On saves of another version, the owner: "greyed, can delete, but also we should include a filter and sort into the
    list, like all the other lists in the game, and default it to only show the current game version in the filter
    settings."
  - On asking first, the owner: "Delete asks", and "load only asks if the current state is not already saved, i.e. unsaved
    changes exist, then we ask mentioning that unsaved changes will be discarded".
  - The look is `mockups/save-load-r1.html` and `mockups/save-load-r2.html` there, with no new art
    (`save-load-provenance-r1.md`). The spec is `runtime-m55/ck305-spec-r3.md` (sha256 `390499dc…`).
  - **Four of its rules are the spec's own,** marked proposals there: which save "new save" asks about when a name is
    taken, the generated name's limit of 48 characters, a save of unknown build counting as another version, and that
    nothing responds while a load is unanswered.
- **One module,** `scripts/ui/lib/save_screen.lua`, is the screen, its cards and its questions.
  - `save_screen.open(view)` opens it, or raises it when it is open, and returns the window. There is one at most.
  - `save_screen.close()` closes it, `save_screen.relayout(view)` centres it and an open question again, and
    `save_screen.current()` gives a test its parts.
  - `save_screen.set_time(time)` takes the latest `game_time`, for the generated name's date and, since CK-330, for the
    saved word (below). `main.lua` calls it from its `game.on_time` handler.
  - `save_screen.generated_name(id, time)` is the generated name's rule alone (below).
  - **The menu** (`lib/menu.lua`) **opens and closes it,** as it does the settings window: the "save / load" button opens
    it, `menu.relayout()` passes on a change of the view's size, and the menu's `on_close` closes it.

Lengths below are in UI pixels.

- **The window** is a library window of kind `window`, titled "Save / Load", with the close "x": 400 by 300 over all and
  not draggable. It is centred in the view when it opens and again when the view's size changes. It is modal (§3.18), so
  it is above the menu and its backdrop.
- **From the top of its content,** since CK-330: the saved word; the name field and "new save", 12 down; a 1-pixel
  line in the kind's `outline` across the content, 29 down; the cards, from 32 down to the list bar; and the list bar
  (§3.14) in the bottom 19. Until CK-330 there was no word, and the field, the line and the cards were 12 higher.
- **The saved word** (CK-330) is one line of text at the content's top left: "saved" in the theme's new colour
  `saved`, or "unsaved" in `dim`. The owner: "i think there should be some indicater at the top of the save load
  screen that tells the player if the current state of game is saved or not, just a green text 'saved' or grey text
  'unsaved' should suffice." (`owner-direction-hand-check-results-manager-r1.md`; spec `runtime-m55/ck330-spec.md`,
  sha256 `217cf743…`).
  - **`saved` is `#5fb35a`** in `assets/ui/theme.toml`, the value of the theme's `number`. The spec proposed it; the
    owner asked for green.
  - **It shows `unsaved` of the latest `game_time`** (§3.6). `save_screen.set_time` keeps that value whether the
    screen is open or not, and sets the word of an open screen. Before the first `game_time` the word is "saved",
    as a game just started is.
  - **It changes while the screen is open:** to "saved" after a save that succeeds, and to "unsaved" when the
    game's flag is set. A save that fails leaves it.
  - **It can be one `game_time` behind the game.** No load reads it: the guarded load decides (below).
  - **The window is no taller,** so the cards' list is 12 shorter.
- **The name field** is a text field (§3.22), the first in a shipped screen. It is as wide as the content less the "new
  save" button and a gap of 4, and holds up to 48 characters, the most a save's name may have.
  - **It starts with a generated name:** the scenario's id (`game.scenario()`, §3.6) with each `_` as a space, then a
    comma and a space, then the in-game date as `3 Mar 771`. So `ireland_768` on that date gives
    `ireland 768, 3 Mar 771`.
  - **The date** is that of the latest `game_time` the UI was given. Before the first one the name is the scenario's
    part alone.
  - **It is never longer than 48 characters.** The date is kept whole. The scenario's part is cut to what is left, 48
    less the date's length and 2 for the comma and its space, and then loses the spaces at its end. So an id of 48
    characters on 3 Mar 771 gives 37 characters of it, the comma and the date.
  - **It is generated again** each time the screen opens and after every save that succeeds.
  - **An applied name that is empty,** or only spaces, puts the generated name back.
- **"new save"** is a text button at the content's right, level with the field. It saves the game as a new save under the
  field's name, with the spaces at its ends taken off (`game.save(name)`, §3.6). An empty name is replaced by the
  generated one first.
  - **If a save of that exact name can be saved over, it asks instead** (the questions, below). The name is compared
    with the name of every save the game listed, character for character and capitals counting. A save that the list
    bar's filter hides is compared too.
  - **Only a save that fits counts** (`fit` is `"fits"`). With none, a new save is made, and two cards may then show one
    name: the game gives the new save a file of its own (`docs/places-time-design.md` §5.3).
  - **With several, the question is about the one whose file name comes first.** "overwrite" then saves over that file
    and no other.
- **A card** is a cut-3 frame filled `body` and outlined in the kind's `outline`, as wide as the stack's rows (§3.16)
  and 28 tall, with 3 between two cards.
  - **Its first line** is the save's name, 3 in and 2 down, in `text`.
  - **Its second line,** 15 down, is the save's in-game date at the left and the time it was written at the right,
    ending 4 short of the card's right edge, both in `dim`.
  - **The time written** is in the player's local time: `today 14:05`, `yesterday 14:05`, or `3 Mar 2026` for an older
    one.
  - **A save with no date, or no time written,** has that part left empty. Nothing is made up from the file's own times.
  - **A save that cannot load is greyed:** its name is in `dim` and its outline in `track`, and its second line says why
    in the date's place: `made by another version: cannot load` (`fit` is `version`),
    `made with other game data: cannot load` (`content`) or `cannot be read` (`unreadable`).
  - **A click chooses a card,** one at a time, when the pointer's dispatch ends. Its outline turns to the kind's `hot`,
    it grows to 47 tall, and a row of text buttons appears in it, 29 down and 4 in, 3 apart: "load", "save" and
    "delete", or "delete" alone for a save that cannot load. A click on another card moves the choice. A click on the
    chosen card changes nothing.
  - **Nothing is chosen** when the screen opens, after a save or a delete, and once the filter hides the chosen card.
- **The list bar** (§3.14) is under the cards, in the window's kind.
  - **The default order** is newest written first. A save with no time written comes last, and saves written in the
    same second go by file name.
  - **Sorts:** "name" (a to z), "in-game date" (latest first) and "written" (newest first). A save with no value for the
    chosen sort comes last, as in every list.
  - **Filter:** one group, "version", with the values "this version" and "other versions". A save is of this version
    when the game says its build is this one (`this_build` is `"yes"`). One of another build, or of a build that cannot
    be read (`"unknown"`), is of the other versions.
  - **The bar starts with "this version" ticked** (starting ticks, §3.14), so the screen opens showing only this
    version's saves, with the count beside the filter button. "all" shows the others too.
  - The choices start again each time the screen opens. They stay through a save, a delete and a refusal.
- **The questions.** Three actions ask first, each in a small window above the screen.
  - **The window** is a library window of kind `window`, `fixed` (no "x"), not draggable and modal, centred in the view.
    Its lines are in `text`, 15 apart, and its two buttons are at the bottom right, 3 apart: the action, then "cancel".
    Its size follows the "Key in use" prompt's rule (§3.18).
  - **It has a backdrop of its own,** as that prompt has: one quad over the whole view, `body` at alpha one half, and a
    hit region over the whole view under a key from `ui.key("save_ask_backdrop")`, kept just under the question with
    `window.set_modal_overlay`. So nothing behind a question responds, the screen included.
  - **"cancel", and Escape,** close the question and do nothing more. The action's button closes it and then acts.
  - **"save" on a card, and "new save" over a name:** the title is "Overwrite this save?", the lines are
    `"<name>" will be replaced` and `by the game as it is now.`, and the action is "overwrite"
    (`game.save_over(filename)`).
  - **"delete":** the title is "Delete this save?", the lines are `"<name>" will be deleted.` and
    `This cannot be undone.`, and the action is "delete" (`game.delete_save(filename)`).
  - **"load", only when the game has unsaved changes:** the title is "Load this save?", the lines are
    `The game has unsaved changes.` and `They will be discarded.`, and the action is "load"
    (`game.load_save(filename)`).
- **Whether a load asks is the game's to decide** (`docs/places-time-design.md` §5.3). The screen does not decide it.
  Until CK-330 it kept no copy of the unsaved changes and read none from `game_time`. It now keeps the latest
  `unsaved` for its word (above), and reads it for nothing else.
  - **Every press of "load" sends the guarded load,** `game.load_save_guarded(filename)` (§3.6). The screen then waits
    for the answer, which comes to the function it gave `game.on_save_result` when it opened.
  - **Answered with success,** the game is loaded and nothing was asked.
  - **Answered `"unsaved"`,** the question opens for that save. That answer is not a refusal and shows no refusal line.
    The question's "load" sends the plain load, which never asks. "cancel" sends nothing.
  - **Any other refusal,** of either load, shows the refusal line (below).
- **From a press of "load" until its answer, nothing on the screen responds.**
  - The click that sends the load sets a **pointer gate** (below) at once, so a later press of the same update, on the
    name field or on the "x", reaches nothing.
  - A hit region over the whole view, in a group of its own under a key from `ui.key("save_shield")`, takes the pointer
    in the updates after it. It draws nothing.
  - No field is left editing: one that was has its old text put back.
  - Escape closes nothing: the window is made with `keep_open` (§3.18).
  - So a second press of "load", on that card or another, sends nothing. The answer takes all of it away again.
- **The other buttons hold the rest of their update too.** A click on "new save", or on a chosen card's "save" or
  "delete", sets the gate until the pointer's dispatch ends, and acts then (`pointer.defer`), when the cards can be
  drawn again. So a press that follows the click inside one update reaches nothing.
- **After each action.**
  - **A save,** new or over: the saves are listed again (`game.saves()`), nothing is chosen, and the name field gets a
    fresh generated name. In the default order the save just written is the first card.
  - **A delete:** the saves are listed again and nothing is chosen.
  - **A load:** the save/load window closes, and then the pause menu (`menu.close()`), which unblocks the game's keys
    as "return" does (§3.15). The loaded game waits paused, with the reason `load`.
  - **A refusal:** the screen stays, and one line under the name field, 29 down since CK-330, says what failed, in the theme's
    `over_limit` colour: `save failed: <reason>`, `delete failed: <reason>`, `load failed: <reason>` or, when the list
    itself is refused, `cannot list the saves: <reason>`, with no cards. While it shows, the line under the field and
    the cards are 13 lower. It goes at the next press of one of the screen's buttons.
  - The game clears its unsaved changes after a save or a load. The screen does nothing for that: since CK-330 its
    word follows from the `game_time` that comes after.
- **Leaving.** The "x", or Escape with nothing above the screen, closes it. The menu is as it was: still open, the game
  still paused, its keys still blocked. Closing the menu closes the screen with it, and an open question with the
  screen.
- **It remembers nothing** but the latest date and, since CK-330, the latest `unsaved`. Opened again, it has a new
  generated name, nothing chosen, the bar's
  starting tick and the cards at their top.
- **The pointer gate** is new in `lib/pointer.lua`. `pointer.set_gate(fn)` sets it and `pointer.set_gate(nil)` clears it.
  - While one is set, the dispatcher asks `fn(key, event)` for every keyed event, in the packet's order, before the
    event's widget or the widget's owner hears it. True swallows the event. False changes nothing.
  - **Why:** the events of one update have their keys already, from the layout published before any of them was
    handled. A click that changes what the screen should take cannot take back the events that follow it in the same
    packet. The gate holds them back.
  - It does not stop the press observers (`pointer.observe_press`, §3.21) or the hover. There is one gate, and none is
    set unless a caller sets it. The save/load screen is the one caller.
- **A card's widgets above the card.** The card stack (`lib/cards.lua`) sets an item's hit region after the item's
  `draw`, so that region is above the region of any widget the draw made, and would take its presses.
  - A view that `draw` returns may have a `raise_hits()` function. The stack calls it each time it sets the item's
    region, scrolled or not.
  - `button:raise_hit()` is new in `lib/button.lua`. It publishes the button's hit region again, as the last of its
    group, which is the top one.
  - The chosen save card's view raises its buttons that way. So "load", "save" and "delete" take their own presses, and
    a press on the rest of the card still reaches the card.
- **Not there:** thumbnails; autosave; renaming a save; loading a save of another scenario; the main menu.
- **Tests,** through the shipped scripts in the UI rig, with no window: 25 tests in
  `apps/codekarl/src/ui_link/save_screen_tests.rs`.
  - **Most answer the game's save calls with a stand-in,** so that every entry, time and refusal is exact. They cover
    opening above the backdrop, with "x" and Escape back to the menu; the cards, greyed and chosen; the list bar's
    starting tick and its sorts; "new save" and the names; the questions; the guarded load and its answers; the wait
    for a load's answer, with a press on the name field and on the "x" inside the same update; the other buttons
    holding a later press; the refusal line; the generated name and its 48 characters; the empty name; and the resize.
  - **Four run the real simulation core** over a temporary saves directory: a new save, a save over and a delete on
    real files; a load answered with success and with `unsaved`; a save of another build, greyed and deleted; and,
    since CK-330, the saved word.
    - **The word's test** goes through a mark, a new save, a second mark, a save that fails, a guarded load answered
      `unsaved` while the word says so, and a load, after which the reopened screen says "saved". Each step waits for
      the `game_time` that carries the flag before it looks.
    - The layout test has the word at the top and the places 12 lower. `game_api.rs` has the table's eight fields,
      and `apps/codekarl/src/game/tests/storage.rs` what the core publishes (`docs/places-time-design.md` §5.3).
  - **Three are the library pieces':** the gate, `raise_hits` and `keep_open`.

### 3.24 The debug layer (accepted, CK-335)

**The debug layer** is text that the application draws over the whole picture, for the owner while developing and for
players and modders. Its first level is one line at the bottom left that reads the frame rate. It is not a widget, and
no script draws it. The host draws it through the top layer (`docs/scene-design.md` §8.5), so it is above every window,
tooltip and prompt of the UI, and it goes on working while the UI script is busy.

- **The records** are `design-r2.md` (sha256 `51b3ff22…`) and `owner-direction-designer-r1.md` to `-r7.md` in
  `.pipeline/coordination/debug-shell-design/`. The spec is `runtime-m55/ck335-spec-r2.md` (sha256 `12505eb3…`), slice
  3 of that design. Slices 1 and 2 are the engine's parts (`docs/scene-design.md` §8.5 and §9), and slice 4 is the
  settings window's (CK-336, §3.18).
  - **What it is.** The owner: "i want the debug layer to be text drawn over the entire rendered screen, at the highest
    level, so that it is always on top, we can have different levels, at the lowest level, just the fps, as i develop
    more we can add other metrics as well for extra levels of debugging. this would be a tool for me developing, and
    something players/modders could use" (`-r1`).
  - **The key, and where the level is kept.** The owner: "i think the best would be to cycle with the key, as you say,
    we can keep the setting in the same settings file", and "F3 is fine" (`-r2`).
  - **Which rate.** The owner chose the frames shown, with a choice between frames and updates, and drawing at every
    refresh while frames are shown (`-r3`: "1) A, 2) B"; the options' words are ck-designer-6's).
  - **The place, and when the key acts.** The owner: "1) B, 2) A, and it should be rebindable." (`-r4`). The options'
    words are ck-designer-6's. B is "Bottom left, lines growing upward", with the look "the UI's standard font in its
    cream colour, on a dark strip behind each line". A is "F3 acts everywhere, including the pause menu and while
    typing; the one exception is while the input tab waits for a key, where F3 becomes the key being bound."
  - **The number.** The owner chose "Average over the last second, shown as a whole number, changing once a second",
    and drawing on demand while updates are shown (`-r5`: "1) A, 2) A"; the options' words are ck-designer-6's).
  - **The wording and the size.** Of `60 fps` and `60 updates`, and of the text's size, the owner: "1) that works, 2)
    follow the ui scale." (`-r6`).
  - **ck-designer-6's own, not put to the owner:** the reset's name, which runs have the key by default, the strip's
    padding, how the glyph images are made, the average's exact sum, the `--` and the warning.
- **Where it runs.** The layer exists in a windowed run on native Metal that has loaded a font: always with a game,
  and without one when the UI VM's assets hold a font (`apps/codekarl/src/lib.rs`). At start it takes the top layer's
  one writer (`apps/codekarl/src/debug_layer.rs`, `DebugLayer`).
  - **Without those** (a headless run, `glfw-vulkan`, a run with no font) nothing is drawn. The two settings and the
    key still work, and the level is still kept.
  - **Such a run logs one `warn`** in the category `debug`: "debug layer needs a font, resource service and native top
    layer". It comes at start when the level is already above 0, or else the first time the level leaves 0.
  - **Until CK-343 the line read `0 fps` in the game.** The native run wraps its Metal backend in `Reporting`
    (`apps/codekarl/src/native.rs`), which passed on neither the reader of the shown-frame times nor the request to
    draw at every refresh. Each fell to its default in the `Gpu2d` trait: no reader, and nothing done. So the layer got
    no sample, and the game drew on demand whatever the line showed.
    - **The owner's hand check found it** (the checklist's item `debug-f3`, as the spec records). The tests of CK-334
      and CK-335 built the presenter without that wrapper, so none saw it.
    - **CK-343 passes both on** (spec `runtime-m55/ck343-spec.md`, sha256 `88925063…`; `docs/scene-design.md` §9).
      The owner then saw the number: "the fps looks like its working now" (`owner-direction-vsync-manager-r1.md`
      in `.pipeline/coordination/ui-polish-design/`).
- **The level and the rate** are the two `[debug]` settings (§3.17): `level` is 0 (off) or 1, and `rate` is `"frames"`
  or `"updates"`. Since CK-336 the settings window's development tab shows and sets both (§3.18).
- **The key** is the action `debug_layer`, bound to `F3` by default in a run with a scenario (`GAME_BINDINGS`,
  `apps/codekarl/src/config.rs`). A run without a scenario may bind the action in its own `[input.bindings]`.
  - **A press steps the level:** from 0 to 1, and from 1 to 0. The step is a set of `debug.level`: it acts at once and
    is written to the settings file (`settings.rs`, `step_debug_level`). So the line is on, or off, at the next start
    as it was left.
  - **It acts everywhere.** The application reads the press at the input tick (§3.12), from the input as it arrived
    and before the pause menu's block filters it (`ui_link.rs`, `input`). No script is asked. So it acts with the
    pause menu open, while a widget is edited and while the UI script is busy. It is not one of the sixteen blocked
    actions (§3.15).
  - **The one exception is a key capture.** A key that a capture takes never arrives as an action (§3.17), and a tick
    that carries a capture's result steps nothing. So F3 pressed for a waiting key slot becomes that slot's key.
  - **It can be rebound.** It is one of the player's actions (§3.17): an `[input.bindings]` entry of the settings
    file changes it, and `settings.set_bindings` takes it. Since CK-336 the input tab has its row, "debug layer"
    (§3.18).
  - **The step needs the settings.** A run with no `--config` has none (§3.17), so nothing steps there.
- **The line.** With the level at 1 the top layer shows one line, and with it at 0 nothing.
  - **The text** is the number, a space, and then `fps` when the rate is `"frames"` or `updates` when it is
    `"updates"`: `60 fps`, `60 updates`.
  - **The colours.** The text is in the standard font (§2.4), in the loaded theme's `text` colour. Behind it is an
    opaque strip in the theme's `body` colour. Without a theme, or without that colour in it, the text is `#ece3cb`
    and the strip `#15110a`, each on its own. Those are the shipped theme's two values.
  - **The strip** is 15 high: the font's 11-row box with 2 above it and 2 below. It reaches 3 left and 3 right of the
    text. Its left edge is 4 from the window's left edge and its bottom edge 4 from the bottom, which is the UI's
    margin of 8 units (`scripts/ui/main.lua`). These lengths are UI pixels (§3.3).
  - **It follows the UI scale.** In the game's window, which is opened in pixels, a UI pixel is 2 of the top layer's
    units, and the frame build places those at the UI scale as it places the scene's (§3.3). After a resize or a
    change of the scale the line is at the bottom left of the new view by the next input tick.
  - **In a window opened in points** (tests and demos) a unit is a point and a UI pixel is 2 points (§3.3). So the
    strip is 30 points high, the padding and the glyphs are doubled likewise, and the margin is 8 points.
    - **Since CK-341** (spec `runtime-m55/ck341-spec-r2.md`, sha256 `a56ce806…`). Until then the line was half that
      size there, with the margin right: CK-335's review note N1. The game's window was never such a window.
    - **Both placements take the scale from one constant** (`debug_layer.rs`, `UI_PIXEL_UNITS`): the first one, and
      the one after a resize that keeps the text. Nothing changed in a window opened in pixels.
  - **How it is drawn.** The strip is one quad on a 1 by 1 white image, tinted. Each character that has a set pixel
    is one quad on an image made from that glyph's rows (`ResourceService::create_from_pixels`), tinted with the
    text's colour. An image is made the first time its character is needed and is kept for the run. The layer loads
    no file and uses no texture of the UI VM.
  - **It takes no pointer input:** a press or a scroll over the line goes where it would without the line
    (`docs/scene-design.md` §8.5).
- **The number** is an average over the last second, shown as a whole number and worked out once a second.
  - **The samples.** For `"frames"` they are the times at which the display showed a frame (`docs/scene-design.md`
    §9). For `"updates"` they are the times, on the same clock, at which the UI VM accepted a `frame_update`
    (`ui_link.rs`, `post`).
  - **Once a second.** The text is worked out anew at the first input tick a full second after it was last worked
    out. A text that has not changed publishes nothing and wants no frame.
  - **The sum** (`debug_layer.rs`, `rate`). With `n` samples in the last second, none reads 0 and one reads 1.
    Otherwise the number is `n − 1` intervals divided by the time from the first sample to the last, rounded to the
    nearest whole number, and never more than `n + 1`. So a steady 30 a second reads 30 wherever the second's edge
    falls between two samples, and two samples a millisecond apart read 3 and not 1000.
  - **Before the first full second** the number's place shows `--`, as in `-- fps`. That is when the level leaves 0,
    when the rate is changed, and when ticks come again after more than a second without one.
- **Drawing at every refresh.** The application asks for it (`docs/scene-design.md` §9) exactly while the level is 1
  and the rate is `"frames"` (`settings.rs`, `apply_debug`): at start, and at each set, step and reset. Otherwise the
  game draws on demand as before, and with `"updates"` the layer causes a frame only when its text changes.
  - **The frame-rate limit still decides** when a frame may start (§3.17).
  - **Since CK-344, with vsync off** (§3.17) those frames do not wait for the display, so the number can read above
    the display's rate, up to the limit. That is the owner's to see by hand, and is not seen yet.
  - **Read in the code:** the request follows the two settings alone. So a Metal run that has no font draws at every
    refresh at level 1 with `"frames"`, though it shows no line.
  - **At the run's end** the application does not withdraw the request itself. The presenter's stop ends the drawing
    (the submission review's note N2).
- **While the window is not active** (unfocused, minimised or of zero size) the application gets no input tick, so
  the line stays as it was, and the window loop has stopped the extra drawing (`docs/window-design.md` §8). On return
  `--` shows for a second.
- **With the level at 0 for the whole run nothing of this exists:** no image is made, no quad, no publication of the
  top layer and no request.
- **At the run's end** the layer destroys its quads and gives up its images when the window loop has ended, before
  the scene bridge ends (`apps/codekarl/src/windowed.rs`). So the end-of-run resource record holds nothing on its
  account.
- **Disclosed, not designed for:**
  - one second is slow: a single slow frame barely moves the number;
  - with frames shown the game draws more, and uses more power, than with the line off;
  - while the window is unfocused the line shows its last text, which may be out of date;
  - a glyph's image may show the checker for a frame or two the first time it is used;
  - read in the code: while the resource service refuses an image or the top layer a quad, the layer logs a `warn`
    in `debug` at every input tick (the submission review's note N4).
- **Not there:** a level above 1, or any other metric; a Lua call that writes to the layer; the shell. The settings
  window's development page and the input tab's row for the key came with CK-336 (§3.18).
- **Not for tests:** no test of another feature reads the line or its number.
- **Tests,** with no window and no GPU. None sleeps: every time is given.
  - `apps/codekarl/src/debug_layer.rs` has nine, eight of CK-335 and one of CK-341:
    - the average (`shown_rate_uses_interval_average_and_bounds_tight_samples`), the colour parser and a glyph's
      pixels;
    - the line's rectangle with a UI pixel of 2, 3 and 4 screen pixels, on displays of one and of two pixels a point
      (`line_rectangle_uses_the_top_layers_ui_units_across_scales_and_backing_ratios`);
    - since CK-341, a window opened in points: the strip, the padding and every glyph at 2 points a UI pixel when the
      line is first placed, and again after a resize that keeps the text
      (`points_window_keeps_strip_padding_and_glyphs_at_ui_pixel_scale_after_resize`);
    - the strip and the glyphs of `-- fps`, in the theme's colours and in each fallback;
    - a line that publishes only when it changes, reuses its images after a resize and a change of scale, and gives
      them up at the end;
    - `60 updates` from given update times, and nothing at level 0.
  - `ui_link/input_tick_tests.rs` has two. In one a press steps 0 to 1 to 0, with each step written and typed entries
    in the same tick, and a captured F3 steps nothing. In the other a press acts with the pause menu's block on, and a
    run with no layer warns once.
  - `settings.rs` has the calls, their errors, the file, the reset and the request for drawing at every refresh.
    `config.rs` has the keys in both files, the action bound without a game and rebound by the settings file, and the
    counts: 18 actions that can be rebound and a game's 24 bindings.
  - `apps/codekarl/src/native.rs` has one, CK-343's
    (`reporting_forwards_the_inner_shown_times_reader_and_both_draw_refresh_values`). Through `Reporting`, round a
    double, the reader is the inner backend's own, and `set_draw_every_refresh(true)` and then `(false)` both reach it.
  - **No test opens a window or shows the line on a display.** Seeing it is the owner's, by hand: F3 for `-- fps` and
    then the number; 30, 60 and the display's rate with the limit at 30, at 60 and at "none"; the line above a tooltip
    and above the pause menu; F3 in the menu and while typing a save's name; and the line keeping its corner, and its
    size beside the UI's text, after a resize.
    - **The owner saw them on 2026-11-16, after CK-343:** the checklist's nine debug-line items pass, the two rechecks
      of the number among them (`debug-f3b`, `debug-limit2`; read in the checklist's `checks` collection, 15:51Z to
      15:52Z).
    - **Still to see:** a rate above the display's with vsync off (CK-344, §3.17).

