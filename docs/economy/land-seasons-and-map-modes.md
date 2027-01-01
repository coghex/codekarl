# Economy subsystems: seasons, grazing, map modes, buildable land and climate

Extracted verbatim from [docs/economy-design.md](../economy-design.md) (§3.19–§3.24) to keep the economy design index compact.

### 3.19 Seasons (Firm, r17; Proposal tables)

Every product has a monthly table: its share of the year in ‰, summing to 1000. Pay follows production, and there is no special
harvest rule. r16's `season_months` is withdrawn: crops are paid in their months through the table.

| Product | Season |
|---|---|
| oats, barley, peas and beans | September 1000 (Firm: the harvest is in September) |
| vegetables | July 170, August 190, September 190, October 180, November 55, December 50, January 45, February 45, March 40, April 35; none in May and June (sum 1000; CK-773, owner CJ: the garden stands through the winter and is picked as it is wanted) |
| apples | August to November, 250 each (Firm) |
| dairy | §3.14's table: all year, low but not zero in winter |
| herd births | March 233, April 234, May 233; January 34, February 34, June 34; July–December 33 each (sum 1000; Firm: herds produce in winter too, at a lesser rate) |
| wool | June 1000 |
| flax, hemp | September 1000 (CK-812) |
| fish | May–September 160 each; January–April 29 each; October–December 28 each (sum 1000) |
| seabirds | May 334, June 333, July 333 |
| ale, mead | January–April 84 each, May–December 83 each (sum 1000) |
| honey, beeswax | August 500, September 500 |
| herbs | June–September 250 each |

### 3.20 Hot-path note for movement (C3)

Movement runs once a month per pop, after hiring. It visits only the pops with an open position to fill, so its cost is bounded by
open positions, not by pops.

**Changing jobs inside a building (CK-873).**
- **Once a month** a better paid job in the same building is a job change like any other: the offer must be more than 20 % higher, and it uses one of the
  household's leaves. Nobody changes jobs twice in a month. An owner who comes home from no work may still take a better job on the same day (CK-713).
- **At once,** when a job loses its last worker, it takes one from the lowest paid job below it in the same building that has somebody eligible: at home, not on
  harvest labour, of a kind the job takes, and paid at least the household's minimum. This uses no leave. A job emptied by such a move is not filled in its turn.
- The comparison runs only in a place where somebody left a job, after that hour's or that day's losses are settled. There is no daily scan.

### 3.21 Suitability and grazing (C5; Proposal values for tuning)

Per terrain, in the shared rules (`assets/game/economy.toml`, `[suitability.*]` and `[grazing.*]`; `rules_hash` covers that file and
the map's `terrain.toml`):

| Terrain | Crops | Cattle and sheep grazing | Pig forage |
|---|---|---|---|
| pasture | 700 | 1000 | 400 |
| forest | 300 | 300 | 1000 |
| bog | 150 | 400 | 200 |
| marsh | 200 | 600 | 300 |
| mountain | 150 | 500 (sheep), 200 (cattle) | 100 |

- **The cells a building holds** are the per-terrain counts it was assigned at the start, in the building order of §3.4. Each building takes the terrain with the highest score for the level's method.
  - **The score (r19)** is one number per method and terrain: the sum, over the method's outputs, of each output's base-price value
    share at full suitability (in ‰) × that output's suitability on the terrain, divided by 1000.
  - It is computed once from data. Ties go to the lower terrain index. Its suitability for a product is the cell-weighted mean over those counts, floored to ‰.
- Fishing uses 1000 until fishing grounds exist.
- **Water outputs per level, per year (CK-608):** sea fishing has 37,458 lb fresh white fish and 6,189 lb fresh oily fish in default
  waters. For local oily share `s` and abundance `a` (both per thousand), the exact means are white `37,458 × (1000 − s) / 700`
  and oily `6,189 × s × a / 300,000`. Daily draws and historical replay use these means with their respective production factors.
  River fishing has salmon 1,152, eels 2,169 and freshwater fish 2,721 lb; pond fishing has freshwater fish 3,627 lb. Shore gathering
  has shellfish 2,400, seaweed 3,000 and shells 108; seabird fowling has bird game 900, eggs 4,500 and feathers 60. Each follows its
  season table and authored unit.
- **Island capacity for crowding** is withdrawn: crowding is housing (§3.8), and islands house people in their monasteries and coastal farm
  levels.
- **A soak tool (C5, E5 contract):** one headless binary.
  - **Inputs:** the real scenario setup and the real economy systems, with no copy of the model, a fixed seed and N years.
  - **Output:** a CSV row per place and pop at noon on the 1st: size, workers and dependents, needs, food days, herds and prices.
  - **Determinism:** the same build, seed and N give byte-identical files.
  - **Staging:** it arrives with slice 4, when production and payday exist and nothing is eaten yet. Its columns grow as slices 5–7
    land, and the full loop exists after slice 6.
  - It is not an engine counter (owner: external debug tools).

### 3.22 Map modes (Firm, r17; a slice)

- **Stockpile:** each place's stored goods (pop stores, building stockpiles and storehouses) against their capacity, by volume, from
  red at 0% to green at 100% (Firm).
- **Expected yearly yield:** each place's projected annual food production, relative across the map: red at the minimum place and
  green at the maximum (Firm). Maps that weigh consumption come later.
  - **What counts as yield (Firm, owner 2026-11-09, rulings on CK-231 F3):** "herd is not food; herd can become food", so herds stay
    out of the yield calculation, with one refinement: **dairy counts, meat does not.**
    - **Counted:** each method's food output at the place's land suitability, at full staffing and coverage, plus dairy at
      `cattle × 72 lb a year` (§3.14) × dairy's hunger value. **Farming methods also take the quality of each level's own ground** (§3.24):
      suitability × quality is summed over the working levels, then `⌊annual × sum ÷ (1000 × 550)⌋` units per good, floored once, as
      production does (owner, 2026-11-10, `owner-direction-yield-fertility-r1.md`; CK-254, CK-706). A paused level counts for nothing.
      Sea methods and dairy take no quality factor, and a place with no land data
      counts at the reference quality. Dairy does not scale with land suitability, and a method's own dairy
      output is not counted a second time.
    - **Not counted:** beef, pork and mutton, and the herds' non-food goods.
    - **Later:** butcher shops, with constant production methods, will add meat to the yield map.
- **Values (E5), per place, in ‰:**
  - **stockpile:** `stored × 1000 / capacity`, by volume. A place with **zero capacity is uncoloured**;
  - **yield:** `(y − min) × 1000 / (max − min)` across the coloured places. If `max = min`, every place is **500**.
- **The reference rule (E5):**
  - the index grid is `Scenario::catchment_owners` as a `u16` per crop cell (`0xFFFF` for none). It is uploaded once per loaded map;
  - the value table is a `u16` per place, published with a **revision** in an immutable snapshot each time the values change (daily at
    most) or the mode changes, as the camera snapshot is;
  - **blending:** a cell's value is the floored integer mean of the values of the owned cells in its 5 × 5 box. Unowned cells and
    uncoloured places are excluded. A cell with no counted neighbour keeps its terrain colour;
  - **colour:** linear from red (0) through yellow (500) to green (1000), in integers;
  - the reference colour function gains this rule, so readback fixtures compare byte for byte on both backends.
- **The renderer:** the map pass reads the index grid and the value table. This landed on Metal and Vulkan together (CK-231), with
  readback tests, before the owner made Vulkan compile-only (§4). Later map modes land on native Metal, and Vulkan catches up in slice 11.
- **Switching:** three map-mode buttons on the UI, stockpile, yield and elevation (`docs/map-design.md` §12.5), select a mode; clicking
  the shown mode's button again turns it off. They sit in one row at the bottom centre of the screen (owner, 2026-11-10, CK-255).

### 3.23 Buildable land, footprints and development (Firm, owner-signed 2026-11-09; a follow-up slice)

**Status:**
- This is the design for **slice 9**, a follow-up slice. It replaces §3.4's sea-cell fishing cap (`sea cells / 4`).
- Slices 3–8 stay as written.
- Signed text: `land-footprint-design-r2.md` (sha256 186187ef), with the owner's answers.
- How development's parts combine stays the owner's. Crowding is now housing (§3.8, owner-signed 2026-11-09).
- **Since signed (owner, 2026-11-09):**
  - usable land is now computed fertility, with a computed climate (§3.24, and `docs/map-design.md` §12);
  - clearing land applies to buildings only;
  - prepared land and starting over the cap are below, under **Load and later rules**;
  - the calibration below was measured on the old usable layer.

**Fields and footprints are two limits (Firm).**

- **Fields** stay as they are. They are the usable cells around the place, and farming levels need them (§3.4). A larger radius at
  higher development is later.
- **Footprint** is a second, separate limit, on buildings:
  - every building level has a footprint, in square metres;
  - a place's footprints add up to at most its **maximum buildable land**;
  - it is a **hard cap**. Once a place is full, a building must be destroyed before a new one is built. Construction is designed later;
  - it applies at land and coastal places alike.
- **A farm level** takes many fields and a little footprint. **Set to fishing,** it keeps the same footprint and needs no fields.
- **Fishing is limited by footprint,** meaning housing, boats and a larger pier, not by fish. Early medieval fishing was far too small to
  overfish. The sea-cell cap (`sea cells / 4`, §3.4) and fishing grounds as a limit are withdrawn.
  - **Fishing requires fishing waters nearby** (owner, Q5): a fishing method, on the monastery or the farm's coastal method, needs at
    least one sea cell in the catchment. This decides eligibility only, never size.

**Footprint per level (Proposal).**

| Building level | Footprint | Basis |
|---|---|---|
| subsistence farm (mixed farming or coastal) | 2,000 m² | a farmstead: see below |
| monastery level (farming or fishing) | 4,000 m² | Firm: more room than a farm (owner, Q3); twice a farm level |
| storehouse | 200 m² | Guess |

- **Subsistence farm.**
  - About 19 people per level (150 peasants on 8 levels).
  - A ringfort's interior is about 30 m across, and with its bank and ditch about 45 m, so about 1,600 m².
  - Deer Park Farms had double-walled round houses about 7.5 m across, several in one rath.
  - Rounded up for yards and outbuildings.
- **The monastery.**
  - **Owner, Q3:** "a monastary should take more room than a subsistance farm, the monsastic holdings should be wrapped up in the
    monstary building as a whole i think, unless they own other buildings, but that hasnt been implemented yet".
  - The monastery's footprint covers the church, cells, workshops and enclosure.
  - Buildings a monastery owns elsewhere are not implemented.
  - **Check, Armagh:** its default levels give 18 ha (50 farm levels at 2,000 m² and 20 monastery levels at 4,000 m²). That is a little above the
    largest early church enclosures, about 400 m across, which fits the largest church settlement.
  - **Check, Skellig Michael:** its 2 levels give 0.8 ha for its terraces, cells and gardens, on an island of 21.9 ha.
- **Storehouse:** a kiln, barn or souterrain.

**Maximum buildable land (Firm form; Proposal numbers).**

`max_buildable = development × (base + Σ over the catchment's land cells of b_terrain) / 1000`, in m², with development in thousandths.

- **`base` = 20,000 m² (2 ha)** at every place: the settlement core, so that islands and small catchments can always hold their house.
  - That is an enclosure about 160 m across, mid-range for early church enclosures (about 30–400 m; Leo Swan's aerial survey found one
    of about 110 m at Clogher, Co. Clare).
  - It was raised from r1's 1 ha so that the larger monastery footprint fits at the start (owner, Q3).
- **`b_terrain`** is the buildable allowance per land cell, of about 24 ha ground:

  | Terrain | m² per cell | Basis |
  |---|---|---|
  | pasture | 300 | see below |
  | forest | 250 | Guess: buildable once cleared |
  | marsh | 150 | Guess: flood-prone land; a Clare study finds few sites on alluvium |
  | bog | 150 | Guess: monasteries such as Clonmacnoise and Durrow stand on dry ridges among bogs |
  | mountain | 75 | almost no ringforts stand on high ground (the Clare study) |
  | sea, lake | 0 | |

- **Basis for pasture.**
  - Ireland averages just over one ringfort per 2 km², at about 1,600 m² each. That is about 190 m² per cell nationally.
  - Ringforts cluster on good grazing soils (Stout), so good land gets about 1.5 times the national figure.
- **Derived at load** from the catchment, like the land counts. It is never saved.

**Calibration: today's starting state against this cap (Guess).**

These are approximate figures from my own script over `terrain.png`, `usable.png` and the scenario's levels, with farm levels after the
fields cut. The engine's load report is the authority.

- **Occupancy** (starting footprints ÷ max buildable, at development 1000):

  | Statistic | Occupancy |
  |---|---|
  | median | 45% |
  | highest (glendalough) | 96% |
  | places over 90% | 4 |
  | places over 100% | 0 |

  So no starting level is cut by footprint.
- **Examples:**

  | Place | Occupancy |
  |---|---|
  | Armagh | 64% |
  | Clonmacnoise | 93% |
  | Glendalough | 96% |
  | Annaghdown | 78% |
  | Tara | 40% |
  | Cashel | 41% |
  | Skellig Michael | 40% |
  | Inishmurray | 40% |

- **Tuning (owner, Q2):** these values are a starting point, to be tuned once a run shows how the cap plays. Scaling the base and every
  `b_terrain` moves the median directly.

**Development (Firm hooks; parts reserved for the owner).**

- **The value:**
  - per place, in thousandths, starting at 1000 everywhere for now;
  - it scales the maximum buildable land (above), and so enters crowding only through the housing that can be built (§3.8).
- **Its parts:** the number of building levels at the place, plus a time part that **slowly drifts up**. Events can lower it.
  - Reserved for the owner: how the parts combine, how fast it drifts, and which events lower it.
- **Engineering placement** (ck-manager's notes):
  - the value is **saved**, because its drift and event losses cannot be recomputed;
  - buildable land and footprint totals are derived at load;
  - a **floor** keeps capacity from reaching zero;
  - diminishing returns from levels arrive with construction, so levels, development, capacity and people cannot run away.

**Load and later rules.**

- **At load,** authored farming levels must fit their fields (§3.4), and a level that does not fit is cut and listed.
- **Footprint never cuts** (owner, 2026-11-09: "being over the limit should be allowed, just not building over that limit"). A place may
  start over its building cap; the load report lists it.
- **Prepared land** (owner, 2026-11-09):
  - a place's building cap is `min(prepared, max_buildable)`;
  - `prepared` starts at the built footprint plus the 2 ha base, and is **saved**;
  - clearing raises it, using labour and time through a temporary building (construction, later). Pasture clears quickly, and bog is
    arduous and slow.
- **Newly built levels** (construction, later) are placed only if `footprint + new ≤ cap`. A place over its cap builds nothing until it
  is back under. Existing levels are never deleted to make room. A method switch keeps the footprint, so it never changes the total
  (§3.4's conversion rules).
- **The starting method choice ignores footprint.** A level's footprint is the same whatever its method.

### 3.24 Land fertility and climate in the economy (Firm, owner-signed 2026-11-09; slices 9a and 9)

- **The map side** is `docs/map-design.md` §12: the fertility formula, the computed climate, glaciation and the look.
- **Signed text:** `usable-land-proposal-r4.md` (23221a44) and `map-look-design-r4.md` (33f0615e).
- **The owner's decisions:**
  - a percentage per cell from a formula, with "river valleys ... closer to 100% and the more plain land ... closer to 50";
  - the fertility does "both" jobs: farm room and yield;
  - climate is computed now, and weather comes later.
- **Farm room:**
  - a place's field room per terrain is the sum of its land cells' fertility ÷ 1000, in cell-equivalents. It replaces the usable cell
    counts of §3.4;
  - a farming level on terrain *t* uses 2 cell-equivalents of *t*, the same `land_per_level` as before;
  - the demesne has first claim, followed by the monastery and the subsistence farm;
  - fishing and coastal levels need sea, not fields, and are limited by footprint (§3.23).
- **Farmland quality and yield:**
  - `quality‰ = ⌊Σ fertility ÷ cells with fertility > 0⌋`, derived at load for each kind of ground a place has (CK-706). It is a figure
    of the map: levels that take room do not change it. The same figure for the whole place is kept for display;
  - a farming level's output is multiplied by `quality ÷ 550` of its own ground, so a level on ground of 550 yields what the earlier
    tuning gave. The levels of a method are added up before the one rounding;
  - a ground without a count takes the place's average, a place without land data counts at 550, and a place without fertile cells yields 0;
  - a new field goes to the ground with room where suitability × quality is highest. Herds choose their ground as before;
  - the per-crop suitability (§3.21) is unchanged: it says which crops suit the ground, and fertility says how good the ground is;
  - fishing, wood focus and turf cutting are unaffected by farmland quality; the latter two use forest and bog suitability.
- **Glaciers:** fertility 0 and building land 0 (`b_ice = 0`, §3.23).
- **Expected on the Ireland map** (prototype):
  - farmland quality runs from 14% to 78% across places, with a median of 51%;
  - Tara, Cashel and Emly are among the richest, and the bog-ringed Clonmacnoise and Durrow yield less per farm;
  - only Glendalough and Rahan run short of fields, and the signed terrain edits fix both;
  - the islands fish.
- **Since CK-351** (`docs/map-design.md` §12.1): the valley score's drainage passes through loughs, and Ireland's fertility was
  regenerated once by that rule. Nothing in the economy's rules changed; the land under it did.
  - Land below the large loughs gained. Seven places' catchments moved by 10 per mille or more in mean fertility: Inisfallen by
    101, Clonfert by 14 and Lorrha by 16 among them.
  - In the submission's two `economy-soak --years 10` runs, before and after with the same seed, 24 of the scenario's places
    had a figure that moved by 1 % or more (`.pipeline/coordination/runtime-m55/ck351-evidence/`).
  - The prototype figures above were made before it and were not measured again.
- **Not yet:** weather (year-to-year harvest variation) and per-crop climate limits.

