# UI subsystems: tooltips and the glossary

Extracted verbatim from [docs/ui-design.md](../ui-design.md) (§3.13 and §3.20) to keep the UI design index compact.

### 3.13 Tooltips and the glossary (accepted, CK-270)

One module, `scripts/ui/lib/tooltip.lua`, shows every tooltip (spec:
`.pipeline/coordination/ui-polish-design/specs/tooltips-t3-core-designer4-r8.md`, sha256 `09832bdf…`). CK-270 is the mechanism. The
glossary's entries came with CK-273, the labels with CK-271, the price breakdown with CK-272, the location tooltip with CK-275,
the bars, the ledger, the location tab and the window title with CK-277, and the pop and building cards and rows with CK-278.
Lengths below are in UI pixels (`ui.P` units each, §3.3) unless they say units.

- **Settings:** `[ui.tooltips]` in the configuration file, every key optional (the owner chose **"Config file now"**). Since CK-298
  the settings file can override each key, and a script can change one while the game runs (§3.17).

  | Key | Values | Default |
  |---|---|---|
  | `delay` | seconds before a tooltip opens: 0 to 2, in steps of 0.1 | 0.3 |
  | `lock` | `"timer"`, `"middle_mouse"` or `"disabled"` | `"timer"` |
  | `lock_timer` | seconds from opening to a timer lock: 0.3 to 3, in steps of 0.1 | 1.0 |

  - A value out of range, off the step or of the wrong type, and an unknown key, are refused at startup. The message names the file,
    `[ui.tooltips]`, the key and what is accepted (`apps/codekarl/src/config.rs`, `parse_tooltips`).
  - The UI VM reads them with `settings.tooltips()`, which returns `{delay, lock, lock_timer}` as they are in force when it is
    called. Since CK-298 the module reads them when it is loaded and again whenever a new target comes under the pointer, not at
    every update, so a change acts from the next tooltip target on.
- **Theme** (`assets/ui/theme.toml`): `[colour]` has `lock = "#f0a830"` (the lock bar), `term = "#92ddea"` (glossary words) and
  `number = "#5fb35a"` (numbers); `[kind.tooltip]` has `title_text = "#c9932e"`. The panel is theme kind `tooltip` with a cut corner
  of 3.
- **Content** is a table: an optional `title` string, then a list of lines.
  - A line is a string, or a list of spans. A span is one of:
    - a string: plain text;
    - `{text = …, term = <glossary key>}`: a **term**, which opens that entry's explanation;
    - `{text = …, class = <name>, args = <table>}`: a **link** to a shared definition;
    - `{text = …, tooltip = <function>}`: a link to one-off content, which the function returns.
  - A table span may add `font = "tiny"`. Everything else is in font `small` (§2.4). A line is as tall as its tallest span's font (9
    or 8).
  - **Colour follows what the text is, not whether it opens anything:**
    - the title is in the kind's `title_text` (dark gold) and is plain: it is never a term, a link or a target;
    - a term is in `term` (light blue);
    - in every other span, plain or link, each **number** is in `number` (green) and the rest in the kind's `text`. A label is
      the exception: its line has no number colour (CK-289, the label kind, below).
    - A number is a run of digits, with single `.` or `,` between digits and a `%` directly after: `412`, `96.5`, `4,210` and `73%`
      whole, and only the `12.5` of `12.5 km²`. So a link is found by hovering it, not by its colour. Since CK-280 the runs come
      from `text.number_runs`, which the panels share (§3.7).
  - A span naming more than one of `term`, `class` and `tooltip`, a font other than `small` or `tiny`, and a line or span of the wrong
    type are Lua errors starting `tooltip:`.
  - **No content:** nil, an empty table without a title, and content whose lines all have no spans (a line with no spans has no height
    and is left out). Nothing opens for it.
- **Shared definitions** (the owner: "one definition called in two different ways"):
  - `tooltip.define(class, function(args) return content end)` defines one class of information. Defining a class twice is an error
    naming it.
  - `tooltip.content(class, args)` returns that content, so a window or a list can show the lines a tooltip shows. An undefined class
    is an error naming it.
  - The game's classes are defined in `scripts/ui/lib/classes.lua` (the location tooltip, below) and, for `price`, in
    `scripts/ui/lib/location.lua`.
- **Targets:**
  - `tooltip.attach(key, source)` gives the widget under hit key `key` a tooltip, and `tooltip.detach(key)` takes it away. A key has
    one source: attaching again replaces it. `tooltip.label(key, words)` gives it a label, a tooltip that never locks (CK-286,
    the label kind, below).
  - `source` is `{class = …, args = …}`, or a `function(x, y)`. The function is given the pointer position in UI units and returns
    the content (nil for none here) and optionally a `part`, a string naming the part of the widget under the pointer. The **target**
    is the key with its part.
  - `tooltip.map_hover(hover, source)` sets the map's hovered place (`main.lua` passes `game.on_hover`'s value, nil for none). It is
    the target only while the pointer is over no UI key.
  - Every term and link of a **locked** tooltip is a target (below).
- **Each update:** `main.lua` calls `tooltip.update(update)` from `frame.on_update`, after `pointer.dispatch`. It reads `dt`, the view
  size and `update.pointer` (`over`, `x`, `y`, `events`). Positions are in UI units throughout, and it converts nothing. The events of
  an overflow packet are ignored, so a lost press closes nothing.
- **Showing:**
  - A tooltip opens **unlocked** when the pointer has rested on one target for `delay`. Another key or another part restarts the
    count. A function source is asked again as the pointer moves, to learn the part.
  - An unlocked tooltip closes as soon as the pointer leaves its target. It has no hit region, so the pointer acts on what is under it.
  - **Size:** the widest line + 6 wide, at least 9; the line heights + 4 tall; text from (3, 2).
  - **Placement,** fixed at opening:
    - for a UI key, its top-left is 6 right of and 12 below the pointer;
    - for the map's place, it is 4 units right of the place (`hover.right`), or 4 units left of it (`hover.left`) when the right side
      does not fit and the left does, centred on `hover.y`;
    - for a term or link, it is at the span's bottom-left, 2 lower.

    It is then moved inside the view and snapped to whole UI pixels.
- **Locking** (the owner's three types: "disabled, middle mouse, and timer"):
  - `timer`: from opening, the lock bar fills evenly over `lock_timer` while the pointer stays on the target. Full is **locked**.
  - `middle_mouse`: no bar while unlocked. A middle `button_down` (§3.5), whatever its key, locks the unlocked tooltip at once.
  - `disabled`: nothing locks and no bar is drawn, so nested tooltips cannot be reached.
  - **The lock bar** is one row, 1 inside the bottom outline (row `height − 2`), from x 1, `round((width − 2) × fill)` long and at
    most `width − 4`, so the cut corner stays outline. It is in theme `lock`, and full on a locked tooltip.
  - **A locked tooltip** stays when the pointer leaves its target. It gets a hit region: one key for its panel, and one for each term
    and link in it. Several tooltips from unrelated targets can be locked at once.
  - **Its hit keys** (CK-279) all satisfy `render.set_hit`'s rule, `[a-z0-9_]{1,48}`, however long the game runs:
    - a panel's key is `tooltip_panel_<n>`, counted up from 1. The module refuses to make another once `n` reaches 2⁵³ − 1, with the
      error `tooltip panel key space exhausted`;
    - a term's or link's key is `tooltip_span_<id>`: one module-wide decimal counter from 0, kept as a string so it stays exact,
      and at most 35 digits, which makes 48 characters. Past that the module refuses with `span hit key space exhausted`. It never
      reuses an id, so two spans never share a key, in one tooltip or across tooltips;
    - a span keeps its key for as long as it is shown, through scrolls and refreshes. The key is retired when its line leaves the
      view, or the span goes or changes what it opens.
- **Nesting:** resting on a term or link of a locked tooltip for `delay` opens its tooltip, which can lock in turn and has targets of
  its own. The code sets no depth limit; three levels are tested.
- **Closing.** Open tooltips form a stack, newest on top. They are drawn in one group, the **overlay**, which is kept above
  every other group (below).
- **The overlay stays on top without a call per update** (CK-285; spec `specs/close-error-manager-r3.md`, sha256 `6b43d08f…`).
  Until CK-285 `tooltip.update` raised the overlay on every update while a tooltip was open. That broke the idle rule (§3.9),
  made every such update publish a frame, and was the call that failed when the window closed (§3.4).
  - **The seam** is three functions in `scripts/ui/lib/ui.lua`:
    - `ui.set_top_group(group)` registers the group that is kept on top;
    - `ui.create_group()` calls `render.create_group()` and then, when a top group is registered, `render.raise_groups({top})`.
      It returns the new group;
    - `ui.raise_groups(groups)` makes one `render.raise_groups` call: the groups in the order given, with any occurrence of the
      top group taken out, then the top group once. With none registered it is exactly `render.raise_groups(groups)`.
  - **Every place that creates or raises a group uses it:** `main.lua` (the ledger bar and the map-mode bar), `lib/window.lua` (a
    window's two groups, and its three raises), `lib/list.lua` and `lib/cards.lua`. No file under `scripts/ui/` but `lib/ui.lua`
    calls `render.create_group` or `render.raise_groups`, and none calls `render.raise_group` or `render.lower_group`.
  - **The tooltip** creates its overlay with `ui.create_group()` at the first tooltip of a run and registers it at once. It stays
    registered for the rest of the run, and `tooltip.update` raises nothing.
  - **So the overlay is the topmost group at the end of every UI callback,** and a frame is published only when a callback has
    returned (§3.4). No frame shows a window above a tooltip, also when the window is opened or raised by a `game_select` or
    `game_time` callback and not by an update.
  - **An update with an open tooltip and nothing to change makes no scene call** and publishes no frame.
  - **The cost:** once a tooltip has been shown in a run, creating a group makes one more `raise_groups` call.
  - **Tests** (`apps/codekarl/src/readout_tests.rs`): the UI rig has a test-only observer of the host calls it makes, which
    sees `raise_groups` (the rig's log does not record it). `ui_group_seam_keeps_the_registered_group_last_and_observes_exact_host_calls`
    and `tooltip_open_is_quiet_and_game_callbacks_restore_the_overlay_in_the_same_call` use it; the real chain checks that ten
    idle updates with a locked tooltip publish no frame.
  - **Escape** closes one: `close_request` in `lib/window.lua` first calls `tooltip.close_top()`, which closes the newest tooltip and
    says whether it closed one. When it did, nothing else happens (§3.5). Since CK-286 it does not count labels (below). When it
    closed none, an open list-bar picker closes next, before any window (CK-295, §3.14).
  - **`tooltip.close_all()`** (CK-295) closes every open tooltip, locked or not, and drops a pending one. The list bar calls it when
    a filter or sort choice changes (§3.14).
  - **A left press** (the owner: "escape should clear one nested tooltip at a time but clicking away should clear them all"):
    - on a tooltip, its panel or one of its terms or links: closes the tooltips opened from it and keeps it and the rest;
    - on a **functional widget**: closes nothing;
    - anywhere else: closes **all** tooltips. That is a `map_down` (§3.5), a window's frame or empty body, a bar's background and any
      widget that is not functional.

    The press then does what it always did: a map press still selects.
  - **A functional widget** is one that would act on that press. `pointer.functional(key)` (`lib/pointer.lua`) is true when the key's
    registered widget has a `functional` method that returns true:

    | Widget | Functional when |
    |---|---|
    | a button (`lib/button.lua`: also tabs, close buttons, the map-mode and ledger buttons) | it has `on_click` and, since CK-297, is not inactive (§3.15) |
    | a list row (`lib/list.lua`) | its list has `on_select` |
    | a card item (`lib/cards.lua`) | the item at that index has `on_click` now |
    | a window's title (`lib/window.lua`) | the window is draggable and not `fixed`, or is `fixed` with `on_title_click` |
    | a time bar speed box (`main.lua`) | always |

    A window's frame key, scroll areas, keys with no widget and widgets with no `functional` method are not functional. No widget's
    own behaviour changed.
  - **Decided at the dispatch boundary.** A control's own press can remove it: a close button closes its window, and a row can
    rebuild its list, within one packet. So `pointer.dispatch` sets `event.functional` on each keyed `down` **before** it calls the
    owner's `on_child_down` or the widget's `on_event`, and `tooltip.update` reads that field and never asks again.
  - Closing a tooltip closes the tooltips opened from it.
- **Long content scrolls** (the owner chose a scroll bar and 12 lines). Content of more than 12 lines, the title counted, shows 12 at
  a time from line `first` (1 at opening).
  - **Fixed rows:** every line then takes a row of 9, whatever its fonts. Shown line `k` is at y `2 + (k − first) × 9`, a `tiny` line
    at the top of its row. Lines outside the 12 have no quads and no keys.
  - **The panel** is 12 × 9 + 4 = **112** tall, and the widest line of all the content + 10 wide. It does not change size as it
    scrolls.
  - **The scroll bar** is inside the right edge: a track 1 wide at x `width − 4`, from row 3, 105 long, in theme `dim`; and a thumb
    3 wide from x `width − 5`, `max(3, round(105 × 12 / lines))` tall, in the kind's `text`. The thumb's top is at
    `3 + round((105 − thumb) × (first − 1) / (lines − 12))`.
  - **Scrolling** needs a lock: a `scroll` event on a locked tooltip's panel or one of its span keys moves `first`, in
    `lib/list.lua`'s direction (a positive `amount` moves back toward line 1).
    - The tooltip keeps a fractional line count, `carry`. An event adds `−amount` for `unit = "lines"`, or `−amount ÷ (9 × P)` for
      `unit = "points"`.
    - `first` moves by the whole part of `carry` and the fraction is kept. `first` is held to `1 … lines − 11`, and a move stopped
      by either end drops the fraction.
  - An unlocked tooltip shows its scroll bar but cannot scroll.
- **Live** (the owner chose **"Live"**): `tooltip.refresh()` runs the source of every open tooltip again and redraws it in place, its
  top-left kept and its panel resized. `main.lua` calls it from `game.on_time`.
  - A tooltip whose content is now none closes, with those opened from it.
  - A long tooltip keeps `first`, held to the new length, and its `carry` returns to 0.
- **The glossary** is `assets/ui/glossary.toml`, loaded and checked at startup by `apps/codekarl/src/glossary.rs`.
  - **An entry** is `[term.<key>]` with `title` (a short name) and `text` (the explanation). The key matches `[a-z][a-z0-9_]*`.
  - **In `text`,** `{key}` is a term showing that entry's `title`, and `{key|words}` a term showing `words`, such as `{pop|pops}`.
    `{{` writes a literal `{` and `}}` a literal `}`.
  - **Refused at startup,** naming the file and the entry: a top-level table other than `term`, a key of the wrong form, an unknown
    key in an entry, a missing `title` or `text`, a `{…}` naming no entry, an unclosed `{`, a `}` with no `{`, empty `words`, and a
    character with no glyph in font `small`.
  - **The extension:** `glossary.entry(key)` returns `{key, title, text}` or nil, and `glossary.keys()` the keys in sorted order.
    - The file is read when the run has assets and a game or a UI VM, and the UI VM gets the extension only when the file exists.
    - A glossary file without the small font is refused at startup.
  - **The shipped file has 92 entries** (CK-273), after a comment giving the format.
    - **The text is the owner's approved text,** byte for byte and in its order: `glossary/glossary-r1.toml` (sha256 `75ae9a2f…`) in
      `.pipeline/coordination/ui-polish-design/`, assembled from the five groups the owner approved
      (`owner-direction-tooltips-designer-r12.md` to `-r16.md`). That file is not shipped.
    - **A change to an entry's `title` or `text` is a data change that needs the owner's approval.** It needs no code change.
    - **The owner's rules for an entry** (the same records): no "for example", no examples drawn from the work done so far and no
      local specifics; it describes the game's aims, not how today's code works; a name's entry is one plain line.
    - **The names' keys are the game data's ids:** every good, production method, culture and religion in
      `assets/game/economy.toml` has an entry under its id. A test reads the data file and fails when one is missing, so a good or
      a culture added later needs its entry.
    - **The location tooltip and its breakdowns are the first to show terms** (below). The reader screen for the whole glossary
      comes with the game menu.
  - **An explanation** is a term's tooltip: the entry's `title` as its title, then its `text` in font `small`, wrapped at 160 and
    broken at spaces, with its `{…}` terms as terms. It is a tooltip like any other, so a term inside it opens its own explanation. A
    term whose key has no entry opens nothing.
  - **Doubled braces in an explanation** (CK-289, 2026-11-13): outside markup, `wraps` in `tooltip.lua` draws `{{` as one `{`
    and `}}` as one `}`, as the file's comment says and the loader accepts.
    - Before CK-289 it drew `}}` as two braces, because it looked only for `{` (a mismatch reported on 2026-11-12).
    - A test (`widget_tests.rs`, `an_explanation_draws_doubled_braces_outside_markup_as_single_braces`) lays out `a {{b}} c` as
      `a {b} c`, and `{{{braces}}} {{x}}` as the term's title in braces, then `{x}`.
    - No entry uses braces yet.
- **Labels** (CK-271; spec `specs/tooltips-t4-labels-designer4-r4.md`, sha256 `fffd8dc0…`). The owner put labelled hover tooltips
  in this round ("Yes, this round") when the goods icons replaced the names in the prices list.
  - **Buttons:** `button.new{…, tooltip = "text"}` gives a button a one-line tooltip on its key, and `button:set_tooltip(text)`
    changes it (nil removes it; anything but a string or nil is an error). Destroying the button detaches it. Since CK-286 it is
    a tooltip of the label kind (below). The labels:

    | Control | Label |
    |---|---|
    | the ledger bar's two buttons, and the ledger's two tabs | `places`, `pops` |
    | the map-mode buttons | `stockpile map`, `yield map`, `elevation map` (replaced by explanations in CK-277, below) |
    | the time bar's rewind and fast-forward buttons | `slower`, `faster` |
    | the time bar's pause button | `pause` while running, `play` while paused |
    | speed box *n* (not a button: `main.lua` gives it one with `tooltip.label`; with `tooltip.attach` before CK-286) | `speed n` |
    | the location panel's look buttons | `cards`, `list` |

  - **Tabs:** `lib/tabs.lua` passes an item's `tooltip` to its button. A text tab shows its full label as a tooltip while it shows
    its short or tiny label, and has none while it shows the full one.
    - **Since CK-328** an item made with `label_tooltip = false` is left out of that: its button keeps the tooltip its
      caller attached, whichever label shows. The location panel's first tab is the one such item (below).
    - **`tabs:set_labels(key, full, short, tiny)`** (CK-328) replaces a text tab's three labels, shows the one of the
      length in force, and lays the tabs out again, which may change the length all of them show. `short` defaults to
      `full` and `tiny` to `short`. A label that is empty or not a string, a key that is no tab, and an icon tab are Lua
      errors.
    - **`align`** (CK-339), a field of `tabs.new`'s table, is the side of the title bar the row of tabs sits at.
      `"right"`, the default, ends the row at the right edge of the room before the close button. `"left"` starts it
      where a window's title starts. Any other value is a Lua error. The location panel asks for `"left"` (below).
  - **Goods names:** `lib/location.lua` names a good by its id with `_` as a space, except `peas_beans`, which is `peas and beans`.
  - **Price rows:** in the location tab, each price row with an icon had a two-line tooltip: the good's name, then
    `price <price>, base <base>`. With CK-272 the price became a link (the price breakdown, below). CK-282 replaced that tooltip:
    the row is now a table row whose cells have their own sources (the market view, below). A good without an icon kept its
    text line, which had no tooltip, until CK-287 made it a table row too (the unknown good icon, below).
  - **Tooltip-only rows** (`lib/list.lua`):
    - a cell item may carry `tooltip`: a function returning content (or nil), or `{class = <name>, args = <table>}`. Any other type
      is refused, naming the item;
    - `list.new{…, tooltips = true}` gives every row in view a hit key, as `on_select` does. The row's source reads the item now at
      that row each time it is asked, so `set_items` changes what a row's tooltip shows without attaching again;
    - with `tooltips` and no `on_select` a row is **passive**: it passes a scroll to the list and ignores everything else, so it
      shows no hover or pressed look, selects nothing and is not functional (a press on it is a click away);
    - a row's key is detached when the row leaves the view and when the list is destroyed.
  - **Card items** (`lib/cards.lua`): every card's key has a source that calls the item's `tooltip(x, y)`, when it has one, with
    the pointer's position in UI pixels from the card's top-left. It returns the content and a part.
  - **Herds:** on a building card the species' name showed over a herd's 9×9 icon, with the species as the part; in the rows look
    an open building row did the same for each herd line's icon. CK-278 replaced that label with the species' explanation, and
    gave the rest of the card its tooltips (below).
- **The label kind** (CK-286; spec sha256 `362074cf…`; `owner-direction-tooltips-manager-r17.md`, sha256 `96eb0e7a…`) is a tooltip
  that only names its control. The owner: "some tooltips should be lockable, others should not be lockable", and "these sorts of
  simple descriptor tooltips should not be lockable, the yellow bar shouldnt appear, they should be a different new type of
  tooltip."
  - **Declared at the source:** `tooltip.label(key, words)` (`lib/tooltip.lua`) attaches a label to `key`.
    - `words` is a non-empty string. Any other call fails with `tooltip: label: expected a key and non-empty words`.
    - Nothing decides the kind from the content or its length.
  - **Who declares one:**
    - `button:set_tooltip(words)` (`lib/button.lua`) calls `tooltip.label`. So every button's `tooltip`, the tabs' tooltips and a
      shortened tab's full name are labels;
    - `main.lua` calls `tooltip.label(key, "speed " .. index)` for each speed box;
    - every other source is `tooltip.attach`, and lockable.

    | Source | Kind |
    |---|---|
    | the ledger bar's `places` and `pops` buttons, and the ledger's two icon tabs | label |
    | the time bar's `slower`, `pause` or `play`, and `faster` | label |
    | `speed 1` to `speed 5` | label |
    | the location panel's look buttons, `cards` and `list` | label |
    | a shortened text tab's full name (`pops`, `buildings`; `location` too until CK-328) | label |
    | the map-mode buttons: `main.lua` attaches their explanation after the button is made, which replaces its label | lockable |
    | the date readout | lockable |
    | the map's hovered place | lockable |
    | the ledger's rows and header, the location tab's rows and the market table | lockable |
    | pop and building cards, rows and open rows | lockable |
    | the location panel's first tab (since CK-328; until then the window's title) | lockable |
    | terms and links inside a locked tooltip | lockable |

  - **What a label is:**
    - it opens after `delay`, where any tooltip of a UI key opens;
    - it is one line in font `small`, drawn whole in the kind's `text` colour. The words are plain, never a term or a link;
    - **no number in it is coloured** (CK-289, 2026-11-13; spec sha256 `e5f580df…`): the 3 of `speed 3` is not green, and
      nothing in a label is red past a limit. Until CK-289 a label's numbers were in `number`, as a lockable tooltip's still
      are. The owner (`owner-direction-round-end-manager-r1.md`, sha256 `a2599f61…`): "numbers in labels are green, but i would
      think we shouldnt have this, any label with numbers is likely to require the tooltip treatment". `speed 1` to `speed 5`
      stay labels: making a label that carries a number a lockable tooltip is left to the owner and is not built;
    - **it never locks:** the timer does not run for it, a middle press does not lock it, and in every `lock` setting no lock
      bar is drawn on it;
    - **it takes no input:** it has no panel hit and no span hits, so a press at a point it covers reaches the control under it;
    - it closes as soon as the pointer leaves its target;
    - **new words show in place:** an open label reads its key's current words. When time pauses, the pause button's open label
      changes from `pause` to `play` at the next update.
  - **Beside other tooltips:**
    - a label opens while tooltips are locked, on top of them, and does not close, move or change them. When it closes they stay;
    - **a middle press** with only a label open locks nothing: a label is never the unlocked tooltip that press locks;
    - **a left press** treats it as any tooltip: on a functional widget (its own button) it stays, and a press anywhere else,
      a `map_down` included, closes all, labels too;
    - **Escape skips labels:** `tooltip.close_top()` closes the newest tooltip that is not a label. With only labels open it
      closes nothing and returns false, so Escape does what it does with no tooltip open.
  - **A change of kind on a key** closes what the key had open. Each attached key records its kind, and each open tooltip the
    key it was opened for.
    - `tooltip.label` on a key with a lockable source, and `tooltip.attach` on a key with a label, close every open tooltip of
      that key in that call, locked or not, with the tooltips opened from it, and clear its pending one.
    - Nothing carries over: no lock, no lock time, no hit key, no bar. A pointer still resting there starts `delay` again under
      the new kind.
    - **The same kind again:** `tooltip.label` on a key that has a label only changes its words. `tooltip.attach` on a key that
      has a lockable source is as before: an open tooltip keeps the source it opened with until it closes.
    - **Removal:** `tooltip.detach` (and `button:set_tooltip(nil)`) on a key with a label closes its open label and clears its
      pending one in that call. So a shortened tab's open label closes when the tab comes to show its full name.
  - **The owner on the spec's open points** (2026-11-13, `owner-direction-round-end-manager-r1.md`). The spec listed them as
    open and built its defaults. The owner: "for the label-tooltip defaults, i agree, labels are different than tooltips and
    should not behave the same such as ignoring escape, with a label open escape should just bypass it, while with a tooltip
    the escape applies to that."
    - **Escape skipping labels** is confirmed, as built.
    - **Numbers in a label** were changed by CK-289 (above).
    - **Not settled:** every label waiting the full `delay`, also when the pointer moves straight from one labelled control to
      the next. The owner: "label wait full delay i dont understand, labels should dissapear with the mouse hover leaving". A
      label does close when the pointer leaves its target; the wait before the next label opens is still the spec's default.
    - **No separate delay setting for labels** is also the spec's default. The owner's record does not name it.
  - **Tests:** the UI rig (`apps/codekarl/src/readout_tests.rs`) has the call's refusals, a label under each `lock` setting, the
    changes of kind, live words, and a label beside a locked tooltip with Escape. The real chain (`ui_link/group_tests.rs`) has:
    - `a_speed_label_has_no_hit_and_the_real_hit_route_delivers_the_underlying_press`: with the label `speed 1` open, a press at
      a point that the label and speed box 2 both cover is handled by speed box 2;
    - `the_open_pause_label_reads_play_after_a_game_time_update`;
    - `a_speed_label_draws_its_one_line_in_the_tooltip_text_colour_with_no_number_colour` (CK-289): every run drawn for the
      open label `speed 3` has the tooltip text colour, and none the number or the over-limit colour. The test reads the three
      colours from the theme in the same VM.
- **The price breakdown** (CK-272) is the shared class `price`, with `args = {place = <id>, good = <id>}`, defined in
  `lib/location.lua`.
  - **Reaching it:** in a price row's tooltip the price was a link to it, so it opened from the locked tooltip. The owner asked
    to "hover over those numeirical values in the tooltip and get another tooltip showing the component values of that number".
    Since CK-282 it opens directly from a row's price and its balance bar (the market view, below).
  - **Its four lines** (the owner chose the **"Shorter"** form, `owner-direction-tooltips-r4.md`): `<good name>: price <price>`,
    `base price <base>`, `bought (buy orders) <units>` and `offered (sell orders) <units>`. The price is written as the row writes
    it.
  - **The orders** are the place view's `bought` and `offered` for that good: the units in the latest daily price step's buy and
    sell orders (`docs/economy-design.md` §3.11 and §3.16). A place with none yet, before its first step or after a load, shows `-`.
  - **Live:** it reads `game.place` at the newest economy revision the location panel was told (`location:set_revision`), so a
    refresh after a day shows the new price and orders.
- **The market view** (CK-282; spec sha256 `fb521a91…`; `owner-direction-ui-tweaks-manager-r1.md` and `-designer-r2.md`) is the
  prices part of the location tab, now a table. The owner: "it needs to be more readable than that … i want not only the numbers,
  but a bar that shows the deficit or surplus from buy/sell orders", going "left and blue when there is a deficit" and "to the
  right and color itself orange when there is a surplus"; on the mock-up the owner chose **"A: table with bar"**.
  - **A header row** replaces the line `prices (base):`. `good`, `price` and `base` are terms and open the explanations `good`,
    `price` and `base_price`; `buy/sell` is `dim` and opens nothing.
  - **One row a good,** in the view's order. For a content width `w`, in UI pixels from the content's left:

    | Column | Where | What |
    |---|---|---|
    | the icon | x 4 | the good's own icon, or the unknown good icon (CK-287, below) |
    | the name | x 16, left-aligned | the good's name, a term when it has a glossary entry (CK-287, below) |
    | the price | right-aligned at `w − 82` | the price, a number |
    | the base | right-aligned at `w − 56` | the base price, a number |
    | the balance bar | from `w − 48`, 46 wide | below |

    A name is cut on whole characters with `..` to end 4 before the widest price.

  - **The balance bar** is 3 high, 5 below the row's top, drawn in `[colour] track`, with a 1-wide centre tick in `dim` from 1
    above the bar to 1 below it.
    - With `bought` and `offered` both known and not both 0, `f = (offered − bought) / max(bought, offered)`, from −1 to 1, and
      the fill is `n = min(half − 1, round(|f| × half))` pixels, where `half` is half the bar's width, rounded down.
    - **A deficit** (more bought than offered) fills the `n` pixels left of the tick in `[colour] deficit`, `#4a7fd6`.
    - **A surplus** fills the `n` pixels right of the tick in `[colour] surplus`, `#d9702b`.
    - **No fill** when `n` is 0, when both are 0, and when either is unknown: before the place's first daily price step and after
      a load (`docs/economy-design.md` §3.11).
    - A hovered or pressed row keeps its bar's colours.
  - **What a row shows on hover,** by the cell under the pointer: the icon and the name, the good's explanation (nothing when the
    good has no glossary entry, CK-287); the price and the bar, the class `price` (the breakdown, above); the base, the explanation
    `base_price`. This replaces CK-271's two-line price tooltip.
  - **A good without its own icon** is an ordinary row with the unknown good icon (CK-287, below). CK-282 drew it as a plain line,
    `<good> <price> (<base>)`, with no bar and no tooltip. All 22 goods have icons today.
  - **Bars in lists** (`lib/list.lua`): a row item with `cells` may carry `bar = {x, width, value}`.
    - `x` and `width` are in UI pixels from the row's left, like a cell's `x`; `value` is nil or a number from −1 to 1.
    - It is checked before anything is drawn. `x` must be a whole number of at least 0, `width` a whole number of at least 3, and
      `value` nil or a finite number in range. Anything else is refused, naming the item:
      `bar needs whole x >= 0, whole width >= 3 and a value from -1 to 1 or nil`.
    - A fill of 0 pixels makes no quad. A bar follows its row through scrolling and `set_items`.
    - The row's tooltip function gets `cell = "bar"` when the pointer is over the bar and over no text cell (the row seam of
      CK-277, in the same units).
- **The unknown good icon** (CK-287; spec sha256 `248f0dc2…`; `owner-direction-ui-tweaks-manager-r3.md` and `-designer-r5.md`) is
  what a good, or a herd's species, without its own icon is drawn with. The owner: "we can use a unknown good icon, this can be
  helpful for out development, and any future modder usage, goods without icons would get this icon (a questionmark over a
  ambiguous looking good)"; then, after trying the variants on a mock-up, "the sack looks best, against my expectations, i approve
  the sack".
  - **The art** is a 9×9 tan sack tied at the neck, with a dark question mark, in the goods icons' own palette.
    - It is the grid `UNKNOWN` in `assets/ui/goods/make_goods.py`, kept apart from `ART` so that no good's id names it.
    - The script writes it to `assets/ui/goods/fallback/unknown.png`. A good's own image is always `goods/<id>.png`, so the
      subfolder keeps the two apart.
    - `--check` also fails when that image differs or is missing, or when `fallback/` holds any other PNG.
    - How it was made is recorded in `docs/ui-art-provenance.md`.
  - **One function chooses the image:** `good_icon(id)` in `lib/goods_art.lua` gives `goods/<id>` for an id in `GOODS_WITH_ICONS`,
    the named other good's icon for an id in `GOOD_ART_ALIAS` (butter draws as cow milk), and `goods/fallback/unknown` for any
    other. The market rows, both herd places (below), the building detail panel and the expedition panel use it (CK-638).
    - No texture is loaded for an unlisted id's own file.
    - The unknown image is loaded once, however many rows and herds show it (`ui.texture` keeps each texture for the run).
  - **The fixed list decides** which goods have their own icon. The owner: "i think the default is fine, the modder friendly
    alternative is something that can be implemented another time".
    - A good added later gets the sack until its id is added to the list beside its image.
    - The alternative, deciding by whether the image file exists, is not built. `texture.load` returns at once and reports a
      missing file only later, after the magenta checkerboard has shown (`docs/scene-design.md`), and Lua has no call that says
      whether a file exists. Because one function decides, a later change touches one place.
  - **In the market table** a good without its own icon is an ordinary row: the unknown icon in the icon cell, then its name,
    price, base and bar as for any good. CK-282's plain line is no longer drawn.
  - **A name is a glossary term only when it has an entry,** so a word in `term` always opens an explanation (CK-280, §3.7):
    - with an entry (`glossary.entry(id)` is not nil), the name is the entry's title in `term`, and the name and the icon open
      the good's explanation;
    - without one, the name is the good's shown name (its id with `_` as spaces) in `text`, and the name and the icon open
      nothing;
    - the icon and the entry are independent: a good may have either, both or neither. The price, the base and the bar are the
      same for every good.
  - **Herds:** on a building card and on an open building row, a species not in the list is drawn with the unknown icon at the
    same place and size. Its icon opens the species' explanation when it has an entry and nothing otherwise; its count opens the
    class `herd`, as before.
  - **Today** all 22 goods and the three herd species (cattle, pigs, sheep) are in the list, and each has a glossary entry whose
    title equals its shown name, so nothing the player sees changed. The icon appears when a good is added without its own.
- **The location tooltip** (CK-275) is what the map's hovered place shows: `main.lua` gives `tooltip.map_hover` the source
  `{class = "location", args = {place = hover.id}}`. It waits `delay` and can lock like any other.
  - **Its classes** are in `scripts/ui/lib/classes.lua`. Each takes `args = {place = <id>}` and reads the place's view,
    `game.place(id, revision)` (`docs/economy-design.md` §3.11), at the newest economy revision `main.lua` has received
    (`classes.set_revision`, called from `game.on_time`). A place with no view yet gives no tooltip.

    | Class | Its lines |
    |---|---|
    | `location` | the title, the place's name; then the six lines below |
    | `population` | one line per pop type present, with its people; then the workers and the dependents |
    | `cultures`, `religions` | one line per culture (religion) present: its people and its share |
    | `land` | one line per terrain with usable land, in km²; then `not usable` and `sea` |
    | `produced`, `consumed` | `value at local prices:`, then one line per good with units: its value |

  - **The `location` lines,** each a word and a number: **population** and the people (workers and dependents), opening
    `population`; **culture,** the majority culture and its share, opening `cultures`; **religion** likewise, opening `religions`;
    **usable land** in km², opening `land`; **produced** last month and **consumed** last month, each a value opening its class.
  - **A number opens its breakdown and a word its explanation** (the owner chose this, `owner-direction-tooltips-designer-r6.md`).
    The words are glossary terms: population, culture, religion, usable land, produced, consumed, worker, dependent, and the names
    of pop types, cultures, religions and goods, shown by their entries' titles. Terrain names are plain text: terrains have no
    entries.
  - **Order:** every list is largest first. Equal people go in alphabetical order of the id, because the Lua UI cannot see the game
    data's order of pop types, cultures and religions. Equal values keep the goods' order of the view.
  - **Numbers:** a share is `floor(part × 100 / whole)` with `%`, so shares can sum below 100. An area is cells ÷ 4 in km², with at
    most two decimals and no trailing zeros. A value is `value_milli ÷ 1000` rounded to the nearest whole; the two totals sum the
    goods before rounding.
  - **Lines left out or empty:** with no pops there is no culture or religion line. Until a month has closed
    (`last_month.closed`), the produced and consumed lines show `-` and open nothing; a closed month with no activity shows `0`.
    `land` leaves out `not usable` and `sea` when they are 0.
  - **Consumed is the pops' use** (`used_by_pops`): buildings take no inputs yet.
  - **No county or region line** until the map data has those units (`owner-direction-tooltips-designer-r7.md`).
  - **Elsewhere:** the ledger, the location tab and the window title use these classes too (CK-277, below). `produced` can pass
    12 lines, and then scrolls.
- **The bars, the ledger, the location tab and the window title** (CK-277; spec `specs/tooltips-t8b-panels-designer-r3.md`,
  sha256 `87b4ad0b…`). The rule is the location tooltip's: a word opens its explanation and a number its breakdown.
  - **`tooltip.explanation(key)`** returns a glossary entry's explanation as content (nil when there is no entry), so a widget can
    show one without a term span.
  - **The date** in the time bar has a hit key of its own (`date_readout`) and shows the explanation `date`.
  - **The map-mode buttons** show the explanations `stockpile_map`, `yield_map` and `elevation_map`. `main.lua` attaches these
    over the buttons' CK-271 labels, which they replace, so these three stay lockable (CK-286, above).
  - **Seven more classes** in `lib/classes.lua`, each for a place (`args = {place = <id>}`; `pop_size` also takes `pop`, the pop's
    index in the place view):

    | Class | Its lines |
    |---|---|
    | `pop_size` | workers; dependents; births and deaths |
    | `place_food` | one line per pop, least food first: its type, its culture and its days of food |
    | `housing` | basic and makeshift, each occupants `of` capacity |
    | `crowding` | people; room (both capacities added); crowding in % |
    | `building_land` | in use, prepared and buildable, in m² |
    | `storage` | the pops' litres used and capacity; then one line per building with a store |
    | `overflow` | one line per good lost last month, most first; `nothing lost` when none |

  - **A list row's cells** (`lib/list.lua`, on CK-271's tooltip rows): an item's `tooltip` function is called as
    `tooltip(lx, ly, cell)`.
    - `lx` and `ly` are the pointer's position from the row's left edge and its top, in UI units.
    - `cell` is `"icon"` over the item's icon, else the index of the cell whose drawn text is under the pointer, else nil.
    - The function returns the content and a part. The game's rows give the cell as the part, so moving to another cell of the
      same row restarts the delay.
  - **The ledger** (`main.lua`), cell by cell:

    | Tab | Row | Cell and what it shows |
    |---|---|---|
    | locations | the heading | `name`, `people`, `food`: the explanations `location`, `population`, `food_days` |
    | locations | a place | name: `location`; people: `population`; food: `place_food` |
    | pops | a pop | icon and type: the type's explanation; people: `pop_size`; place: `location` |

    A cell with nothing drawn has no tooltip, and a class gives none for a place with no view yet. The rows still select as before.
  - **The location tab** (`lib/location.lua`): each line above the prices is a word and its numbers, as cells. The word opens its
    explanation and the numbers their class:

    | Line | Word (explanation) | Numbers (class) |
    |---|---|---|
    | people, workers, dependents | `population`, `worker`, `dependent` | `population` |
    | housing | `housing`, and `basic_housing` and `makeshift_housing` on their words | `housing` |
    | crowding | `crowding` | `crowding` |
    | food | `food_days` | `place_food` |
    | building land | `building_land` | `building_land` |
    | storage | `storage` | `storage` |
    | lost to overflow last month | `overflow` | `overflow` |

    A line too wide for the panel wraps as before, and each wrapped row keeps its own cells.
  - **The location panel's title** shows the `location` class for its place: the same lines the map hover shows.
  - **Since CK-328 the panel draws no title, and its first tab has that tooltip** (`lib/location.lua`; spec
    `runtime-m55/ck328-spec.md`, sha256 `9f4d580d…`). ck-manager proposed "make the tab show the place name" from the
    owner's hand check, and the owner: "6) file this" (`owner-direction-hand-check-results-manager-r1.md` in
    `.pipeline/coordination/ui-polish-design/`).
    - **The window** is made with the place's name, and its title is set to the empty text at once, so none is drawn.
      Its size, its place, its "x" and its title bar's drag are as they were. The tabs have the room the title took.
    - **The first tab's key is still `location`,** and it shows what it showed. Its labels are set from the name with
      `tabs:set_labels` (above) when the panel is made and at every new selection.
    - **Its three labels** are the whole name; the name's first 12 characters and "…", or the whole name when it has
      12 or fewer; and the name's first character. The cuts are by character, not by byte.
    - **The three tabs shorten together,** as before: a name that does not fit sends pops and buildings to `pop` and
      `bld`, or to `p` and `b`, with it.
    - **The tooltip** is the class `location` for the selected place, attached to the first tab's button with
      `tooltip.attach` at every selection, and lockable. It is the same whichever label shows. Its title is the full
      name, so a shortened tab still gives the whole name. The item's `label_tooltip = false` keeps the tabs from
      putting a label in its place.
    - **Read in the code:** the panel's least width (`location.min_width()`) still measures the first tab's shortest
      label as `l`, not as the name's first character, so it can be out by the difference of two characters' widths.
    - **Tests:** `place_name_relabels_the_first_tab_and_keeps_its_place_tooltip` in
      `apps/codekarl/src/ui_link/location_tests/selectors_tabs.rs`, and changed assertions in the location tests
      beside it: the empty title, the tab's label, and the class tooltip on the tab where a label was.
  - **Since CK-339 the panel's tabs start at the left of its title bar** (`lib/tabs.lua`, `lib/location.lua`; spec
    `runtime-m55/ck339-spec.md`, sha256 `a695aeaa…`). The owner's second hand check failed the place-name tab with:
    "the problem i have is that it is right justified, i want it left justified". Asked which windows, the owner:
    "the ledger is on the right of the screen, so it makes sense to right justify, the panels for locations and etc
    are on the left, so these should be left justified." (`owner-direction-title-tabs-manager-r1.md` in
    `.pipeline/coordination/ui-polish-design/`).
    - **The rule:** title-bar tabs line up with the side of the screen their window sits on. The header comment of
      `lib/tabs.lua` says so, for a panel added later.
    - **The location panel** makes its tabs with `align = "left"`. The first tab starts 8 UI pixels from the window's
      left edge, where a title starts (`TITLE_X`), and the others follow it in the same order, a UI pixel apart.
    - **The ledger** passes no `align`, so its two icon tabs still end at the right edge of the room before its
      close button.
    - **The length of the labels is chosen as before,** by the room between the title and the close button. Only
      where the row starts changed. A row too wide even at its shortest starts at the same place, as it did.
    - **Unchanged:** the labels, the tooltips, the selection, the close button and the window's size.
    - **Tests:**
      - `place_name_relabels_the_first_tab_and_keeps_its_place_tooltip` now also checks where each tab starts, at
        the full labels, after a new name and at a shortened length;
      - `in_a_narrow_window_the_panel_is_its_floor_and_passes_the_window` (`panel_layout_refresh.rs`) checks it at
        the shortest labels;
      - `the_ledger_opens_on_each_icon_docks_right_and_close_or_escape_restores_the_bar` (`ledger.rs`) checks that
        the ledger's row still ends at the room's right edge;
      - the tests that drag the panel by its title bar (`a_fixture_marker_click_opens_a_place_window` in a real
        window, and its twin in `group_tests.rs`) now press further right: their old point is on the first tab.
- **The pop and building cards, rows and open rows** (CK-278; spec `specs/tooltips-t8c-cards-designer-r4.md`, sha256
  `18ea63ec…`). A card's or row's `tooltip` function (CK-271) answers by the field under the pointer, with the field's name as
  the part. Nothing about pressing, selecting, opening or the look changed.
  - **Eight more classes** in `lib/classes.lua`. A pop's take `args = {place, pop = <index>}` and a building's
    `{place, building = <index>}`, the index being the entry's place in the place view. `herd` also takes `species`. A class
    whose place, pop, building or species is not in the view gives none.

    | Class | Its lines |
    |---|---|
    | `pop_food` | one line per food the pop holds: the good, its units and unit, and its share as `P% of food held` |
    | `jobs` | `employed N`; `unemployed N`; then `characters N` (the pop's named able adults) and `away N` (its workers held for a started trade job, the building of a vehicle among them, or for an expedition), each only when above 0 (CK-751) |
    | `pop_housing` | basic and makeshift, the pop's people in each |
    | `pop_crowding` | the pop's crowding in % (`—` when it has none); housing, its housed people |
    | `staff` | `filled N`; `open N` |
    | `store` | `used N L of N L` |
    | `wage` | the twelve months, newest first, then `average W` |
    | `herd` | the species, `N of N`: head of maximum |

    The pop row's tooltip and the text lines name the same figures as `jobs`, in the same order. The four add up to the pop's workers.
    The jobs bar on the pop card shows the employed out of the employed and unemployed, which are the unnamed adults at home (CK-751).

  - **The wage lines:** a month is `<Mon> <year>: W per head (N paid)`. `<Mon>` is the month's three-letter English name, `W` the
    wage with one decimal, and `(N paid)` shows only when the paid heads are known. A month no payday has written has no year and
    reads `<Mon>: W per head`. With the average that is 13 lines, so the tooltip scrolls. The data is the view's `wages`
    (`docs/economy-design.md` §3.11).
  - **The food lines:** the unit is the data's, with `s` added when the units are not 1, unless it already ends in `s`, is `head`
    or holds a space. The share is the view's `share_pm` ÷ 10, floored.
  - **A pop card,** field by field:

    | Field | Shows |
    |---|---|
    | the icon and the type; the culture; the religion | each one's explanation |
    | the size, and the workers, dependents and trend text | `pop_size` |
    | the food bar and its days | `pop_food` |
    | the job bar | `jobs` |
    | the needs bars | the explanation `needs` |
    | the mood value | the explanation `satisfaction` |
    | the housing numbers | `pop_housing` |
    | the crowd value | `pop_crowding` |
    | the words `food`, `job`, `needs`, `mood`, `housing`, `crowd` | the explanations `food_days`, `jobs`, `needs`, `satisfaction`, `housing`, `crowding` |

    Needs and mood have no breakdown in this round.
  - **A building card,** field by field:

    | Field | Shows |
    |---|---|
    | the icon and the kind | the kind's explanation |
    | `wage N` | the word: the explanation `wage`; the number: class `wage` |
    | the methods text | the explanation of the method under the pointer |
    | `housing N` | the explanation `housing` |
    | `positions` (CK-284; it was `staff`) | the explanation `position` |
    | the positions bar and the count | `staff` |
    | `storage` (CK-284; it was `store`) | the explanation `storage` |
    | the storage bar | `store` |
    | a herd's icon | the species' explanation, whose title is its name (nothing without a glossary entry); it replaced CK-271's label |
    | a herd's count | `herd` for that species |

  - **Rows and open rows** (the list look of the pops and buildings tabs, and an open row's detail lines): the same fields give
    the same explanations and classes, by the cell or the detail line under the pointer.
  - **The building card's words** (CK-284; spec sha256 `3cd204b0…`). The owner: "staff should be positions or employees i would
    think, storage you could make an entry for", then chose **"1: positions, storage"** on the mock-up. The glossary already had
    the entries `position` and `storage`; the classes `staff` and `store` keep their names.
    - **The card's third line** reads `positions`, a bar, the count `filled/(filled + open)`, `storage`, a bar. Both words are
      terms and open their explanations; the bars and the count open the classes, as in the table above.
    - **It is laid out from real widths.** One function (`building_line_layout`, `lib/location.lua`) takes the card's width `W`
      and the font's widths of `positions`, of `storage` and of the count, and both the drawing and the tooltip source use its
      result. From x 5 each drawn element is followed by its gap: `positions`, 4, the positions bar, 4, the count, 12,
      `storage`, 4, the storage bar, and a right margin of 6. The room left for the two bars is `R`.
    - **The first step that fits is used:**

      | Step | When | What is drawn |
      |---|---|---|
      | 1, full | `R ≥ 34` | everything; the positions bar is 24 wide and the storage bar `R − 24` |
      | 2, shared | `12 ≤ R < 34` | everything; the positions bar is `floor(R / 2)` wide and the storage bar the rest |
      | 3, no bars | the words and the count fit | `positions`, the count, `storage` |
      | 4, no storage | `positions` and the count fit | `positions`, the count |
      | 5, positions only | `positions` fits | `positions` |
      | 6, empty | otherwise | nothing on the line |

      The usual card, with an ordinary count, is step 1: the look the owner approved. Only a narrow card or a very long count
      gives another step.
    - **Nothing is cut or squeezed:** text is never clipped, and a bar is at least 10 wide in step 1 and 6 in step 2. An element
      that does not fit is left out whole, no element ends past `W − 6`, and an element not drawn has no tooltip.
    - **An open building row:** its second line is `storage a / b L`, and its positions line `positions N filled, N open`. On
      each, the first word is a term and opens its explanation (`storage`, `position`); the rest of the line opens the class
      (`store`, `staff`).
    - **The rows look's header** reads `building`, `positions`, `wage`; it is `dim` and has no tooltip.
- **Tests:** the UI rig in `apps/codekarl/src/widget_tests.rs` drives `tooltip.update` with made-up updates;
  `ui_link/widget_witness_tests.rs` drives a locked tooltip through real pointer ticks; `config.rs` and `glossary.rs` test the
  settings, the loader and the shipped entries (92 keys, three exact literals, an entry for every id of the game data);
  `ui_link.rs` tests the routing of `map_down`. The location classes are tested in `widget_tests.rs` with a fixture place view, and
  `ui_link/group_tests.rs` hovers a place through the real `main.lua`. The labels, the tooltip-only rows and the herd tooltips are
  tested in `widget_tests.rs`, `ui_link/list_tests.rs` and `ui_link/location_tests/` (`tooltips.rs`).
  - **`ui_link/location_tests/` is a directory** (CK-291, 2026-11-13). Until then it was one file, `ui_link/location_tests.rs`,
    of 4762 lines, and two slices adding tests to it conflicted when their patches were replayed, three times on 2026-11-13.
    - `mod.rs` held the shared fixture and helpers, and no test.
    - Nine files held the 67 tests by subject: `selectors_tabs.rs`, `market_table.rs`, `tooltips.rs`, `cards.rs`, `rows.rs`,
      `panel_layout_refresh.rs`, `mode_bar.rs`, `ledger.rs` and `scale_limits.rs`.
    - Read at CK-312, the nine hold 97 tests and `mod.rs` has one.
    - The split moved the tests and changed none: each kept its name and its body.
  - **The UI rig's `render.set_hit`** (the recording stand-in in `apps/codekarl/src/readout_tests.rs`) refuses a key the real
    call refuses, with the same message (CK-279). Before that it accepted any string, which is how a span key holding `:` passed
    the tests and crashed the game. Since CK-281 every `render` and `texture` stand-in of the rig calls the real function
    (§3.10).
  - **Through the real render extension:** `ui_link/group_tests.rs` rests the pointer on a map place until the location tooltip
    locks, then opens its nested population tooltip (CK-279).

### 3.20 The glossary reader (accepted, CK-300)

The pause menu's "glossary" button opens the **glossary reader**: a window above the menu with every entry of the glossary
(§3.13) to read. The owner: "this one should be simple. same format sort of, a column on the left with a list of glossary
terms alphabetically, and a larger column on the right, defaults to empty, which when a item is selected, prints the text in
the right column for the player to read. terms need to have functional tooltips here."

- **The records** are `owner-direction-glossary-reader-designer-r1.md` and `-r2.md` in
  `.pipeline/coordination/ui-polish-design/`. The owner chose "Gold heading", "Opens it here" for a click on a linked term,
  "No tooltip" on the list's titles and "Wheel + scroll bar" (§3.16). The look is `mockups/glossary-reader-r1.html` there,
  with no new art (`glossary-reader-provenance-r1.md`). The spec is `runtime-m55/ck300-spec.md` (sha256 `d36d4df2…`).
- **One module,** `scripts/ui/lib/glossary_reader.lua`, is the reader.
  - `glossary_reader.open(view)` opens it, or raises it when it is open, and returns the window. There is one at most.
  - `glossary_reader.close()` closes it, `glossary_reader.relayout(view)` centres it again, and `glossary_reader.current()`
    gives a test its parts.
  - **Its one caller is the menu** (`lib/menu.lua`), as for the settings window: the "glossary" button opens it,
    `menu.relayout()` passes on a change of the view's size, and the menu's `on_close` closes it.

Lengths below are in UI pixels.

- **The window** is a library window of kind `window`, titled "Glossary", with the close "x": 400 by 300 over all and not
  draggable. It is centred in the view when it opens and again when the view's size changes. It is modal (§3.18), so it is
  above the menu and its backdrop.
- **The left column** is a scroll list (`lib/list.lua`) of every entry's title, with its scroll bar (§3.16).
  - The titles are sorted by `string.lower` of the title, so capitals do not count. Two equal titles go by their key.
  - It shows 21 rows, 13 tall, with the title 3 in. It is as wide as the widest title plus 12, plus the scroll bar's room.
  - **The chosen row** is filled with the kind's `hot`, and the fill stops 2 short of the row's right edge. A hovered row has
    the list's usual hover look. The titles have no tooltip.
- **A 1-pixel line** in the kind's `outline` divides the columns, down the whole content.
- **The right column** is empty when the reader opens. A click on a title chooses that entry and shows it, 8 right of the
  line:
  - the entry's title as a heading, in the tooltip kind's `title_text` (gold);
  - 18 below the heading's top, the entry's text in the panel font, in 13-pixel lines. It is wrapped on whole words to end 8
    short of the window's right edge. Plain words are in the window kind's `text` and linked words in `term`.
  - **Links read as the tooltip reads them** (§3.13): `{key}` shows the linked entry's title, `{key|words}` the words, and
    `{{` and `}}` are braces. A `{key}` that names no entry is drawn as plain words and is no link.
  - The page is one group attached to the window, destroyed and made again for each entry.
- **A linked word works.**
  - **Hovering it** opens its term's tooltip (`tooltip.explanation`), as a term in a panel does.
  - **A click on it opens its entry here:** it becomes the chosen entry, the right column shows it, and the list scrolls by
    the least amount that brings its row into view. The change is made when the pointer's dispatch ends.
  - Each link has one hit region, with a rectangle for each line it wraps over, under a key from `ui.key("glossary_link")`.
    No key is made from a title or a glossary key, which are data.
- **Leaving.** The "x", or Escape with no tooltip to close first, closes the reader. The menu is as it was: still open, the
  game still paused, its keys still blocked. Closing the menu closes the reader with it.
- **It remembers nothing.** Opened again, it is empty with the list at the top.
- **The chosen row of a list** is new in `lib/list.lua`, and a list has it only when asked.
  - `list.new{…, selectable = true}` gives the list a fill in the kind's `hot`, drawn under the hover and pressed fills.
    `selected_inset` (points, 0 unless given) makes it that much narrower than the row, at its right.
  - `list:select(index)` puts the fill on that row and `list:select(nil)` takes it away. `list:selected()` returns the chosen
    index, or nil. On a list made without the option `select` is an error.
  - The fill scrolls with the rows. A chosen row shows no hover fill, and a press on it still shows the pressed look.
  - `set_items` keeps the chosen index unless the list no longer has that row. The reader's list is the one shipped list
    with the option.
- **Not there:** searching or filtering; groups of entries; a way to the reader other than the pause menu.
- **Tests,** through the shipped scripts in the UI rig, with no window: seven tests in
  `apps/codekarl/src/ui_link/glossary_reader_tests.rs`. They cover opening above the backdrop, with "x" and Escape back to
  the menu; the resize and closing the menu; all 92 titles in order, with no tooltip and an empty right column; an entry's
  heading and wrapped text; links, braces and long text; a click on a linked term; and reopening.

