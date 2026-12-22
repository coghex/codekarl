# UI subsystems: typed text, number fields and text fields

Extracted verbatim from [docs/ui-design.md](../ui-design.md) (§3.19, §3.21 and §3.22) to keep the UI design index compact.

### 3.19 Typed text (accepted, CK-314)

A widget can be typed into. What the player types, by the system's keyboard layout and with Shift, Option and dead keys, cannot
be had from key codes or from bound actions. So it has a route of its own: **typed entries**, one ordered list in each update.
It was built for the number field (CK-306, §3.21) and for the save name's text field, which came with CK-303 (§3.22).
Since CK-305 the save/load screen's name field is a shipped field (§3.23), and since CK-308 and CK-313 the graphics tab's
three number fields are too (§3.18): in the game text input is on only while one of them is edited.
**Until CK-325** the call that turns it on stopped short of the Cocoa window in the application, so in the running game
those fields got no typed entry (§3.17; read in the code, not seen).

- **The records.** The owner, in `owner-direction-settings-designer-r3.md` in `.pipeline/coordination/ui-polish-design/`:
  "here the player can input whatever numbers they want". The spec is `runtime-m55/ck314-spec.md` (sha256 `7acea958…`).
- **A typed entry** is a character or an edit command.
  - **A character** is one Unicode scalar value that the system committed for a key. Committed text is made precomposed
    (normal form C) and split into its scalar values, one entry each. So a dead key and a vowel give the one entry `á`.
  - **The six edit commands** are backspace, enter, tab, backtab, left and right. Backtab is Shift+Tab, and came with
    CK-329: until then there were five, and Shift+Tab gave no entry.
  - **Never an entry:** text still being composed; a control character (U+0000 to U+001F, U+007F to U+009F); the system's
    private codes for function and arrow keys (U+F700 to U+F8FF); any other command of the system's; Escape.
  - A held key gives another entry at each repeat the system sends.
- **On and off: `window.set_text_input(on)`,** on the UI VM's `window` table (`apps/codekarl/src/window_api.rs`).
  - It takes exactly one boolean; anything else is a Lua error. It writes the window's request slot and never waits. The
    last call wins.
  - **It returns the call's generation,** an integer: 1 for the first call of a run, and one more at each call.
  - Text input is off when a run starts.
  - **The main thread applies it** when it next reads the slot (`crates/window/src/main_loop.rs`). Applying a call always
    starts from nothing, on or off: text being composed and the entries not yet given to the UI are discarded.
    - **Since CK-309,** while a key capture is active a call for on is applied as off (§3.17).
    - **Since CK-321 that call is kept, not lost.** The loop remembers the latest call for on that it withheld, and
      applies it in its first pass in which no capture is active: text input is turned on, the typed entries start from
      nothing, and the update's `typed_epoch` is that call's generation. A later call for on takes its place, and a call
      for off drops it. The captured key itself never gives a typed entry.
  - **Off,** no key is given to the system's text input and there are no typed entries, as before CK-314.
  - **On or off, every key is still recorded as a physical key.** So the actions, the close request and the pause menu's key
    block (§3.15) are unchanged, and a key typed into a widget is also whatever it is bound to.
- **In the update.** `frame_update` has three more fields (`ui_link.rs`, `update_table`):
  - `typed`: the entries in the order typed. A character is `{kind = "char", text = "á"}`. A command is `{kind = name}`, the
    name being `"backspace"`, `"enter"`, `"tab"`, `"backtab"` (CK-329), `"left"` or `"right"`;
  - `typed_lost`: `true` when entries were dropped at a bound;
  - `typed_epoch`: the generation of the latest `window.set_text_input` call the main thread has applied, and 0 before any.

  The entries wait in the link's stash with the rest of the UI's input (§3.12) and are delivered once, by the next accepted
  update.
- **The bound is 256 entries,** in three places: the Cocoa window's own store, `ck-input`'s ring between two acknowledged
  snapshots (`TYPED_CAPACITY`), and the UI's stash while the UI is busy. The first two hold their entries in fixed storage.
  - At a bound the **later** entries are dropped, the earlier ones keep their order, and `typed_lost` is set. The key
    transitions and the pointer's events drop their oldest instead.
  - What is lost is lost: nothing is typed again.
- **A loss of focus** discards text being composed. The entries already gathered are delivered, and text input stays as it
  was set.
- **What the Cocoa window does** (`crates/window-cocoa/native/window.m`). Its content view is the system's text input client
  (`NSTextInputClient`).
  - With text input on, `keyDown:` records the key as before and then gives the event to the system's interpretation
    (`interpretKeyEvents:`), unless Command or Control is held.
  - Committed text comes back as `insertText:`. The six commands come back as the system's own commands for those keys
    (`deleteBackward:`, `insertNewline:`, `insertTab:`, `insertBacktab:`, `moveLeft:`, `moveRight:`). Any other command is
    passed over, without a beep.
  - **Shift+Tab** (CK-329) is the system's `insertBacktab:`. It is recorded as a kind of its own in the same ordered
    store as the other entries, becomes `TypedEntry::Backtab` (`crates/input/src/lib.rs`) and reaches Lua as
    `{kind = "backtab"}`. The direction is the entry's kind, fixed when the key is pressed: nothing reads Shift
    afterwards, so a Shift let go before the UI takes the entry changes nothing.
  - Text being composed is only remembered as a flag, and is not shown.
- **`glfw-vulkan` gives no typed entries.** The GLFW backend has no typed route: it keeps the backend interface's default,
  which does nothing, and reports no typed event. The call still returns its generation and the update's `typed_epoch` still
  follows it, but a widget there cannot be typed into. The Vulkan path is compile-only (`AGENTS.md`).
- **The library's typing function: `scripts/ui/lib/typing.lua`.** It is the one reader of the typed list, and one widget edits
  at a time.
  - `typing.start(widget)` starts the widget's editing. The widget needs an `on_typed` function, or the call is an error. It
    takes the typing from a widget that was editing. When none was, it turns text input on. A call for the widget that is
    already editing changes nothing.
    - **Since CK-309 it returns `true`,** or `false` when a key capture owns the keyboard: it then starts nothing (below).
  - `typing.stop(widget)` ends the widget's editing when it is the one editing, and turns text input off. Another widget's
    call changes nothing.
  - So text input is on while a widget edits, and stays on through a change from one widget to another.
  - `typing.editing()` returns the widget that is editing, or nil.
  - **Since CK-326** `typing.changes()` returns a count that goes up at each change of what holds the keyboard: an editing
    started, passed to another widget or ended, and a capture armed, cancelled or ended by its result.
    `typing.capturing()` says whether a capture waits. The fullscreen key reads both (§3.17).
  - `typing.dispatch(update)` gives the update's entries to the widget that is editing, in order, as
    `widget:on_typed(entry)`. If the update's `typed_lost` is set and the widget has an `on_typed_lost` function, that is
    called after them. With no widget editing the entries are dropped.
- **Typing before the pointer's events.** `main.lua` calls `typing.dispatch(update)` first of all in its update handler,
  before `pointer.dispatch`.
  - A script cannot know the order of a key and a click inside one update: the typed list and the pointer's events are two
    lists with no common order. So the rule is that an update's typing is handled first, all of it, and then its pointer
    events.
  - Typing and then clicking away, the usual order, comes out right even inside one update: the press finds the widget with
    everything that was typed.
  - **Disclosed:** the other order inside one update, a click on another widget and then a key, gives that key to the first
    widget. Across updates the order is the updates' own.
- **The editing session.** The library keeps a number that changes whenever an editing starts, ends or passes to another
  widget.
  - An update's typing belongs to the session that was under way when its dispatch began.
  - When that session ends part way, for example an Enter that applies a field, the rest of the update's entries and its
    loss notice reach no one. That holds even when the same widget starts editing again at once, as a Tab handler might.
  - **Since CK-329 a Tab that moves to another field is such an end** (§3.22): the entries after the Tab in its update,
    and that update's loss notice, reach neither field. The next update types into the field the Tab started.
- **Which entries count.** The library keeps the generation of its latest `window.set_text_input` call. The typing of an
  update whose `typed_epoch` is older than that is dropped: it was typed under the earlier setting, or before the main thread
  turned text input on.
  - So a stale entry never reaches a widget that started after it was typed.
  - **Disclosed:** a key pressed between a widget's start and the main thread turning text input on is not typed.
- **Key capture** (CK-309, §3.17). `typing.capture(id, request)` arms a capture for a script. `request` is the host's
  `settings.capture_key`. Since CK-310 the settings window's key slots are its callers (§3.18).
  - **It applies and ends the editing first.** A widget that is editing has its `on_apply()` called, if it has one, and its
    editing is then stopped, which turns text input off.
  - It then calls `request(id)`. If that raises, no capture is noted and the error is raised again.
  - **While the capture waits, no widget starts editing:** `typing.start` returns `false`. That ends when an update's
    `capture` field carries the capture's id, which `typing.dispatch` reads.
  - **`typing.cancel_capture(request)`** (CK-321) cancels a capture for a script. `request` is the host's
    `settings.cancel_capture`. It lifts that guard at once, so a widget can start editing in the same update, and then
    calls `request()`. An error of that call is raised again, with the guard already lifted. A `request` that is not a
    function is an error.
    - **Why:** the request slot keeps only the latest capture command. An arm and a cancel written inside one update
      reach the loop as the cancel alone, so no result comes back, and the guard would stay set until another capture
      ended.
    - A result whose id is not the waiting capture's still lifts nothing.
  - **A widget may start while the captured key is still held.** The guard lifts with the result, which comes at the
    key's press. The loop keeps the widget's call for text input until the key is let go (above), and the widget gets
    its typing from then on. Before CK-321 that call was lost: the widget showed editing and got nothing.
  - **`on_apply()` is the editing widget's part of this.** The number field's applies what was typed and tells its caller, as
    Enter does (§3.21). Since CK-303 the text field's does the same (§3.22).
- **Nothing of the typing is a bound action.** No action exists for a digit, a letter or an editing key: a game's bindings
  stayed the 22 they were. Since CK-326's fullscreen key they are 23, and since CK-335's debug layer key 24. Escape
  gives no entry and stays the `close` action
  (§3.5).
- **Not there:** showing text while it is composed; input methods for other scripts; selecting, copy and paste. A field
  that takes letters came with CK-303 (§3.22).
- **Tests,** none with the GPU:
  - `crates/input/src/tests.rs` has the ring: the order, the 257th entry dropped and the loss kept until its snapshot is
    acknowledged, and the reset with its epoch.
  - `crates/window/tests/window/update.rs` and `slot.rs` run the loop with a fake backend: the order in one update and across
    two, text input off, a key's action unchanged with it on, turning it off and on, a loss of focus, and the slot's
    generations.
  - `apps/codekarl/src/input_stash.rs`, `ui_link.rs` and `window_api.rs` have the stash's bound and epoch, the update's three
    fields and the call. `config.rs` has the bindings' count, 23 since CK-326 and 24 since CK-335.
  - `apps/codekarl/src/ui_link/typing_tests.rs` runs the shipped `lib/typing.lua` in the UI rig with small widgets of its own:
    fourteen tests, for the order, text input on and off, stale entries, the rule with the pointer in one update and in
    two, the sessions and, since CK-309, key capture, with its cancel since CK-321.
  - `crates/window-cocoa/tests/typed/mod.rs` has six cases with a real window, in the group `native.window`: a key-down with
    characters, the six commands, a repeat, composition, Escape and a Command chord, and text input off. They post marked
    key-downs and ignore the owner's input like the rest of that group (`docs/scene-design.md` §10.3).

### 3.21 The number field (accepted, CK-306)

A widget of the library that a whole number is typed into: `scripts/ui/lib/numberfield.lua`. It is the first widget that
edits through the typing function (§3.19). The owner asked for typed numbers ("here the player can input whatever numbers
they want, and it will clamp to minimums and maximums") and chose "Enter or leaving it" for when a typed value applies
(`owner-direction-settings-designer-r3.md` and `-r5.md` in `.pipeline/coordination/ui-polish-design/`). The look is the fields
of `mockups/settings-r4.html` there (`settings-provenance-r3.md`: plain shapes). The spec is `runtime-m55/ck306-spec-r3.md`
(sha256 `235c72a2…`).

**Since CK-308 the settings window's graphics tab has the shipped number fields** (§3.18): the resolution's two, and since
CK-313 the frame rate's. CK-313 and CK-312 each gave the field a state: greyed, and inactive (below).

**Since CK-303 the editing itself is shared with the text field** (§3.22). It is in `scripts/ui/lib/fieldedit.lua`, and one
field edits at a time, a number field or a text field. What a number field does is as it was.

Lengths below are in UI pixels.

- **`numberfield.new{x, y, value, least, greatest, on_apply, on_enable, greyed, inactive, digits, kind, group, owner}`**
  makes one.
  - `greyed` and `on_enable` (CK-313) and `inactive` (CK-312) are below. A field is neither greyed nor inactive unless asked.
  - `value`, `least` and `greatest` are whole numbers that are not negative, with `least` not above `greatest`. The field
    starts on `value` brought into that range.
  - `digits` is how many digits it holds, 4 unless given. A `greatest` with more digits than that is an error.
  - `on_apply(number)` is the caller's function. It is told when an applied number differs from the one before.
  - `kind` is `window` unless given. With a `group` the field's quads and hit region are in it, at a place local to it.
- **The look:** a cut-3 frame 15 tall and as wide as that many zeros plus 8, filled `body` and outlined in the kind's
  `outline`. The number is right-aligned in `text`: it ends 4 short of the right edge, 2 down.
- **Editing.** A left press on the field starts it: the outline turns to the kind's `hot`, and a caret 1 wide and 11 tall, in
  `text`, stands just right of the number.
  - The number is kept. A digit is added at its end, and Backspace takes its last digit away.
  - A digit typed into a full field does nothing, and so does Backspace in an empty one.
  - **One field edits at a time.** A press on another field applies the first and starts the second, and text input stays
    on through the change.
- **The typing** comes only from the typing function: the field calls `typing.start` when its editing begins and
  `typing.stop` when it ends, and its `on_typed` gets the entries.
  - A character `0` to `9` is a digit, from the digit row or the number pad alike. `backspace`, `enter`, `tab` and, since
    CK-329, `backtab` are the commands of those names. Every other character, `left` and `right` are passed over.
  - No bound action carries any of it. A key typed into a field is still its key's action (§3.19): the field is meant for
    windows the pause menu opens, where the game's keys are blocked (§3.15).
- **Applying** is Enter, a Tab that moves to another field (below), or a left press anywhere that is not a field, the
  map included. Since CK-303 a text field
  counts as a field here: a press on one applies the number field and starts the text field.
  - The number is brought into the range, the field shows the result, the editing ends, and `on_apply(number)` is called
    once.
  - A field that was emptied puts its old number back. Neither that nor a number that did not change tells the caller.
  - **Since CK-329 Tab moves on:** it applies the field and starts the next open field, and Shift+Tab the one before
    (§3.22). With no other open field both do nothing, and the field goes on editing. Until CK-329 Tab applied the
    field, ended its editing and started no other.
  - **The press still does what it does.** The field hears of it through `pointer.observe_press`, before the press reaches
    its own widget.
  - **The caller's function runs last.** The field's own state, the caret and the typing function are all settled before
    `on_apply` is called. So the caller may close the window, destroy fields or start an editing from inside it.
- **Escape** while a field edits puts the old number back, ends the editing and tells the caller nothing. It goes no
  further: `window.close_request` asks `numberfield.cancel()` first of all, before a tooltip, a picker or a window (§3.5).
  With no field editing, Escape acts as before. Since CK-303 that call cancels the field that edits, of either kind.
- **Closing the window, or destroying the field,** while it edits ends the editing and applies nothing.
- **Typing and the pointer in one update** follow the typing function's rule (§3.19): the update's typing first, then its
  pointer events.
  - A digit and then a click on another field: the first field gets the digit and is applied with it, and the second
    edits.
  - **Disclosed:** a click on another field and then a digit, inside one update, gives the same result: the digit goes to
    the first field.
  - An Enter and then a digit: the Enter applies the field, and the digit reaches no field.
- **Key capture** (CK-309, §3.17). The field has the editor's `on_apply()` method, which `typing.capture` calls: it applies
  what was typed and tells the caller, as Enter does, and leaves no field editing. While a capture waits, a press on a
  field starts nothing.
- **A greyed field** (CK-313) is drawn with its outline in `track` and its number in `dim`. It keeps its number and still
  answers a press.
  - **The press** makes the field live, starts its editing and calls the caller's `on_enable(number)` once, with the
    number it shows. A press that cannot start the editing, because a key capture waits, changes nothing.
  - **The order.** The field is made live when its editing starts, before the apply callback of a field that was editing
    runs. `on_enable` is told last, and only of a field that still exists: that callback may have closed the window.
  - `field:set_greyed(on)` greys the field or makes it live. Greying a field that edits ends the editing, applies
    nothing and shows its number. `field:is_greyed()` reads it.
  - The frame rate's field is the one shipped greyed field (§3.18).
  - Tab and Shift+Tab pass a greyed field over (CK-329, §3.22), so they never call `on_enable`: only a press makes the
    field live.
- **An inactive field** (CK-312) is drawn the same way, has no hit region and answers nothing: it is not functional
  (§3.13). `inactive = true` makes one, and `field:set_inactive(on)` changes it. The resolution's two fields, in windowed
  fullscreen, are the shipped inactive fields (§3.18). Tab and Shift+Tab pass an inactive field over too (CK-329).
- **For scripts:**
  - `field:get()` returns the number last applied, and `field:set(number)` sets it, brought into the range. A field that is
    editing then shows the new number and goes on editing.
  - `field:move(x, y)`, `field:size()`, `field:editing()` and `field:destroy()`.
  - `numberfield.current()` returns the field that is editing, or nil, and `numberfield.cancel()` is Escape's step. Since
    CK-303 both are the shared editing's, so the field returned may be a text field.
- **`pointer.observe_press(fn)`** is new in `lib/pointer.lua`. `fn(event)` is called for each left press of a packet that is
  not an overflow packet, a `down` or a `map_down`, in the packet's order and before the press reaches its widget. It routes
  nothing and cannot stop the press.
- **Not there:** letters and a caret that moves, which the text field has (§3.22); selecting, copy and paste; a sign or a
  decimal point.
- **Tests,** through the shipped scripts in the UI rig, with typed entries and real pointer input and no window: 35 tests in
  `apps/codekarl/src/ui_link/numberfield_tests.rs`. They cover the look, typing, applying by Enter, by a Tab to the next
  field (since CK-329) and by a press
  elsewhere, two fields, the cases of one update and of two, Escape, the pause menu's key block, closing the window, what a
  caller's `on_apply` may do, and key capture. Four are CK-313's, of a press on a greyed field: while another field
  edits, with an apply callback that closes the window or destroys the greyed field, and while a capture waits.

### 3.22 The text field (accepted, CK-303)

A widget of the library that a line of text is typed into: `scripts/ui/lib/textfield.lua`. It is the number field (§3.21)
with any character of the font and a caret that moves. The owner asked for it for the save/load screen: "a textbar on top
that autofills with a generated save name" (`owner-direction-save-load-designer-r1.md` in
`.pipeline/coordination/ui-polish-design/`). Its look and its editing rules are the number field's, with the text
left-aligned as `mockups/save-load-r1.html` there draws it, and it uses no new art. The spec is
`runtime-m55/ck303-spec-r2.md` (sha256 `b066c2cb…`).

**Since CK-305 the save/load screen's name field is the one shipped text field** (§3.23).

Lengths below are in UI pixels.

- **`textfield.new{x, y, width, value, greatest, on_apply, kind, group, owner}`** makes one.
  - `width` is the whole field's and is at least 16. `greatest` is the greatest length in characters, a whole number of
    at least 1. Anything else is an error.
  - `value` is the text it starts with, empty unless given. A value that is not valid UTF-8, is longer than `greatest` or
    has a character the field does not take is an error.
  - `on_apply(text)` is the caller's function. It is told when an applied text differs from the one before.
  - `kind` is `window` unless given. With a `group` the field's quads and hit region are in it, at a place local to it.
- **The look:** the number field's cut-3 frame, 15 tall, filled `body` and outlined in the kind's `outline`. The text is
  left-aligned in `text`, 3 from the left edge and 2 down.
- **Which characters.** A character is one Unicode scalar value. The field takes the space, and every character the
  project font has a glyph of its own for. It takes no control character, and none that the font would draw as its
  replacement glyph. Printable ASCII and the accented vowels `ÁÉÍÓÚáéíóú` are all taken.
- **Everything counts characters, not bytes.** The greatest length, the caret's place and what Backspace takes are
  counted in characters, and the text is kept as a list of them. So the text is valid UTF-8 after every edit, 48 accented
  vowels fit a field of 48, and Backspace takes an accented vowel whole.
- **Editing.** A left press on the field starts it: the outline turns to the kind's `hot`, and a caret 1 wide and 11 tall,
  in `text`, stands at the end of the text.
  - A typed character goes in at the caret. Backspace takes away the character before it. Left and Right move the caret
    one character.
  - A character typed into a full field does nothing. Neither do Left and Backspace at the start, or Right at the end.
  - **Text wider than the field scrolls,** a character at a time, so that the caret stays in view. The text's room is
    the field's width less 7. When characters are taken away, the text moves back to fill the room. A field that is not
    editing shows its text from the start.
  - A press on the field while it edits changes nothing: the caret is not placed with a click.
- **The typing** comes only from the typing function (§3.19), as the number field's does. `on_typed` gets a character, or
  one of the commands `backspace`, `left`, `right`, `enter`, `tab` and, since CK-329, `backtab`, in the order typed.
  - So `a`, backspace, `b` leaves `b`, and `a`, `b`, left, `x` leaves `axb`.
  - A held key acts again at each entry it gives.
- **Applying** is Enter, a Tab that moves to another field (CK-329, below), or a left press anywhere that is not a
  field, the map included. The press still does what
  it does.
  - The field shows its text from the start, the editing ends, and `on_apply(text)` is called once, last of all.
  - A text that did not change tells the caller nothing.
  - **An empty text is the caller's to decide.** It is applied like any other, as `on_apply("")`, and the caller may
    `set` another text.
- **Escape** while the field edits puts the old text back, ends the editing and tells the caller nothing. It goes no
  further (§3.5).
- **Closing the window, or destroying the field,** while it edits ends the editing and applies nothing.
- **Typing with the pointer in one update, and key capture,** follow the number field's rules (§3.21). An update's typing
  is handled first, then its pointer events. Arming a capture applies the field first, and while a capture waits a press
  on the field starts nothing.
- **For scripts:**
  - `field:get()` returns the text last applied or set.
  - `field:set(text)` sets it, with the errors of `new`. A field that is editing then shows it, with the caret at its
    end, and goes on editing.
  - `field:move(x, y)`, `field:size()`, `field:editing()` and `field:destroy()`.
- **The shared editing, `scripts/ui/lib/fieldedit.lua`,** is new with CK-303. It owns which field edits, for both kinds.
  - **One field edits at a time,** a number field or a text field. A press on another field of either kind applies the
    first and starts the second, and the first one's caller is told last. Text input stays on through the change.
  - `fieldedit.begin(field)` starts a field's editing, and does nothing while a key capture waits.
    `fieldedit.apply(field)` applies it. `fieldedit.cancel()` is Escape's step, and `fieldedit.current()` returns the
    field that edits, or nil.
  - `numberfield.cancel()` and `numberfield.current()` now call those two. So `window.close_request` did not change for
    the text field.
  - `fieldedit.end_editing(field, handoff)` ends an editing and tells nobody, and `fieldedit.capture_apply(field)` is
    what a field's `on_apply()` calls for `typing.capture` (§3.19).
  - **A field takes part** by having `field_edit = true` on its class, the fields `is_editing` and `frame`, and the
    methods `commit()`, `revert()`, `show_editing()`, `hide_caret()` and `on_typed(entry)`.
  - **Every transition settles its own state before any caller's code runs,** and the caller's `on_apply` is the last
    thing it does. So that function may close the window, destroy fields or start an editing.
  - The module registers the one `pointer.observe_press` function (§3.21): a left press on a widget that is not a field
    applies the field that edits.
- **Tab and Shift+Tab, since CK-329:** `fieldedit.tab(field, backwards)` is their step. Both kinds of field call it for
  a `tab` entry and, with `backwards` true, for a `backtab` (§3.19). The owner: "ok i approve your recommendation, just
  the tab for the two fields now is fine, or perhaps the optional third fps field on the panel as well. just tab through
  all open text fields." (`owner-direction-hand-check-results-manager-r1.md` in
  `.pipeline/coordination/ui-polish-design/`; spec `runtime-m55/ck329-spec-r3.md`, sha256 `7039c570…`).
  - **The module keeps a list of the live fields.** A field joins it when it is made (`fieldedit.register`) and leaves
    it when it is destroyed (`fieldedit.unregister`).
  - **The open fields** of a Tab are the listed fields made with the editing field's `owner`, that owner not being
    closed, which are neither greyed nor inactive. Fields made with no owner count together. The graphics tab's
    fields have their page as owner, and the save/load screen's field has its window.
  - **Their order** is by `y`, then by `x`, then by when they were made: from the top down, and then from the left.
  - **Tab** settles the editing field as a hand-off, starts the next open field, and then tells the first field's
    caller, last of all. Shift+Tab does the same to the one before. The order goes round, from the last to the first
    and back.
  - **With fewer than two open fields,** or when the editing field is not among them, the step does nothing. Nothing
    is settled, the field goes on editing in the same session, and the rest of its update still reaches it. So on
    the save/load screen, with its one field, Tab does nothing. Until CK-329 it applied the name.
  - **A greyed field is never started,** so its `on_enable` is never called, and an inactive field is never edited.
  - **The typing session changes at the move** (§3.19): the entries after the Tab in that update, and its loss notice,
    reach neither field. Later updates type into the field the Tab started.
  - **No character is typed** for either key. While a key capture waits no field edits, and the capture takes the
    physical Tab key as a key to bind, as before (§3.18).
  - **Disclosed:** the save/load screen does not destroy its name field when it closes, so each opening of the screen
    leaves one more field in the list for the rest of the run. The step passes them over, by their closed owner.
- **Not there:** selecting text, copy and paste; Delete, Home and End; placing the caret with a click; input methods for
  other scripts; a greyed field.
- **Tests,** through the shipped scripts in the UI rig, with typed entries and real pointer input and no window: 37 tests
  in `apps/codekarl/src/ui_link/textfield_tests.rs`. They cover the look and the refused arguments; the characters taken
  and refused; the counts in characters; the caret and the scrolling; the orders inside one update and across two; the
  pointer in the same update; a text field and a number field together; applying, the empty text and Escape; a held
  key; the pause menu's key block; closing the window; what a caller's `on_apply` may do; and key capture.
  Three of the 37 are CK-329's: Tab and Shift+Tab in screen order and round, with the update's later entries and loss
  notice dropped at the move; one open field left editing with its update whole; and a greyed and an inactive field
  passed over.

