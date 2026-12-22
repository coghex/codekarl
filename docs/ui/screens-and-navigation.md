# UI subsystems: character, relations, pop, culture screens and map navigation

Extracted verbatim from [docs/ui-design.md](../ui-design.md) (§3.25–§3.29) to keep the UI design index compact.

### 3.25 The Characters tab and the character screen (accepted, CK-375)

Characters slice 9a (`history-scratch/characters-ui-r12.md`, owner r63-r89). The ledger gains a third tab, **characters**, and clicking a card
opens the **character screen** over the left slot.

- **The data path.** The UI never reads the live characters. The simulation builds an immutable **character view** (`game/character_view.rs`)
  at the moments it builds the economy view (the start, after a load, after each day's systems) and carries it in that view, so it has the same
  revision. `game.characters(revision)` returns the cards of the live characters in id order; `game.character(id, revision)` returns one
  character's first-tab record, built from the view. Both read the same cache as `game.place` and refuse a missing or retired revision, and an id
  not live at that revision, by name.
- **The world number.** The `game_time` table carries `world`: 0 for the session's first world, one more each time a load replaces the simulation
  (a named load, a guarded load, a quickload), never falling and never saved. The screen keeps the world it was opened in and closes when a later
  snapshot has another, even when the snapshot the load itself published was replaced before the UI read it and even when the new world has a live
  character with the same id. (A new game is a new process, so a session starts at world 0.)
- **The card** is a square portrait cell (the unknown portrait, a plain grey head and shoulders), and three lines: the name with its byname or
  epithet; the house line in the term colour ("no house", dim, for a commoner); "age N" and the role line. The card list is the card stack
  (`lib/cards.lua`) with its scroll bar and the list bar below it. Importance orders the rows until tags exist: rulers; high clergy; rulers'
  spouses; rulers' children; other real figures (a live character with a saved figure key); slot members; everyone else, older first, then id.
  Filters: rulers, clergy (a clergy pop or the `high_cleric` office), women, men, children (under 14). Sorts: importance, name, age (descending
  first), house.
- **The house line** is `<dynasty> · <name>` from `assets/scenarios/ireland-768/houses.toml` (a house with no dynasty shows its name), or the name
  saved with a generated minor house when the generator made it, from its founder: "Clann <genitive>" in a Gaelic culture, otherwise "house of
  <name>". **The role line** is the first rule that matches, in the order of the spec (§4): office, the slot's kind, a spouse place, a slot role, a
  ruler's spouse, a ruler's child, the pop's kind.
- **The screen** has a header (the larger unknown portrait, the name, the house line, "age N", the role line), a strip of four tabs below it
  (`lib/tabs.lua` gained a `body` placement for this; the title-bar use is unchanged) and the tab's content in a scrolling stack. In 9a only
  "character" has content, in eight sections, each headed by its word in the term colour: body (nine icon tiles), health (a row for each injury,
  "none" until injuries are simulated), skills (bars out of 20), virtue (two-sided bars from -7 to +7, pink toward the virtue and purple toward the
  sin), temper (four pip meters in each humour's colour, then the stress bar with a tick at its threshold), manner (two-sided bars drawn clamped to
  -20..+20, the true value shown), standing, and traits (chips of words: dark for traits, light for attributes, with the class letter of a graded
  key). Every icon's tooltip explains its quantity through the glossary. A value beyond a bar's range is drawn at its end and shown true.
- **Across revisions** the screen holds no revision of its own: each delivered snapshot reads the character again under that snapshot's revision,
  keeping the tab and the scroll; a character no longer live, or a new world, closes it; a read the cache refuses changes nothing. Opening another
  character replaces the screen, so one close (its x, or Escape when it is the top window) returns to the panel underneath as it was.
- **The numbers** are the ones the game already shows, with no new scoring: the body through `Character::shown_stat`, the humours through
  `GeneticRecord::shown`, skills, vice/virtue, manner, stress and standing from the record. A value stored in thousandths is shown in whole units
  to the nearest, a tie away from zero.
- **The glossary** is now two files loaded as one: `assets/ui/glossary.toml` and the designer's `assets/ui/glossary_characters.toml` (a byte copy,
  cited in `assets/ui/SOURCES.md`). A link may name a term of either, a key in both is a load error, and the reader lists both.
- **Not in 9a:** orientation (its icons are not drawn), the relations tab (9b, §3.26), the pop tab and the life-log button (9c, §3.27), layered portraits, heirs,
  titles and kingdoms (L1), captives (L4), the actions tab (L2) and archived characters in the list. A generated character whose father is
  archived shows its base name without the patronymic, because the view does not read the archive.

### 3.26 The relations tab (CK-377)

Characters slice 9b (`history-scratch/characters-ui-r12.md` "The relations tab", spec r4). The character screen's "relations" tab shows portraits
only: the unknown portrait at 24 UI pixels, seven to a row, the dead dimmed.

- **The data path.** `game.character_relations(id, revision)` returns the relations record of a **live** character, built on request from what that
  revision's view carries (`game/character_relations.rs`): a copy of the live records, the archive **as published** (`ck_characters::ArchiveView`,
  an offset limit over one shared reader, extended from where it stopped, so a record archived later is invisible to an older view), the rules,
  and two reverse indexes built once per publication in one pass (the live children of every parent, archived or live; each court's anchor ruler and
  guests). A request is lookups by id and by those indexes: no archive reopen, no scan. A load replaces the storage, but a view of the old world
  keeps the old directory alive through its reader, so a pinned read completes from its own world and the files go with the last view.
- **The top line** has the parents (father, mother; the unknown is an empty dim cell) at the left and the spouses at the right in the stored order,
  "wives" or "husbands", live and dead alike. **Children** are one row, oldest first. **Others**, in the designer's order: lovers, rivals, friends,
  foster kin, hostages held, then other living kin (siblings, grandchildren, nephews and nieces, in-laws), each group oldest first; a person already
  shown is not repeated, and a brother who is also a rival is a brother. It wraps once, and past that the last place is a "+N" chip whose tooltip lists
  the rest with their kind. A section with nothing to show is left out. A click on a live portrait replaces the screen with that character's; a dead
  portrait does nothing. The tab scrolls with the stack's bar.
- **Foster kin and hostages** come from the slot assignments and the roster of the revision. A court's **anchor** is the live ruler whose pop is at
  the slot's location, the lowest figure key (a real figure before one without a key), then the lowest id; a court with no ruler has none, so its
  guests have no foster-father, foster-mother, foster-siblings or holder. The same anchor is used both ways: a fosterling's foster-father is the
  anchor, its foster-mother the anchor's first living spouse, its foster-brothers and sisters his children at the court; the anchor, his wife and
  his children see the fosterlings as foster-sons and daughters or foster-brothers and sisters; a hostage's holder is the anchor, and the anchor's
  row lists his hostages.
- **Under each portrait** up to two small icons: the formal tie's first and dim (kin a tree, foster kin a bowl, a hostage or its holder a lock), then
  the strands, strongest first (the bonds both share and this character's own feelings: friend a handshake, rival a fist, lover two hearts, love a
  heart, respect a pale star, envy a green eye, fear a ghost, hatred an angry face), and a "+" when more stand. A spouse with no strand has no icon.
- **The tooltip** of a portrait: the name and epithet, the relation ("son", "foster-brother", "rival"), then for a **live** person the age, every strand
  between the two (bonds, then this character's feelings, then the other's, each "kind strength", the feelings worded "respect 4 Niall toward him"),
  and the opinion each way in whole points for every live person on the tab, kin included. For a **dead** person: how it ended ("died 4 Mar 722",
  "died before 768", "abroad"), then only the ties its own archived record holds, each marked as history in a dim line; no living partner's feelings
  and no opinion. A strand's kind links the shared `relationship` glossary term.
- **Passions** at the bottom, one row each: the kind's icon (loyalty a laurel, love a heart, hatred an angry face, fear a ghost), the kind, the
  target (a place by its name; a house by its `houses.toml` name, else its saved minor-house name, else its key; a culture or a religion by the title of
  its glossary term, else its key), a strength bar out of 10 and the number; strongest first. Its tooltip links the shared `passion` term.
- **Across revisions** as the first tab (§3.25): the tab reads its record again on each delivered revision, keeping the scroll; a new world or a
  character no longer live closes the screen. `lib/cards.lua` now tells an item's `on_click` where in the item the release was, and a tooltip span may
  carry a `colour`.
- **Not in 9b:** the family tree (no design yet), heirs and claims (L1), lords and concubines, the actions tab, opening a dead character's screen, the
  pop tab and the life-log button (9c, §3.27), layered portraits, orientation.

### 3.27 The pop tab and the life log (CK-378)

Characters slice 9c, the last part of slice 9 (`history-scratch/characters-ui-r12.md` "The pop tab", `mockups/character-pop.png`, the life-log button of
r120; spec r2). The "pop" tab shows the pop the character belongs to; a button on every tab opens the character's life log.

- **The exact pop.** The character view carries each character's **pop locator**, place and slot (a place can hold two pops of one kind: Clonmacnoise
  has two peasant pops), and for each pop the live characters in it, most important first (9a §2), built in the same pass. `game.character_pop(id,
  revision)` returns the place, the slot and those characters as cards. The tab reads the economy view of that slot at that revision
  (`game.place(place, revision).pops[slot + 1]`), never another pop of the same kind and never a newer revision: the location panel's `pop_size` and
  `pop_food` tooltip classes take an optional `revision` argument beside the pop index, and the tab passes its own, so a tooltip shows the revision the
  tab shows even when the panel has pinned a newer one (a read that is refused leaves the tab at its revision).
- **Identity**: "<pop kind> at <place>" (the kind in its pop colour, the place in the term colour), then "<culture> · <religion>" as glossary terms, and
  at the right an **open location** button (the ledger's monochrome location icon and the words) that closes the character screen and shows that place in
  the location panel.
- **People**: workers, dependents and food days, each with its number and the location panel's tooltip for it. No wealth: pops hold none yet.
- **Satisfaction**: a bar on the game's **-100..+100** scale (filled from the left end to the value) with a grey tick at the pop's **equilibrium**,
  and "value/equilibrium" in signed whole numbers. The equilibrium is the economy's own baseline for the pop's present needs
  (`ck_economy::satisfaction_equilibrium`, the function the monthly drift aims at, shown as `PopView::equilibrium`). Then necessities, niceties and
  luxuries met, each a bar and a percentage with the location panel's numbers (per mille by floor division, the bar clamped to 0..1000) and its
  `needs` tooltip. **Politics** is left out until the desired-laws model exists.
- **Characters**: the live characters of the pop in that revision as portraits like the relations tab's (seven to a row, two rows, then a "+N" chip
  listing the rest); hover gives the name, the house line and the role line; a click opens that character's screen, replacing this one. The viewed
  character is included and framed. The tab scrolls with the stack's bar and reads again on each delivered revision as the other tabs do.
- **The life log button** is a small icon button with the `scroll` of the approved set (`lib/button.lua` draws it from `ui/characters/` at its own
  9 by 9 size), tooltip "life log", at the right of the header's name line on every tab. It opens the **life log window**, "life of <name>", exactly
  over the screen (`lib/character_log.lua`): every line of the log with its date in the dim colour before it, oldest first, one line per moment wrapped
  under a hanging indent, in the stack with its bar, opened **scrolled to the newest** at the bottom; an empty log says "nothing yet" in the dim colour.
  Escape closes the topmost window, so the log first and then the screen; the x closes it too. It is read when it opens and when a new revision
  arrives (`game.character_log(id, revision)`), never each frame, keeping its scroll unless it was at the end, where it stays at the end; a new
  world, the character's death or another character's screen closes it.
- **The data path of the log.** The simulation owns the life-log file (append-only records, each its length and its body). A published view records
  its world's log **as of publication**: a `ck_characters::LogSource` is the one reader of the file, extended at each publication from the bytes added
  since the last (never rescanning) and keeping the **offsets of each character's records**; a `LogView` is that index fixed at the published length.
  The length ends at the last **complete** write (a record whose length or body is not all on disk is a write in progress and lies outside it), so a
  later append, even one with the same or an earlier date, is invisible to an earlier revision. A read decodes only the selected character's indexed
  records, orders them by date with the order written for equal dates, and leaves out any dated after the revision's day. A load replaces the
  storage, but a view of the old world keeps its directory alive through its reader exactly as the archive's does (§3.26), so a pinned read completes
  from its own world, and the files go with the last view.
- **Not in 9c:** pop wealth, politics (desired laws), the actions tab (L2), heirs (L1), dead characters' screens and logs, the family tree, layered
  portraits, orientation.

### 3.28 Going to things on the map (CK-381)

The camera go-to, the function that goes and opens, the ledger's right-click and the location window's go-to button
(`runtime-m55/ck381-spec-r2.md`, from the owner's find-and-notes direction r1 and r2). The `f` find popup follows in its own issue and uses what is here.

- **`game.go_to(kind, id, zoom, revision)`** (`apps/codekarl/src/go_to.rs`) moves the map camera so that the thing's **point** is the centre of the view,
  in one step. The thing is resolved under the **revision the UI holds** (the `economy_revision` of the `game_time` it last received, or the one a ledger
  row was drawn from), never the newest view the link has pinned, so the camera and the window the UI opens for it read one revision. The revision is
  world-bound: the view cache notes each view's world when the link posts it, and a revision of an earlier world than the newest posted, a retired one or a
  missing one is an error. The kinds:
  - `"location"` (a place id): the **centre of its cell** as a fixed point (`Location::center`, the point `prepare_markers` draws the marker around before
    it quantises), so it is the same at every zoom and works below the step at which markers show (15);
  - `"pop"` (a table `{place, slot}`): the pop's place, when the revision's view of that place holds the zero-based slot;
  - `"character"` (an id): the place of the character's pop in that revision, when the character is live there;
  - `"river"` (a river id): its **mouth** (`RiverNetwork::mouth`): of the river's exit stretches (those whose `ends` is the sea or a stretch of another river)
    the sea ones are preferred, then the stretch whose id is last in ascending order is taken, and the point is that stretch's final point. A tributary's
    mouth is where it joins, never followed on through the receiving river. On the shipped data: Erne `erne-46`, Laune `laune-03`, Swilly `swilly-09`, Main
    `main-06` (joining `bann-09`).
  A new kind is one more arm of `Targets::resolve` (and one entry of `KINDS` in `scripts/ui/lib/go_to.lua`).
- **Zoom.** `zoom = false` keeps the step. `zoom = true` sets the **go-to step** (`map_app::GO_TO_STEP`, 45: a map pixel about a third of a cell, the view some
  eighty kilometres across at 1280 by 800) unless the camera is already closer, so going to a thing never zooms out. The centre is clamped to the crop as
  panning is (`Camera::new`). An unknown kind or id, a pop slot the place does not hold, a character not live in the revision, a revision that is retired,
  missing or of a replaced world, and a game with no map are errors, and the camera is not moved.
- **Going and opening** (`scripts/ui/lib/go_to.lua`). `go_to.to(kind, id, revision)` goes with zoom and, only when that succeeded, calls the opener of the
  kind with the same id and revision: a location opens its location window (`location:show(selection, tab, revision)`, which adopts the named revision
  for its read; the next `game_time` refreshes it as always), a pop that window on its pops tab, a character the character screen
  (`character_panel:open(id, revision, world)`), a river nothing. Each reads the revision it was named in, never the panel's current one. `main.lua` registers the openers with
  `go_to.set_openers`. `go_to.camera(kind, id, revision)` is the camera alone, without zoom.
- **Right-click in the ledger** (design note `.pipeline/coordination/find/ck381-gesture-model-ck-worker-2-r2.md`). A right `button_down` on a row of the
  locations or pops list, or on a character card, goes to that row's thing without zoom and opens, selects and raises nothing. The list rows' and cards'
  hit keys and regions are as before CK-381 (so fresh hit tests see only the rows drawn and a left gesture is owned by its key as always); the right-click
  target rides on the region instead. Each drawn row or card hangs a **tag** on its hit key (`render.set_hit_tag(key, tag | nil)`; `lib/list.lua` with
  `tags = true` and `lib/cards.lua` read the item's `tag`): `go:<kind>:<id>:<revision>:<world>`, a pop's id `<place>#<slot>`, built by `go_to.tag`, which
  returns nil (the row has no right-click) unless the id uses only `[A-Za-z0-9_#.-]`, a pop slot and a character id are non-negative, the revision is
  positive and the whole tag is at most 128 characters. A tag is 1 to 128 printable ASCII characters (`ck_render_2d::valid_tag`, its own grammar; a hit
  *key* stays `[a-z0-9_]{1,48}`); the scene refuses anything else with a Lua error like `render.set_hit`, the list and card code call it under `pcall`, and
  a refusal clears the key's earlier tag. The input link copies the tag of the region a **button** event was hit-tested against into the event (`tag`,
  §3.5), so the event keeps the whole target (thing, revision of the drawing, world) however the rows, widgets or generations change before it is
  dispatched. `pointer.observe_tagged(fn)` gives each tagged `button_down` to its observers behind the pointer gate and with no widget needed;
  `main.lua`'s one observer takes a right press of the current world and calls `go_to.camera(kind, id, revision)` (a tag of a replaced world, an overflow
  packet, another button or a malformed tag does nothing; the engine still refuses a retired revision, an unknown id or slot, or a character not live).
  The pops rows carry their slot. The header, the scroll bar and empty space have no tag, so they do nothing. The left click is unchanged.
- **The location window's go-to button.** The title bar has an icon button at its right, before the close button: the ledger's location icon, the tooltip
  "go to". A click is `go_to.to("location", id, revision)` for the place showing; the window stays open. `Window:add_title_button` places it and takes its
  room (`window.title_button_room`) from the title's items; `location.min_width` counts it with the three tabs and the close button, so the panel's
  floor is 136 points (it was 118, the market's columns), and the name in the first tab clips first.

### 3.29 The culture window (CK-463)

One window for each culture, opened by clicking the culture's name on a pop card, a pop's row, the pop panel or a ledger pop row (`location.set_culture_handler`; a click is a click on the name where the item's own tooltip is the culture's, so the two never disagree). It has one tab for now, `goods`, and a header: the culture's name in gold with its superculture, its language, its people and the places with a pop of it; each term gives its tooltip (the header is a small list that does not scroll).

- **The goods tab** (`scripts/ui/lib/culture_window.lua`, data from `game.culture(id, revision)`). Every good under the category tree in the rules' order, each branch a caret row with its good count (all open at the start, kept per window, not in saves). An adopted good shows its name in the term colour and a taste bar from the floor to the ceiling with a tick at 1.0 (list bar mode `taste`), green above and red below, and a habit arrow (`^` green, `v` red) for the last January's outcome (none after a January that skipped the good; its tooltip keeps the earlier comparison). The tick is clamped onto the track, so a taste bound at 1.0 (either or both) still draws. A good being learned is dimmed with "new" and a blue progress bar (mode `progress`) of this year's use against the target from the saved sample, capped at full. A good that never reached the culture is dimmed, with no bar, arrow or arrival.
- **The list bar** (CK-295) filters by status (adopted, introduced, not present; the three are fixed values, so the picker always shows them: a group may declare `fixed` values) and tag, and sorts by name, taste (goods being learned below the adopted ones), base price and arrival, within each branch. The window opens with adopted and introduced ticked. Arrival sorts ">0 BC" goods first in tree order, then by year (goods being learned by their introduction year), undated goods last both ways; while it is the sort an arrival column appears and the arrows go.
- **Tooltips** carry the numbers: taste (factor, floor and ceiling, the last January comparison or "not yet compared", with a skipped year named), progress (use against target, the rule, the saved sample, the places trying it now, and the month the people were counted, or the opening), arrival (date and source), a category's counts; the column headings and "new" use the glossary terms taste, new, arrival, adoption and introduction.
- The list widget gained the two bar modes and tells `on_select` where in the row the release was (UI pixels), for a row with several places to press.

